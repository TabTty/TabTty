use crate::unicode::{GraphemeState, Unicode};
use crate::{
    account, CellView, Effects, FormatView, ReceiveObservation, RowView, ScreenRowView, TextPosition,
    ScreenState, SnapshotView, Stats, LIVE_MODELS,
};
#[cfg(windows)]
use crate::legacy_receive::{in_receive_apartment, BatchConverter, Receiver};
use std::collections::hash_map::DefaultHasher;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::mem::size_of;
use std::ops::Range;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

#[cfg(test)]
std::thread_local! {
    pub(super) static SCROLL_NEIGHBOR_VISITS: std::cell::Cell<usize> = std::cell::Cell::new(0);
    pub(super) static SPLIT_OWNER_VISITS: std::cell::Cell<usize> = std::cell::Cell::new(0);
    pub(super) static TAB_TAIL_VISITS: std::cell::Cell<usize> = std::cell::Cell::new(0);
    pub(super) static ERASED_COLUMN_VISITS: std::cell::Cell<usize> = std::cell::Cell::new(0);
    pub(super) static TEXT_CONTENT_COLUMN_VISITS: std::cell::Cell<usize> = std::cell::Cell::new(0);
    static SPLIT_EDIT_COLUMN_VISITS: std::cell::Cell<usize> = std::cell::Cell::new(0);
}

#[cfg(all(test, windows))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EofConverterWalk {
    Estimate(usize),
    Execute(usize),
}

#[cfg(all(test, windows))]
std::thread_local! {
    pub(crate) static FAIL_EOF_CONVERTER_WALK: std::cell::Cell<Option<EofConverterWalk>> = std::cell::Cell::new(None);
}

#[cfg(all(test, windows))]
fn check_eof_converter(source: &Source, walk: EofConverterWalk) -> Result<(), i32> {
    if source.legacy.as_ref().map_or(false, Receiver::requires_apartment) {
        FAIL_EOF_CONVERTER_WALK.with(|failure| {
            if failure.get() == Some(walk) {
                failure.set(None);
                return Err(crate::legacy_receive::ICU_RECEIVE_INITIALIZATION);
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "admission_tests.rs"]
mod admission_tests;
#[path = "history.rs"]
mod history;
#[path = "reflow.rs"]
mod reflow;
pub use history::{HistoryFragmentView, HistoryMatchView, HistoryPageView, HistoryPoint, HistoryProof, HistoryRange,
    HistorySearchCheckpoint, HistorySearchPageView, HistorySearchWindow, OrdinalEquals};
// Native identities are process-unique and disjoint from C#'s positive row IDs.
static NEXT_ROW_ID: AtomicI64 = AtomicI64::new(-1);
fn next_row_id() -> i64 {
    NEXT_ROW_ID
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_sub(1))
        .expect("Native terminal row identity space exhausted.")
}
const NULL: u16 = u16::MAX;
const RECORDING_EFFECT_LIMIT: usize = 256 * 1024;
pub const UNSUPPORTED: i32 = 2;
pub const RESOURCE: i32 = 3;
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Style {
    fg: u32,
    bg: u32,
    flags: u32,
}

#[derive(Clone, Copy)]
struct PendingTerminalTab {
    origin: u64,
    columns: u16,
    marks: usize,
}

#[derive(Default)]
struct TerminalSpacing {
    line: Option<i64>,
    gap: usize,
}

// Rows about to disappear are consumed before the scroll. Their surviving
// suffix stays unwritten until the post-update threshold scope is known.
enum RetirementRemainder {
    RetainedPrefix(usize),
    BelowMargin { bottom: usize, wrap_line: i64, wrap_spacing: TerminalSpacing, first_suffix_line: Option<i64> },
}

struct TerminalRetirement {
    remainder: RetirementRemainder,
    spacing: TerminalSpacing,
}

struct RecordingBuffer {
    bytes: Vec<u8>,
    refused: bool,
    pending_terminal_tab: Option<PendingTerminalTab>,
}

impl RecordingBuffer {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            refused: false,
            pending_terminal_tab: None,
        }
    }

    fn clear(&mut self) {
        self.bytes.clear();
        self.refused = false;
        self.pending_terminal_tab = None;
    }

    fn append(&mut self, bytes: &[u8]) {
        self.finish_terminal_tab();
        if self.refused {
            return;
        }
        if bytes.len() > RECORDING_EFFECT_LIMIT - self.bytes.len() {
            self.refuse();
        } else {
            self.bytes.extend_from_slice(bytes);
        }
    }

    fn refuse(&mut self) {
        self.bytes.clear();
        self.refused = true;
        self.pending_terminal_tab = None;
    }

    fn finish_terminal_tab(&mut self) {
        self.resolve_terminal_tab(false);
    }

    fn resolve_terminal_tab(&mut self, intact: bool) {
        let tab = match self.pending_terminal_tab.take() { Some(tab) => tab, None => return };
        let width = usize::from(tab.columns);
        let units = if intact { 1 } else { width };
        if units * 2 > RECORDING_EFFECT_LIMIT - self.bytes.len() {
            self.refuse();
            return;
        }
        // Interior marks temporarily occupy their eventual two output bytes as
        // offsets. Resolve backwards so a clipped tab can place each mark among
        // its spaces without another buffer or a speculative effect charge.
        let start = self.bytes.len() - tab.marks * 2;
        self.bytes.resize(self.bytes.len() + units * 2, 0);
        let body = &mut self.bytes[start..];
        let mut pos = body.len();
        let mut columns = units;
        for mark in (0..tab.marks).rev() {
            let i = 2 * mark;
            let offset = if intact { 1 } else { u16::from_le_bytes([body[i], body[i + 1]]) as usize };
            for _ in offset..columns {
                pos -= 2;
                body[pos..pos + 2].copy_from_slice(b" \0");
            }
            pos -= 2;
            body[pos..pos + 2].copy_from_slice(&0xfeffu16.to_le_bytes());
            columns = offset;
        }
        for unit in body[..2 * columns].chunks_exact_mut(2) {
            unit.copy_from_slice(if intact { b"\t\0" } else { b" \0" });
        }
    }

    fn terminal_mark(&mut self, span: Option<TabSpan>, column: usize) {
        if let Some(pending) = &mut self.pending_terminal_tab {
            if span.map_or(false, |tab| tab.origin == pending.origin &&
                usize::from(pending.columns) == usize::from(tab.offset) + column - usize::from(tab.start)) {
                if self.bytes.len() + 2 > RECORDING_EFFECT_LIMIT {
                    self.refuse();
                } else {
                    self.bytes.extend_from_slice(&pending.columns.to_le_bytes());
                    pending.marks += 1;
                }
                return;
            }
        }
        self.append(&0xfeffu16.to_le_bytes());
    }

    fn terminal_tab(&mut self, tab: TabSpan) {
        let width = tab.end - tab.start;
        let continues = self.pending_terminal_tab.map_or(false, |p| p.origin == tab.origin && p.columns == tab.offset);
        if !continues { self.finish_terminal_tab(); }
        if self.refused { return; }
        if tab.offset == 0 || continues {
            let pending = self.pending_terminal_tab.get_or_insert(PendingTerminalTab { origin: tab.origin, columns: 0, marks: 0 });
            pending.columns += width;
            if pending.columns == tab.width { self.resolve_terminal_tab(true); }
        } else {
            for _ in 0..width { self.append(b" \0"); }
        }
    }

    fn marker(&mut self, name: &[u8], argument: &[u8]) {
        self.append(b"!![[");
        self.append(name);
        if !argument.is_empty() {
            self.append(b":");
            self.append(argument);
        }
        self.append(b"]]!!");
    }

    fn single_control(&mut self, c: u32) {
        const NAMES: [&[u8]; 32] = [
            b"NUL", b"SOH", b"STX", b"ETX", b"EOT", b"ENQ", b"ACK", b"BEL",
            b"BS", b"", b"", b"VT", b"FF", b"", b"SO", b"SI",
            b"DLE", b"", b"", b"", b"", b"NAK", b"SYN", b"ETB",
            b"CAN", b"EM", b"SUB", b"", b"FS", b"GS", b"RS", b"US",
        ];
        match c {
            9 | 10 | 13 => self.scalar(c),
            17..=20 => self.marker(b"CTL", &[b'h', b'e', b'x', b'=', b'1', b'0' + (c - 16) as u8]),
            127 => self.marker(b"DEL", b""),
            _ => self.marker(NAMES[c as usize], b""),
        }
    }

    fn hex_marker(&mut self, name: &[u8], parts: &[&[u8]]) {
        const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
        self.append(b"!![[");
        self.append(name);
        self.append(b":hex=");
        for &part in parts {
            for &byte in part {
                self.append(&[DIGITS[(byte >> 4) as usize], DIGITS[(byte & 15) as usize]]);
            }
        }
        self.append(b"]]!!");
    }

    fn csi_marker(&mut self, p: &[u8], f: u8) {
        let private = p.starts_with(b"?") && matches!(f, b'h' | b'l' | b'c' | b'n');
        let numeric = p[usize::from(private)..].iter().all(|b| b.is_ascii_digit() || matches!(b, b';' | b':'));
        if numeric {
            let name: &[u8] = match f {
                b'A' => b"CUU", b'B' => b"CUD", b'C' => b"CUF", b'D' => b"CUB",
                b'E' => b"CNL", b'F' => b"CPL", b'G' => b"CHA", b'`' => b"HPA",
                b'd' => b"VPA", b'H' => b"CUP", b'f' => b"HVP", b'@' => b"ICH",
                b'P' => b"DCH", b'X' => b"ECH", b'L' => b"IL", b'M' => b"DL",
                b'J' => b"ED", b'K' => b"EL", b'S' => b"SU", b'T' => b"SD",
                b'I' => b"CHT", b'Z' => b"CBT", b'g' => b"TBC", b'b' => b"REP",
                b'm' => b"SGR", b'h' => b"SM", b'l' => b"RM", b'c' => b"DA",
                b'n' => b"DSR", _ => b"",
            };
            if !name.is_empty() {
                self.marker(name, p);
                return;
            }
        }
        let cursor_style = f == b'q' && p.strip_suffix(b" ").map_or(false, |v| v.iter().all(u8::is_ascii_digit));
        if numeric && matches!(f, b'r' | b's' | b'u') || cursor_style || p == b"!" && f == b'p' {
            self.append(b"!![[CSI:\"");
            self.append(p);
            self.append(&[f]);
            self.append(b"\"]]!!");
        } else {
            self.hex_marker(b"UNK", &[b"\x1b[", p, &[f]]);
        }
    }

    fn quoted(&mut self, value: &str) {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        self.append(b"\"");
        for c in value.chars() {
            match c {
                '"' => self.append(br#"\""#),
                '\\' => self.append(br"\\"),
                '\r' => self.append(br"\r"),
                '\n' => self.append(br"\n"),
                '\t' => self.append(br"\t"),
                '[' | ']' | '\0'..='\x1f' | '\x7f'..='\u{9f}' => {
                    let n = c as usize;
                    self.append(&[b'\\', b'u', b'0', b'0', HEX[n >> 4], HEX[n & 15]]);
                }
                _ => self.scalar(c as u32),
            }
        }
        self.append(b"\"");
    }

    fn string_marker(&mut self, sequence: &[u8], bel: bool) {
        let name: &[u8] = match sequence.get(1) {
            Some(b']') => b"OSC", Some(b'P') => b"DCS", Some(b'X') => b"SOS",
            Some(b'^') => b"PM", Some(b'_') => b"APC", _ => return,
        };
        let mut body = &sequence[2..sequence.len() - if bel { 1 } else { 2 }];
        self.append(b"!![[");
        self.append(name);
        self.append(b":");
        if name == b"OSC" {
            if let Some(i) = body.iter().position(|b| *b == b';') {
                if i != 0 && body[..i].iter().all(u8::is_ascii_digit) {
                    self.append(&body[..i]);
                    self.append(b",");
                    body = &body[i + 1..];
                }
            }
        }
        self.quoted(std::str::from_utf8(body).expect("decoded string scalars"));
        self.append(if bel { b",end=BEL]]!!" } else { b",end=ST]]!!" });
    }

    fn scalar(&mut self, scalar: u32) {
        let mut bytes = [0; 4];
        self.append(
            char::from_u32(scalar)
                .unwrap()
                .encode_utf8(&mut bytes)
                .as_bytes(),
        );
    }
}
impl Style {
    fn erase(self) -> Self {
        Self {
            flags: self.flags & 16,
            ..self
        }
    }
}
impl CellView {
    const TRIMMED_WIDE_WRAP: u8 = 1;
    const INHERITED_TAB_SLOT: u8 = 2;
    const INHERITED_POSITION: u8 = 4;
    const LOCAL_LEADING_SPACE: u8 = 8;
    const UNWRITTEN: u8 = 64;
    const RETIREMENT_CAPTURE: u8 = 128;
    // A narrow glyph at the original tab head anchors the projection even
    // after the final live span has been erased.
    const PROJECTED_TAB_HEAD: u8 = 16;
    // Erasing again must not forget a consumed source slot before a rewrite.
    const CONSUMED_TAB_SLOT: u8 = 32;

    fn trimmed_wide_wrap(&self) -> bool { self.glyph_flags & Self::TRIMMED_WIDE_WRAP != 0 }
    fn mark_trimmed_wide_wrap(&mut self) { self.glyph_flags |= Self::TRIMMED_WIDE_WRAP; }
    fn inherited_tab_slot(&self) -> bool { self.glyph_flags & Self::INHERITED_TAB_SLOT != 0 }
    fn remember_inherited_tab_slot(&mut self) { self.glyph_flags |= Self::INHERITED_TAB_SLOT; }
    fn inherited_position(&self) -> bool { self.glyph_flags & Self::INHERITED_POSITION != 0 }
    fn remember_inherited_position(&mut self) { self.glyph_flags |= Self::INHERITED_POSITION; }
    fn local_leading_space(&self) -> bool { self.glyph_flags & Self::LOCAL_LEADING_SPACE != 0 }
    fn remember_local_leading_space(&mut self) { self.glyph_flags |= Self::LOCAL_LEADING_SPACE; }

    fn blank(s: Style) -> Self {
        Self {
            revision: 0,
            offset: 0,
            length: NULL,
            width: 0,
            foreground: s.fg,
            background: s.bg,
            flags: s.flags,
            covered_input_space: false,
            glyph_flags: 0,
            anchors_wrap_padding: false,
            blank: Default::default(),
        }
    }
    fn style(self) -> Style {
        Style {
            fg: self.foreground,
            bg: self.background,
            flags: self.flags,
        }
    }
}
#[derive(Clone, Copy)]
struct LogicalPosition { id: i64, utf16: i64, stored: i64 }
#[derive(Clone, Copy)]
struct RowContinuation(Option<LogicalPosition>);

struct RowAdvance {
    row_id: i64,
    continuation: RowContinuation,
    excluded: bool,
    tracks_shifts: bool,
    recorded_tail: Option<RecordedRow>,
}

impl RowAdvance {
    fn apply(self, next: &mut Row) {
        next.excluded |= self.excluded;
        if next.id == self.row_id { return; }
        // A received wrap joins both fragments into the same revision.
        // The destination's old standalone ending cannot finalize a later split.
        if self.continuation.0.is_some() {
            if let Some(prior) = &mut next.submitted { prior.fragment_end = FragmentEnd::Shared; }
        }
        next.start_after(self.continuation);
        if let Some(prior) = self.recorded_tail {
            if self.tracks_shifts && next.shifted_submission.is_none() {
                next.track_shifted_submission();
            }
            if let Some(existing) = &mut next.submitted {
                existing.prepend_wrapped(prior);
            } else {
                next.submitted = Some(prior);
            }
            next.submitted_revision = -1;
        }
    }
}

impl LogicalPosition {
    fn start(id: i64) -> Self { Self { id, utf16: 0, stored: 0 } }
}

struct Row {
    id: i64,
    logical: LogicalPosition,
    revision: i64,
    content_revision: i64,
    submitted_revision: i64,
    tab_revision: u64,
    cells: Vec<CellView>,
    arena: Vec<u16>,
    plain: Vec<u16>,
    positions: Vec<TextPosition>,
    submitted: Option<RecordedRow>,
    shifted_submission: Option<Box<RecordedColumns>>,
    split_recording: Option<Box<SplitRecording>>,
    tabs: Vec<TabSpan>,
    formats: Option<Box<RowFormats>>,
    wrapped_columns: u16,
    // Physical extent of a reflowed fragment, including unrecorded margin cells.
    display_wrap_columns: u16,
    recorded_wrap_padding: Range<u16>,
    reflow_padding_width: u16,
    wrap_padding_flags: u8,
    archived_preceding_soft: u16,
    margin_prefix_end: u16,
    graphics: GraphicColumns,
    positioned_wrap_anchors: PositionedWrapAnchors,
    positioned_graphic_query: std::cell::Cell<u32>,
    excluded: bool,
    soft: bool,
    state: u8,
}

#[derive(Default)]
struct GraphicColumns {
    // Sparse rows store a live column alongside their count. Dense rows use
    // the same word for the count alone, without increasing retained-row cost.
    count_and_witness: u16,
    // A shift temporarily addresses at most twice the maximum screen width.
    // Store the erased-mark hint alongside the exclusive column bound.
    extent_and_mark: u16,
}

impl GraphicColumns {
    const ERASED_AT_MARK: u16 = 1 << 15;
    const HAS_WITNESS: u16 = 1 << 15;

    fn count(&self) -> u16 {
        if self.count_and_witness & Self::HAS_WITNESS != 0 { self.count_and_witness & 3 }
        else { self.count_and_witness }
    }

    fn set_count(&mut self, count: u16) {
        if count != 0 && count <= 2 && self.witness().is_some() {
            self.count_and_witness = (self.count_and_witness & !3) | count;
        } else { self.count_and_witness = count; }
    }

    fn witness(&self) -> Option<usize> {
        (self.count_and_witness & Self::HAS_WITNESS != 0)
            .then_some(usize::from((self.count_and_witness & !Self::HAS_WITNESS) >> 2))
    }

    fn set_witness(&mut self, column: Option<usize>) {
        let count = self.count();
        self.count_and_witness = match column.filter(|_| count != 0 && count <= 2) {
            Some(column) => {
                debug_assert!(column < usize::from(Self::HAS_WITNESS >> 2));
                Self::HAS_WITNESS | ((column as u16) << 2) | count
            }
            None => count,
        };
    }

    fn extent(&self) -> usize { usize::from(self.extent_and_mark & !Self::ERASED_AT_MARK) }

    fn set_extent(&mut self, extent: usize) {
        debug_assert!(extent < usize::from(Self::ERASED_AT_MARK));
        self.extent_and_mark = extent as u16 | (self.extent_and_mark & Self::ERASED_AT_MARK);
    }

    fn remember_erase_at_mark(&mut self) { self.extent_and_mark |= Self::ERASED_AT_MARK; }

    fn has_erase_at_mark(&self) -> bool { self.extent_and_mark & Self::ERASED_AT_MARK != 0 }
}

#[derive(Default)]
struct PositionedWrapAnchors(u16);

impl PositionedWrapAnchors {
    // A lone anchor keeps its column, including during insertion before
    // the overflow cells are clipped. Larger values encode just a count.
    const COUNT: u16 = 2048;
    const PROMOTES_PREVIOUS: u16 = 1 << 15;
    const RETAINS_FOLLOWING: u16 = 1 << 14;
    const FLAGS: u16 = Self::PROMOTES_PREVIOUS | Self::RETAINS_FOLLOWING;

    fn value(&self) -> u16 { self.0 & !Self::FLAGS }
    fn promotes_previous(&self) -> bool { self.0 & Self::PROMOTES_PREVIOUS != 0 }
    fn set_promotes_previous(&mut self, value: bool) {
        self.0 = (self.0 & !Self::PROMOTES_PREVIOUS) | if value { Self::PROMOTES_PREVIOUS } else { 0 };
    }
    fn retains_following(&self) -> bool { self.0 & Self::RETAINS_FOLLOWING != 0 }
    fn set_retains_following(&mut self, value: bool) {
        self.0 = (self.0 & !Self::RETAINS_FOLLOWING) | if value { Self::RETAINS_FOLLOWING } else { 0 };
    }
    fn set_value(&mut self, value: u16) { self.0 = value | (self.0 & Self::FLAGS); }

    fn is_empty(&self) -> bool { self.value() == 0 }

    fn count(&self) -> u16 {
        if self.value() >= Self::COUNT { self.value() - Self::COUNT + 1 } else { u16::from(!self.is_empty()) }
    }

    fn add(&mut self, column: usize) {
        self.set_value(if self.is_empty() { column as u16 } else { Self::COUNT + self.count() });
    }

    fn remove(&mut self, count: u16) {
        if count != 0 {
            let remaining = self.count() - count;
            self.set_value(if remaining == 0 { 0 } else { Self::COUNT + remaining - 1 });
        }
    }

    fn move_suffix(&mut self, start: usize, removed: usize, inserted: usize) {
        if (1..Self::COUNT).contains(&self.value()) && usize::from(self.value()) >= start + removed {
            self.set_value((usize::from(self.value()) - removed + inserted) as u16);
        }
    }

    fn may_be_clipped(&self, columns: usize) -> bool {
        self.value() >= Self::COUNT || !self.is_empty() && usize::from(self.value()) >= columns
    }

    fn single_column(&self) -> Option<usize> {
        (1..Self::COUNT).contains(&self.value()).then_some(usize::from(self.value()))
    }
}

const TRIMMED_PADDING: u8 = 1;
const PROMOTED_PADDING: u8 = 2;
// The projected spacing was resolved when the fragments reached their
// original width. Later rewraps transport that extent with the cells.
const STABLE_WRAP_PROJECTION: u8 = 4;
// An independent inserted row can separate two fragments of the same split.
const INSERTED_LAYOUT_GAP: u8 = 8;
// The prefix before the rightmost wide glyph has been measured on this row.
const KNOWN_MARGIN_PREFIX: u8 = 16;
// The physical wrap of an appended split belongs to the suffix.
const SPLIT_EXTENSION_WRAP: u8 = 32;
// Tab layout can change without changing any graphic cells.
const UNSUBMITTED_TAB_LAYOUT: u8 = 64;
// A projected row can carry erased wide cells after a tab. The bit lets
// ordinary narrow edits skip searching for that provenance.
const HAS_ERASED_WIDE_TAB_TAIL: u8 = 128;

const ROW_DIRTY: u8 = 1;
const ROW_JOINS_SUBMISSION: u8 = 2;
const ROW_SHORTENED_SUBMISSION: u8 = 4;
const ROW_RECORDING_CONTINUATION: u8 = 8;
const ROW_PENDING_RECORDING_SPLIT: u8 = 16;
const ROW_RECORDING_BREAK: u8 = 32;
const ROW_INSERTED_RECORDING_ROW: u8 = 64;
const ROW_SPLIT_REVISION_SOURCE: u8 = 128;

#[derive(Default)]
struct TextSubmission {
    changed: bool,
    keeps_replacement_link: bool,
}

// Screen positions are only an index. The unresolved receipt belongs to
// the row and moves into the existing scrollback revision index with it.
#[derive(Default)]
struct PendingTabRows([u64; 8]);

#[derive(Clone, Copy)]
struct TabFollower {
    row_id: i64,
    revision: i64,
    tab_revision: u64,
    first: usize,
    end: usize,
    contiguous: bool,
}

impl PendingTabRows {
    fn set(&mut self, row: usize, pending: bool) {
        let mask = 1 << (row % 64);
        if pending { self.0[row / 64] |= mask; }
        else { self.0[row / 64] &= !mask; }
    }

    fn next(&self, from: usize) -> Option<usize> {
        let mut block = from / 64;
        let mut word = *self.0.get(block)? & (u64::MAX << (from % 64));
        loop {
            if word != 0 { return Some(block * 64 + word.trailing_zeros() as usize); }
            block += 1;
            word = *self.0.get(block)?;
        }
    }

    fn shift(&mut self, top: usize, bottom: usize, count: usize, down: bool) {
        if self.next(top).map_or(true, |row| row > bottom) { return; }
        let old = std::mem::take(self);
        self.0 = old.0;
        for block in top / 64..=bottom / 64 {
            let lo = top.saturating_sub(block * 64);
            let hi = (bottom + 1 - block * 64).min(64);
            self.0[block] &= !((u64::MAX << lo) & (u64::MAX >> (64 - hi)));
        }
        let mut cursor = top;
        while let Some(row) = old.next(cursor) {
            if row > bottom { break; }
            cursor = row + 1;
            let target = if down { row.checked_add(count).filter(|&row| row <= bottom) }
                else { row.checked_sub(count).filter(|&row| row >= top) };
            if let Some(row) = target { self.set(row, true); }
        }
    }
}

// Screen rows are bounded to 512. A bit marks a row known to be part of
// an inserted gap. Shifts preserve membership even when later insertions
// divide the original gap into several runs.
#[derive(Default)]
struct InsertedGaps {
    words: [u64; 8],
    oldest_id: i64,
}

impl InsertedGaps {
    fn remember(&mut self, index: usize, id: i64) {
        self.words[index / 64] |= 1 << (index % 64);
        if self.oldest_id == 0 || self.oldest_id < id { self.oldest_id = id; }
    }

    fn remove(&mut self, index: usize) {
        self.words[index / 64] &= !(1 << (index % 64));
        if self.words == [0; 8] { self.oldest_id = 0; }
    }

    fn shift(&mut self, top: usize, bottom: usize, count: usize, down: bool, inserted: bool) {
        if !inserted && self.oldest_id == 0 { return; }
        let old = self.words;
        let word = |i: usize| old.get(i).copied().unwrap_or(0);
        for block in top / 64..=bottom / 64 {
            let mask = |range: Range<usize>| {
                let start = range.start.saturating_sub(64 * block).min(64);
                let end = range.end.saturating_sub(64 * block).min(64);
                if start >= end { 0 } else { (u64::MAX >> (64 - (end - start))) << start }
            };
            let moving = if down { top + count..bottom + 1 } else { top..bottom + 1 - count };
            let shift = count % 64;
            let moved = if down {
                let src = block.wrapping_sub(count / 64);
                (word(src) << shift) | if shift == 0 { 0 } else { word(src.wrapping_sub(1)) >> (64 - shift) }
            } else {
                let src = block + count / 64;
                (word(src) >> shift) | if shift == 0 { 0 } else { word(src + 1) << (64 - shift) }
            };
            self.words[block] = (old[block] & !mask(top..bottom + 1)) | (moved & mask(moving))
                | if inserted { mask(top..top + count) } else { 0 };
        }
        if inserted && self.oldest_id == 0 { self.oldest_id = NEXT_ROW_ID.load(Ordering::Relaxed); }
        if self.words == [0; 8] { self.oldest_id = 0; }
    }

    fn next_row(&self, mut row: usize, identity: i64) -> usize {
        if self.oldest_id == 0 || identity <= self.oldest_id { return row; }
        while let Some(word) = self.words.get(row / 64) {
            let run = (word >> (row % 64)).trailing_ones() as usize;
            if run == 0 { break; }
            row += run;
            if row % 64 != 0 { break; }
        }
        row
    }
}

#[derive(Clone, Copy)]
struct ErasedTabSuffix {
    row: i64,
    revision: i64,
    start: usize,
    end: usize,
}

#[derive(Clone, Copy)]
struct ErasedPrefix {
    projected_mark: bool,
    row: i64,
    revision: i64,
    end: usize,
    // Number of columns below end that a later write made live again.
    live: usize,
}

#[derive(Clone)]
struct SplitEdit {
    restored_before_write: bool,
    empty_baseline: bool,
    candidates: std::cell::Cell<Option<std::num::NonZeroU16>>,
    first_row: i64,
    last_row: i64,
    columns: Vec<SplitColumn>,
}

#[derive(Clone)]
struct SplitColumn {
    column: u16,
    // A self-link terminates the list. None means the column matched when checked.
    next: std::cell::Cell<Option<std::num::NonZeroU16>>,
}

impl SplitColumn {
    fn new(column: u16) -> Self { Self { column, next: Default::default() } }
}

impl SplitEdit {
    fn reconsider(&self, index: usize) {
        let slot = &self.columns[index];
        if slot.next.get().is_none() {
            let key = std::num::NonZeroU16::new(index as u16 + 1);
            slot.next.set(self.candidates.replace(key).or(key));
        }
    }
}

#[derive(Default)]
struct SplitRecording {
    edits: Vec<SplitEdit>,
    split_after_scroll: bool,
    // A surviving fragment is due while any of these edits is outstanding.
    inherited_scroll_revisions: Vec<i64>,
    // Coverage of the body at the split. A column shift moves this coverage;
    // an erase or replacement removes it even if the same text returns later.
    body: Option<Box<RecordedColumns>>,
}
const EMBEDDED_SUBMISSION_JOIN: u8 = 16;
const DETACHED_SUBMISSION_JOIN: u8 = 64;
const PRECEDING_FORMAT: u8 = 32;
// A received mark can anchor columns even if reflow moves it to column zero.
const POSITIONED_FORMAT: u8 = 16;
const PROJECTED_FORMAT_ANCHOR: u8 = 8;
const SHIFTED_FORMAT_ANCHOR: u8 = 4;
const UNWRITTEN_FORMAT: u8 = 1;
const RETIRING_FORMAT: u8 = 2;
const COLLAPSED_FORMAT_ITEM: u8 = 128;

#[derive(Default)]
struct RowFormats {
    views: Vec<FormatView>,
    flags: Vec<u8>,
    positioned: usize,
}

impl RowFormats {
    fn insert(&mut self, index: usize, view: FormatView, flags: u8) {
        if flags != 0 || !self.flags.is_empty() {
            self.flags.resize(self.views.len(), 0);
            self.flags.insert(index, flags);
        }
        self.positioned += usize::from(flags & POSITIONED_FORMAT != 0);
        self.views.insert(index, view);
    }

    fn remove_columns_and_shift(&mut self, removed: Range<usize>, first: usize, count: usize, insert: bool, revision: i64) {
        if removed.len() == self.views.len() {
            self.views.clear();
            self.flags.clear();
            self.positioned = 0;
            return;
        }
        self.views.drain(removed.clone());
        if !self.flags.is_empty() {
            self.positioned -= self.flags.drain(removed).filter(|&flags| flags & POSITIONED_FORMAT != 0).count();
        }
        if first >= self.views.len() { return; }
        self.flags.resize(self.views.len(), 0);
        for (mark, flags) in self.views[first..].iter_mut().zip(&mut self.flags[first..]) {
            self.positioned -= usize::from(*flags & POSITIONED_FORMAT != 0);
            mark.revision = revision;
            if *flags & PROJECTED_FORMAT_ANCHOR != 0 { *flags |= SHIFTED_FORMAT_ANCHOR; }
            if insert { mark.column += count as u32; } else { mark.column -= count as u32; }
            if mark.column == 0 && *flags & PROJECTED_FORMAT_ANCHOR == 0 {
                *flags &= !POSITIONED_FORMAT;
            } else if *flags & PRECEDING_FORMAT == 0 {
                *flags |= POSITIONED_FORMAT;
            }
            self.positioned += usize::from(*flags & POSITIONED_FORMAT != 0);
        }
    }

    fn bytes(&self) -> usize {
        size_of::<Self>() + self.views.capacity() * size_of::<FormatView>() + self.flags.capacity()
    }

    fn attach_wrap_boundary(&mut self, column: usize) {
        let column = column as u32;
        let first = self.views.partition_point(|mark| mark.column < column);
        let end = self.views.partition_point(|mark| mark.column <= column);
        if first != end {
            self.flags.resize(self.views.len(), 0);
            for flags in &mut self.flags[first..end] { *flags |= PRECEDING_FORMAT; }
        }
    }
}

// Keep track of live items that came from the recorded text through a column edit.
// The cell bits are bounded by screen width and the format flags follow Row::formats.
#[derive(Default, PartialEq, Eq)]
struct RecordedColumns {
    cells: [u64; 16],
    formats: Vec<bool>,
}

impl RecordedColumns {
    fn contains(&self, column: usize) -> bool {
        self.cells.get(column / 64).map_or(false, |word| word & (1 << (column % 64)) != 0)
    }

    fn add(&mut self, start: usize, end: usize) {
        for column in start..end.min(self.cells.len() * 64) {
            self.cells[column / 64] |= 1 << (column % 64);
        }
    }

    fn clear(&mut self, start: usize, end: usize) {
        for column in start..end.min(self.cells.len() * 64) {
            self.cells[column / 64] &= !(1 << (column % 64));
        }
    }

    fn end(&self) -> usize {
        self.cells.iter().rposition(|&bits| bits != 0).map_or(0, |word| {
            word * 64 + 64 - self.cells[word].leading_zeros() as usize
        })
    }

    fn contains_format(&self, index: usize) -> bool {
        self.formats.get(index).copied().unwrap_or(false)
    }

    fn shift(&mut self, start: usize, count: usize, width: usize, insert: bool) {
        let mut moved = Self::default();
        for column in 0..self.end() {
            if !self.contains(column) {
                continue;
            }
            let target = if column < start {
                column
            } else if insert {
                column + count
            } else if column >= start + count {
                column - count
            } else {
                continue;
            };
            if target < width {
                moved.add(target, target + 1);
            }
        }
        self.cells = moved.cells;
    }
}

// Keep the last recorded text even when the live cells change. Reflow maps
// these positions alongside the live cells, so it can preserve partial coverage.
#[derive(Default)]
struct RecordedRow {
    text: Vec<u16>,
    positions: Vec<RecordedColumn>,
    boundary_count: u16,
    end_kind: SubmissionEnd,
    complete: bool,
    finalized: bool,
    check_restoration: bool,
    has_detached_join: bool,
    fragment_end: FragmentEnd,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum FragmentEnd {
    #[default]
    Shared,
    Independent,
    Extended,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
enum SubmissionEnd {
    #[default]
    None = 0,
    Flushed = 1,
    Finalized = 2,
    DetachedFlush = 5,
    DetachedFinalized = 6,
    ContinuedFlush = 8,
    // A zero-column ending can move inside a row when its fragment reflows.
    LeadingFinalized = 10,
    DetachedLeadingFinalized = 14,
    FinalizedAfterFormat = 34,
    DetachedFinalizedAfterFormat = 38,
    // A zero-width survivor between two adjacent records has its own
    // output even though both of its boundaries share one display column.
    CollapsedFormat = 160,
}

impl SubmissionEnd {
    fn from_flags(flags: u8) -> Self {
        if flags & 128 != 0 { return Self::CollapsedFormat; }
        if flags & 10 == 10 {
            return if flags & 4 == 0 { Self::LeadingFinalized } else { Self::DetachedLeadingFinalized };
        }
        if flags & 32 != 0 {
            return if flags & 4 == 0 { Self::FinalizedAfterFormat } else { Self::DetachedFinalizedAfterFormat };
        }
        match flags & 7 {
            1 => Self::Flushed,
            2 | 3 => Self::Finalized,
            5 => Self::DetachedFlush,
            6 | 7 => Self::DetachedFinalized,
            _ if flags & 8 != 0 => Self::ContinuedFlush,
            _ => Self::None,
        }
    }

    fn finalized(self) -> bool { self as u8 & 2 != 0 }
    fn follows_format(self) -> bool { self as u8 & 32 != 0 }
    fn leads_fragment(self) -> bool { matches!(self, Self::LeadingFinalized | Self::DetachedLeadingFinalized) }
    fn detached(self) -> bool { self as u8 & 4 != 0 }
    fn detach(self) -> Self { Self::from_flags(self as u8 | 4) }
    fn attach(self) -> Self { Self::from_flags(self as u8 & !4) }
    fn merge_flags(left: u8, right: u8) -> u8 {
        let merged = left | right;
        // A continued flush contributes no placement to a received ending.
        if merged & 10 == 10 && !Self::from_flags(left).leads_fragment() && !Self::from_flags(right).leads_fragment() {
            merged & !(Self::ContinuedFlush as u8)
        } else {
            merged
        }
    }
    fn ends_submission(self) -> bool { !matches!(self, Self::None | Self::ContinuedFlush | Self::CollapsedFormat) }
}

struct RecordedColumn {
    start: u32,
    end: u32,
    column: u32,
    width: u8,
    tab: Option<RecordedTabColumn>,
}

impl RecordedColumn {
    fn width(&self) -> u8 { self.width & !(PRECEDING_FORMAT | COLLAPSED_FORMAT_ITEM) }

    fn key(&self) -> RecordingItemKey {
        recording_item_key(self.column as usize, self.width() != 0, self.width & PRECEDING_FORMAT != 0,
            self.width & COLLAPSED_FORMAT_ITEM != 0)
    }
}

#[derive(Clone, Copy)]
struct RecordedTabColumn {
    width: u8,
    offset: u8,
    emitted: bool,
}

impl RecordedTabColumn {
    fn same_span(self, other: Self) -> bool {
        self.width == other.width && self.offset == other.offset
    }
}

struct RecordedItem<'a> {
    text: &'a [u16],
    column: usize,
    width: u16,
    preceding_fragment: bool,
    collapsed_format: bool,
    tab: Option<RecordedTabColumn>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct RecordingItemKey {
    column: usize,
    occupies_cell: bool,
    follows_boundary: bool,
    collapsed_format: bool,
}

fn recording_item_key(column: usize, occupies_cell: bool, preceding_fragment: bool, collapsed_format: bool) -> RecordingItemKey {
    RecordingItemKey { column, occupies_cell, follows_boundary: !preceding_fragment, collapsed_format }
}

fn submission_join_key(column: usize) -> RecordingItemKey {
    recording_item_key(column, false, false, false)
}

#[derive(Default, PartialEq, Eq)]
struct RecordingComparison {
    revised: bool,
    pending: bool,
    displaced_pending: bool,
    tab_shapes_changed: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct RecordingLineComparison {
    pending: bool,
    any_pending: bool,
    revised: bool,
    layout: u8,
}

impl RecordingLineComparison {
    const TAB_SHAPES_CHANGED: u8 = 1;
    const SHORTENED: u8 = 2;
    const FINALIZED_SUBMISSION: u8 = 4;
    const COMPARED_SCOPES: u8 = 8;

    fn include(&mut self, row: &Row, end: usize) {
        self.include_with_joins(row, end, |_, _, _| {});
        if row.soft && !row.recording_continues() { self.finish_submission(); }
    }

    fn include_with_joins(&mut self, row: &Row, end: usize, at_join: impl FnMut(usize, bool, &mut Self)) {
        if let Some(prior) = row.submitted.as_ref().filter(|prior| prior.submission_joins().next().is_some()) {
            self.include_joined_row(row, prior, end, 0..usize::MAX, true, at_join);
        } else {
            self.include_part(row.compare_submission(end), row.has_submission() && row.has_recorded_content(),
                row.finalized_recording());
        }
        if row.joins_submitted_line() { self.finish_submission(); }
        if row.shortened_submission() { self.layout |= Self::SHORTENED; }
    }

    fn include_part(&mut self, comparison: RecordingComparison, recorded: bool, finalized: bool) {
        self.revised |= comparison.revised || comparison.displaced_pending
            || self.pending && recorded;
        self.pending |= comparison.pending;
        self.any_pending |= comparison.pending;
        if comparison.tab_shapes_changed { self.layout |= Self::TAB_SHAPES_CHANGED; }
        if finalized { self.layout |= Self::FINALIZED_SUBMISSION; }
    }

    fn include_joined_row(&mut self, row: &Row, prior: &RecordedRow, end: usize, columns: Range<usize>, whole_row: bool,
        mut at_join: impl FnMut(usize, bool, &mut Self))
    {
        let first = submission_join_key(columns.start);
        let past = prior.scope_end_key(columns.end);
        let mut current = row.items_from(end.min(columns.end), columns.start)
            .skip_while(|item| !whole_row && item.key() < first).take_while(|item| item.key() < past)
            .filter(|item| !item.collapsed_format).peekable();
        let mut saved = prior.items_from(columns.start).skip_while(|item| !whole_row && item.key() < first)
            .take_while(|item| item.key() < past)
            .filter(|item| !item.collapsed_format).peekable();
        let includes_end = |(column, kind): (usize, SubmissionEnd)| {
            (column > columns.start || column == columns.start && (columns.start == 0 || kind.follows_format()))
                && (column < columns.end || column == columns.end && !kind.follows_format())
        };
        let mut ends = prior.embedded_submission_ends_from(columns.start)
            .take_while(|&(column, _)| column <= columns.end)
            .filter(|&boundary| boundary.1.finalized() && includes_end(boundary)).peekable();
        let mut inline_end = prior.end_kind.finalized().then(|| (prior.column_end(), prior.end_kind)).filter(|&end| includes_end(end));
        let has_explicit_end = prior.end_kind.finalized() || prior.embedded_submission_ends().any(|(_, kind)| kind.finalized());
        let joins = prior.recording_joins_from(columns.start)
            .take_while(|&(join, _)| join < columns.end)
            .filter(|&(join, _)| join != columns.start || whole_row);
        for next in joins.map(Some).chain([None]) {
            let next_column = next.map(|(column, _)| column);
            let join_key = next_column.map(submission_join_key);
            let before_join = |key| join_key.map_or(true, |join| key < join);
            let before_end = |(column, kind): (usize, SubmissionEnd)| next_column.map_or(true, |join| {
                column < join || column == join && !kind.follows_format()
            });
            let saved_in_part = |item: &RecordedItem<'_>| before_join(item.key());
            let recorded = saved.peek().map_or(false, saved_in_part);
            let mut finalized = next.is_none() && columns.end == usize::MAX && prior.implicit_tail_finalized(has_explicit_end);
            // Reflow can move an outgoing join inside a row whose empty
            // submission previously finalized the first fragment. When the
            // only saved body belongs to the attached successor, a leading
            // empty ending does not turn that body into a revision.
            let compared_scopes = self.layout & Self::COMPARED_SCOPES != 0;
            let finalizes_part = |column, kind: SubmissionEnd| !kind.leads_fragment() && (column != 0 || kind.follows_format()
                || whole_row && next.map_or(false, |(join, detached)| join > column && (!compared_scopes || detached || recorded)));
            while let Some((column, kind)) = ends.next_if(|&end| before_end(end)) {
                finalized |= finalizes_part(column, kind);
            }
            if let Some((column, kind)) = inline_end.filter(|&end| before_end(end)) {
                inline_end = None;
                finalized |= finalizes_part(column, kind);
            }
            let comparison = RecordedRow::compare_items(
                std::iter::from_fn(|| current.next_if(|item| before_join(item.key()))),
                std::iter::from_fn(|| saved.next_if(saved_in_part)),
            );
            // Comparison only needs the first unmatched saved item to detect
            // a deletion. Consume the rest of this fragment before the next.
            while saved.next_if(saved_in_part).is_some() {}
            self.include_part(comparison, recorded, finalized);
            if let Some((column, detached)) = next {
                at_join(column, detached, self);
                self.finish_submission();
            }
        }
    }

    fn submission_revised(&self) -> bool {
        self.revised || self.pending && self.layout & Self::FINALIZED_SUBMISSION != 0
    }

    fn scope_revised(&self) -> bool {
        self.submission_revised() || self.layout & Self::SHORTENED != 0
    }

    fn finish_submission(&mut self) {
        self.revised = self.submission_revised();
        self.pending = false;
        self.layout &= !Self::FINALIZED_SUBMISSION;
    }
}

struct ClusterRedraw {
    restored_before_redraw: bool,
    text: Box<[u16]>,
    width: usize,
    recorded: Option<bool>,
    inherited: bool,
    retiring_prefix: Option<RedrawPrefix>,
}

#[derive(Clone, Copy)]
struct RedrawPrefix {
    receive_stamp: i64,
    row_id: i64,
    prefix: RetiringPrefix,
}

impl RecordedItem<'_> {
    fn key(&self) -> RecordingItemKey {
        recording_item_key(self.column, self.width != 0, self.preceding_fragment, self.collapsed_format)
    }

    fn positioned_width(&self) -> u8 {
        self.width as u8
            | if self.preceding_fragment { PRECEDING_FORMAT } else { 0 }
            | if self.collapsed_format { COLLAPSED_FORMAT_ITEM } else { 0 }
    }
}

fn compare_recorded_item<'a>(
    recorded: &mut std::iter::Peekable<impl Iterator<Item = RecordedItem<'a>>>,
    item: &RowItem<'_>,
) -> (bool, bool, Option<RecordedTabColumn>) {
    let key = item.key();
    let mut revised = false;
    while recorded.next_if(|prior| prior.key() < key).is_some() {
        revised = true;
    }
    match recorded.next_if(|prior| prior.key() == key) {
        Some(prior) => {
            let same = prior.width == item.width && prior.text == item.text;
            (revised || !same, same, prior.tab)
        }
        None => (revised, false, None),
    }
}

impl RecordedRow {
    fn recorded_positions(&self) -> &[RecordedColumn] {
        &self.positions[..self.positions.len() - usize::from(self.boundary_count)]
    }

    fn embedded_submission_ends(&self) -> impl Iterator<Item = (usize, SubmissionEnd)> + '_ {
        self.embedded_submission_ends_from(0)
    }

    fn boundaries_from(&self, column: usize) -> &[RecordedColumn] {
        let boundaries = &self.positions[self.recorded_positions().len()..];
        &boundaries[boundaries.partition_point(|position| (position.column as usize) < column)..]
    }

    fn embedded_submission_ends_from(&self, column: usize) -> impl Iterator<Item = (usize, SubmissionEnd)> + '_ {
        self.boundaries_from(column).iter().filter_map(|position| {
            let kind = SubmissionEnd::from_flags(position.width);
            (kind != SubmissionEnd::None).then(|| (position.column as usize, kind))
        })
    }

    fn submission_ends(&self) -> impl Iterator<Item = (usize, SubmissionEnd)> + '_ {
        self.embedded_submission_ends().chain((self.end_kind != SubmissionEnd::None).then(|| (self.column_end(), self.end_kind)))
    }

    fn implicit_tail_finalized(&self, has_positioned_finalization: bool) -> bool {
        self.finalized && !has_positioned_finalization
    }

    fn finalized_after_join(&self, join: usize) -> bool {
        let mut positioned = self.submission_ends().filter(|&(_, kind)| kind.finalized());
        let after = |(column, kind): (usize, SubmissionEnd)| column > join || column == join && kind.follows_format();
        match positioned.next() {
            Some(first) => after(first) || positioned.any(after),
            None => self.implicit_tail_finalized(false),
        }
    }

    fn starts_recorded_text_after_join(&self) -> bool {
        self.submission_joins().next().map_or(false, |column| {
            self.items().next().map_or(false, |item| item.key() >= submission_join_key(column))
        })
    }

    fn keep_joined_boundaries(&mut self, prior: &Self) {
        self.finalized = prior.finalized;
        for (column, kind) in prior.embedded_submission_ends() {
            self.remember_submission_end(column, kind);
        }
        if prior.end_kind != SubmissionEnd::None {
            self.remember_submission_end(prior.column_end(), prior.end_kind.attach());
        }
        for (column, detached) in prior.recording_joins() {
            self.remember_submission_join(column, detached);
        }
    }

    fn detach_tail(&mut self) {
        self.end_kind = SubmissionEnd::from_flags(self.end_kind as u8 | SubmissionEnd::DetachedFlush as u8);
    }

    fn finalize_tail(&mut self) {
        let after_format = self.recorded_positions().last()
            .map_or(false, |item| item.width() == 0 && item.width & PRECEDING_FORMAT == 0);
        let kind = if after_format { SubmissionEnd::FinalizedAfterFormat } else { SubmissionEnd::Finalized };
        self.remember_submission_end(self.column_end(), kind);
    }

    fn submission_joins(&self) -> impl Iterator<Item = usize> + '_ {
        self.recording_joins().map(|(column, _)| column)
    }

    fn recording_joins(&self) -> impl Iterator<Item = (usize, bool)> + '_ {
        self.recording_joins_from(0)
    }

    fn recording_joins_from(&self, column: usize) -> impl Iterator<Item = (usize, bool)> + '_ {
        self.boundaries_from(column).iter()
            .filter(|position| position.width & EMBEDDED_SUBMISSION_JOIN != 0)
            .map(|position| (position.column as usize, position.width & DETACHED_SUBMISSION_JOIN != 0))
    }

    fn remember_submission_join(&mut self, column: usize, detached: bool) {
        self.has_detached_join |= detached;
        self.push_embedded_boundary(column, EMBEDDED_SUBMISSION_JOIN | if detached { DETACHED_SUBMISSION_JOIN } else { 0 });
    }

    fn take_submission_join(&mut self, column: usize) -> Option<bool> {
        let first = self.recorded_positions().len();
        let offset = self.positions[first..].partition_point(|entry| entry.column < column as u32);
        let index = first + offset;
        let entry = match self.positions.get_mut(index) {
            Some(entry) if entry.column as usize == column && entry.width & EMBEDDED_SUBMISSION_JOIN != 0 => entry,
            _ => return None,
        };
        let detached = entry.width & DETACHED_SUBMISSION_JOIN != 0;
        entry.width &= !(EMBEDDED_SUBMISSION_JOIN | DETACHED_SUBMISSION_JOIN);
        if entry.width == 0 {
            self.positions.remove(index);
            self.boundary_count -= 1;
        }
        if detached {
            let has_detached_join = self.recording_joins().any(|(_, detached)| detached);
            self.has_detached_join = has_detached_join;
        }
        Some(detached)
    }

    fn clear_submission_joins(&mut self) {
        if self.boundary_count == 0 { return; }
        let cells = self.recorded_positions().len();
        let mut index = 0;
        self.positions.retain_mut(|entry| {
            index += 1;
            if index <= cells { return true; }
            if entry.width & DETACHED_SUBMISSION_JOIN == 0 { entry.width &= !EMBEDDED_SUBMISSION_JOIN; }
            entry.width != 0
        });
        self.boundary_count = (self.positions.len() - cells) as u16;
    }

    fn remember_submission_end(&mut self, column: usize, kind: SubmissionEnd) {
        self.remember_submission_end_at(column, kind, self.column_end());
    }

    fn remember_submission_end_at(&mut self, column: usize, kind: SubmissionEnd, tail: usize) {
        if kind == SubmissionEnd::CollapsedFormat {
            self.push_embedded_boundary(column, kind as u8);
            return;
        }
        self.finalized |= kind.finalized() && !kind.leads_fragment();
        if column == tail {
            if self.end_kind != SubmissionEnd::None && self.end_kind.follows_format() != kind.follows_format() {
                if !kind.follows_format() {
                    self.push_embedded_boundary(column, kind as u8);
                    return;
                }
                self.push_embedded_boundary(column, self.end_kind.attach() as u8);
                // An end can change its owner at the same column. The
                // outgoing separation still belongs to the physical row.
                self.end_kind = if self.end_kind.detached() { kind.detach() } else { kind };
                return;
            }
            self.end_kind = SubmissionEnd::from_flags(SubmissionEnd::merge_flags(self.end_kind as u8, kind as u8));
        } else {
            self.push_embedded_boundary(column, kind as u8);
        }
    }

    fn push_embedded_boundary(&mut self, column: usize, flags: u8) {
        // Keep the uncommon interior boundaries after the cell positions.
        // Ordinary rows need only the inline end kind.
        let first = self.recorded_positions().len();
        let boundary_key = |column, flags| {
            let kind = SubmissionEnd::from_flags(flags);
            (column, kind.follows_format(), kind == SubmissionEnd::CollapsedFormat)
        };
        let key = boundary_key(column as u32, flags);
        let index = first + self.positions[first..].partition_point(|entry| boundary_key(entry.column, entry.width) < key);
        if let Some(existing) = self.positions.get_mut(index).filter(|entry| boundary_key(entry.column, entry.width) == key) {
            existing.width = SubmissionEnd::merge_flags(existing.width, flags);
            return;
        }
        self.positions.insert(index, RecordedColumn {
            start: 0, end: 0, column: column as u32, width: flags, tab: None,
        });
        self.boundary_count += 1;
    }

    fn is_collapsed_format(&self, column: usize) -> bool {
        self.embedded_submission_ends_from(column)
            .take_while(|&(end, _)| end == column).any(|(_, kind)| kind == SubmissionEnd::CollapsedFormat)
    }

    fn scope_end_key(&self, column: usize) -> RecordingItemKey {
        let collapsed = self.is_collapsed_format(column);
        recording_item_key(column, false, collapsed, collapsed)
    }

    fn live_columns(&self, row: &Row, end: usize) -> RecordedColumns {
        if let Some(formats) = row.formats.as_deref().filter(|formats| formats.views.len() > end) {
            if let Some(columns) = self.live_columns_with_format_runs(row, end, formats) { return columns; }
        }
        let mut columns = RecordedColumns {
            formats: vec![false; row.format_views().len()],
            ..RecordedColumns::default()
        };
        let mut recorded = self.items().peekable();
        for item in row.items(end) {
            let (_, same, tab) = compare_recorded_item(&mut recorded, &item);
            if same && !item.tab_shape_changed(tab) && (!item.blank || item.tab.is_some()) {
                if let Some(index) = item.format_index {
                    columns.formats[index] = true;
                } else {
                    columns.add(item.column, item.column + usize::from(item.width));
                }
            }
        }
        columns
    }

    fn live_columns_with_format_runs(&self, row: &Row, end: usize, formats: &RowFormats) -> Option<RecordedColumns> {
        let positions = self.recorded_positions();
        if positions.is_empty() { return None; }
        let mut columns = RecordedColumns { formats: vec![false; formats.views.len()], ..RecordedColumns::default() };
        let mut first = 0;
        let mut saved = 0;
        while let Some(mark) = formats.views.get(first).filter(|mark| mark.column as usize <= end) {
            let mut past = first + formats.views[first..].partition_point(|next| next.column == mark.column);
            let flags = formats.flags.get(first).copied().unwrap_or(0);
            if let Some(different) = formats.flags.get(first..past)
                .and_then(|flags_at_column| flags_at_column.iter().position(|&next| next != flags))
            {
                past = first + different;
            }
            let key = recording_item_key(mark.column as usize, false, flags & PRECEDING_FORMAT != 0,
                flags & COLLAPSED_FORMAT_ITEM != 0);
            saved += positions[saved..].partition_point(|position| position.key() < key);
            let matched = positions[saved..].partition_point(|position| position.key() == key).min(past - first);
            // Every item in these runs is the same zero-width U+FEFF.
            columns.formats[first..first + matched].fill(true);
            first = past;
            saved += matched;
        }
        let mut live = row.items(end);
        live.formats = [].iter().enumerate().peekable();
        for item in live.filter(|item| !item.blank || item.tab.is_some()) {
            if self.positioned_cell_at(item.column).map_or(false, |saved| {
                u16::from(saved.width()) == item.width
                    && self.text[saved.start as usize..saved.end as usize] == *item.text
                    && !item.tab_shape_changed(saved.tab)
            }) {
                columns.add(item.column, item.column + usize::from(item.width));
            }
        }
        Some(columns)
    }

    fn matches_cell(&self, column: usize, value: &[u16], width: usize) -> bool {
        if self.recorded_positions().is_empty() {
            return width == 1 && value.len() == 1 && self.text.get(column) == value.first();
        }
        self.positioned_cell_at(column).map_or(false, |item| {
            usize::from(item.width()) == width && !item.tab.map_or(false, |tab| tab.emitted)
                && self.text[item.start as usize..item.end as usize] == *value
        })
    }

    fn contains_format(&self, column: u32, occurrence: usize) -> bool {
        let positions = self.recorded_positions();
        let first = positions.partition_point(|item| item.column < column);
        positions.get(first + occurrence).map_or(false, |item| item.column == column && item.width() == 0)
    }

    fn tab_at(&self, column: usize) -> Option<RecordedTabColumn> {
        self.positioned_cell_at(column).and_then(|item| item.tab)
    }

    fn positioned_cell_at(&self, column: usize) -> Option<&RecordedColumn> {
        let positions = self.recorded_positions();
        let index = positions.partition_point(|item| {
            (item.column as usize, item.width() != 0) < (column, true)
        });
        positions.get(index).filter(|item| item.column as usize == column && item.width() != 0)
    }

    fn materialize_positions(&mut self, length: u32) {
        self.positions.splice(..0, (0..length).map(|column| RecordedColumn {
            start: column, end: column + 1, column, width: 1, tab: None,
        }));
    }

    fn accept_tab_spans(&mut self, columns: Range<usize>, spans: &[TabSpan]) {
        if self.recorded_positions().is_empty() {
            if spans.is_empty() { return; }
            self.materialize_positions(self.text.len() as u32);
        }
        let count = self.recorded_positions().len();
        let positions = &mut self.positions[..count];
        let first = positions.partition_point(|item| (item.column as usize) < columns.start);
        let mut spans = spans.iter().peekable();
        for item in positions[first..].iter_mut().take_while(|item| (item.column as usize) < columns.end) {
            if item.width() == 0 { continue; }
            let column = item.column as usize;
            while spans.next_if(|span| usize::from(span.end) <= column).is_some() {}
            let emitted = item.tab.map_or(false, |tab| tab.emitted);
            item.tab = spans.peek().filter(|span| usize::from(span.start) <= column)
                .and_then(|span| span.recorded_column(column)).map(|tab| RecordedTabColumn { emitted, ..tab });
        }
    }

    fn replace_items_at(&mut self, columns: Range<usize>, live: &Self) {
        if self.recorded_positions().is_empty() { self.materialize_positions(self.text.len() as u32); }
        let first = self.recorded_positions().partition_point(|item| item.key() < submission_join_key(columns.start));
        let end_key = self.scope_end_key(columns.end);
        let past = first + self.recorded_positions()[first..]
            .partition_point(|item| item.key() < end_key);
        let mut offset = self.recorded_positions().get(first).map_or(self.text.len() as u32, |item| item.start);
        let end = if past == first { offset } else { self.positions[past - 1].end };
        let removed = offset as usize..end as usize;
        let delta = live.text.len() as i64 - removed.len() as i64;
        self.text.splice(removed, live.text.iter().copied());
        let replacement = live.items().map(|item| {
            let start = offset;
            offset += item.text.len() as u32;
            RecordedColumn { start, end: offset, column: item.column as u32,
                width: item.positioned_width(), tab: item.tab }
        });
        if delta != 0 {
            // Only the following records' UTF-16 offsets change.
            let count = self.recorded_positions().len();
            for position in &mut self.positions[past..count] {
                position.start = (i64::from(position.start) + delta) as u32;
                position.end = (i64::from(position.end) + delta) as u32;
            }
        }
        self.positions.splice(first..past, replacement);
        self.complete = false;
    }

    fn push(&mut self, column: usize, item: RecordedItem<'_>) {
        let RecordedItem { width, text, tab, .. } = item;
        if self.end_kind != SubmissionEnd::None {
            let kind = std::mem::take(&mut self.end_kind);
            self.push_embedded_boundary(self.column_end(), kind as u8);
        }
        let start = self.text.len() as u32;
        let needs_position = start as usize != column || width != 1 || text.len() != 1 || tab.is_some();
        if self.recorded_positions().is_empty() && needs_position {
            self.materialize_positions(start);
        }
        if !self.recorded_positions().is_empty() || needs_position {
            self.positions.insert(self.recorded_positions().len(), RecordedColumn {
                start, end: start + text.len() as u32, column: column as u32,
                width: item.positioned_width(), tab,
            });
        }
        self.text.extend_from_slice(text);
    }

    fn tail_start(&self) -> usize {
        self.recorded_positions().last().map_or(self.text.len(), |position| {
            position.column as usize + usize::from(position.width() != 0)
        })
    }

    fn column_end(&self) -> usize {
        let positions = self.recorded_positions();
        let last = match positions.last() { Some(last) => last, None => return self.text.len() };
        let mut end = last.column as usize + usize::from(last.width());
        // A format mark can follow a wide cell at an overlapping column. Earlier
        // cells can extend the end only within the maximum stored cell width.
        let mut remaining = positions.len() - 1;
        while remaining != 0 {
            let item = &positions[remaining - 1];
            if item.column as usize + usize::from(u8::MAX & !(PRECEDING_FORMAT | COLLAPSED_FORMAT_ITEM)) <= end { break; }
            end = end.max(item.column as usize + usize::from(item.width()));
            // Format runs occupy no cells. Their common column contributes
            // once; the following visible item at that column was examined
            // first because recording positions order marks before cells.
            // Short runs cost less to visit directly than to binary-search
            // the entire prefix. Probe once for a run of at least five marks.
            remaining = if item.width() == 0 && remaining > 4
                && positions[remaining - 5].column == item.column {
                positions[..remaining].partition_point(|prior| prior.column < item.column)
            } else { remaining - 1 };
        }
        end
    }

    fn items(&self) -> impl Iterator<Item = RecordedItem<'_>> {
        self.items_from(0)
    }

    fn items_from(&self, column: usize) -> impl Iterator<Item = RecordedItem<'_>> {
        let positions = self.recorded_positions();
        let count = if positions.is_empty() { self.text.len() } else { positions.len() };
        let first = if positions.is_empty() { column.min(count) }
            else { positions.partition_point(|position| (position.column as usize) < column) };
        let key = submission_join_key(column);
        (first..count).map(move |index| {
            if let Some(position) = positions.get(index) {
                RecordedItem { text: &self.text[position.start as usize..position.end as usize],
                    column: position.column as usize, width: u16::from(position.width()), tab: position.tab,
                    preceding_fragment: position.width & PRECEDING_FORMAT != 0,
                    collapsed_format: position.width & COLLAPSED_FORMAT_ITEM != 0 }
            } else {
                RecordedItem { text: &self.text[index..index + 1], column: index, width: 1, tab: None,
                    preceding_fragment: false, collapsed_format: false }
            }
        }).skip_while(move |item| column != 0 && item.key() < key)
    }

    fn units(&self) -> impl Iterator<Item = (&u16, Option<RecordedTabColumn>)> {
        self.items().flat_map(|item| item.text.iter().map(move |unit| (unit, item.tab)))
    }

    fn compare(&self, current: RowItems<'_>) -> RecordingComparison {
        Self::compare_items(current, self.items())
    }

    fn compare_items<'a, 'b>(current: impl Iterator<Item = RowItem<'a>>,
        recorded: impl Iterator<Item = RecordedItem<'b>>,
    ) -> RecordingComparison {
        let mut recorded = recorded.peekable();
        let mut comparison = RecordingComparison::default();
        for item in current {
            let (changed, same, tab) = compare_recorded_item(&mut recorded, &item);
            comparison.revised |= changed || !same && recorded.peek().is_some()
                || same && item.replaces_emitted_tab(tab);
            comparison.pending |= !same;
            comparison.displaced_pending |= !same && item.recorded;
            comparison.tab_shapes_changed |= same && item.tab_shape_changed(tab);
        }
        comparison.revised |= recorded.next().is_some();
        comparison
    }

    fn split_at_boundary(&mut self, column: usize) -> Option<Self> {
        let positions = self.recorded_positions();
        let first = if positions.is_empty() {
            column.min(self.text.len())
        } else {
            let boundary = submission_join_key(column);
            positions.partition_point(|item| item.key() < boundary)
        };
        let text_end = if positions.is_empty() {
            first
        } else {
            positions.get(first).map_or(self.text.len(), |item| item.start as usize)
        };
        // A new wrap past the recorded text leaves its boundary at the
        // original end, even when the destination already has a submission.
        if text_end == self.text.len() {
            return None;
        }
        let ends: Vec<_> = self.submission_ends().collect();
        let joins: Vec<_> = self.recording_joins().collect();
        let saved_columns = positions.len();
        let mut next = Self { finalized: self.implicit_tail_finalized(ends.iter().any(|&(_, kind)| kind.finalized())),
            ..Self::default() };
        for item in self.items().skip(first) {
            next.push(item.column - column, item);
        }
        self.finalized = false;
        self.text.truncate(text_end);
        self.positions.truncate(first.min(saved_columns));
        self.boundary_count = 0;
        self.has_detached_join = false;
        self.end_kind = SubmissionEnd::None;
        for (end, kind) in ends {
            if end <= column { self.remember_submission_end(end, kind); }
            else { next.remember_submission_end(end - column, kind); }
        }
        for (join, detached) in joins {
            if join <= column { self.remember_submission_join(join, detached); }
            else { next.remember_submission_join(join - column, detached); }
        }
        Some(next)
    }

    fn prepend_wrapped(&mut self, mut earlier: Self) {
        if earlier.text.is_empty() {
            self.finalized |= earlier.finalized;
            for (column, kind) in earlier.submission_ends() { self.remember_submission_end(column, kind); }
            for (column, detached) in earlier.recording_joins() { self.remember_submission_join(column, detached); }
            return;
        }
        // A narrower wrap can move saved text into a row that already has
        // saved text. Preserve both fragments in their original order.
        let offset = self.items().next().map_or(0, |item| earlier.tail_start().saturating_sub(item.column));
        for item in self.items() {
            earlier.push(offset + item.column, item);
        }
        for (column, kind) in self.submission_ends() { earlier.remember_submission_end(offset + column, kind); }
        for (column, detached) in self.recording_joins() { earlier.remember_submission_join(offset + column, detached); }
        earlier.finalized |= self.finalized;
        *self = earlier;
    }

    fn attach_wrap_boundary(&mut self, column: usize) {
        let column = column as u32;
        let count = self.recorded_positions().len();
        let positions = &mut self.positions[..count];
        let first = positions.partition_point(|item| item.column < column);
        for item in positions[first..].iter_mut().take_while(|item| item.column == column && item.width() == 0) {
            item.width |= PRECEDING_FORMAT;
        }
    }

    fn retained_suffix(&self, column: usize) -> Self {
        let mut suffix = Self::default();
        let boundary = submission_join_key(column);
        for item in self.items().skip_while(|item| item.key() < boundary) {
            suffix.push(item.column, item);
        }
        let mut has_explicit_finalization = false;
        for (end, kind) in self.submission_ends() {
            has_explicit_finalization |= kind.finalized();
            if end > column || end == column && kind.follows_format() {
                suffix.remember_submission_end(end, kind);
            }
        }
        // A row-level bit without a positioned end belongs to the tail.
        // Otherwise the retained ends supply the suffix's finalization.
        suffix.finalized |= self.implicit_tail_finalized(has_explicit_finalization);
        for (join, detached) in self.recording_joins().filter(|&(join, _)| join >= column) {
            suffix.remember_submission_join(join, detached);
        }
        if self.end_kind.detached() { suffix.detach_tail(); }
        suffix
    }

    fn shift_recording_columns(&mut self, start: usize, count: usize, width: usize, insert: bool,
        continues_previous: bool,
    ) -> bool {
        let project = |column: usize| {
            if column == usize::MAX { return column; }
            if insert {
                if column > start { (column + count).min(width) } else { column }
            } else {
                column - column.saturating_sub(start).min(count)
            }
        };
        // Editing the last independent record leaves its saved baseline and
        // the preceding records at their original positions.
        if !self.recording_joins_from(start).any(|(column, _)| project(column) != column) { return false; }
        let first_affected = self.recording_joins().take_while(|&(column, _)| column <= start)
            .last().map_or(0, |(column, _)| column);
        let mut snapshot = Self { finalized: self.finalized, ..Self::default() };
        let mut items = self.items_from(first_affected).peekable();
        let mut ends = self.submission_ends().filter(|&(column, kind)| {
            first_affected == 0 || column > first_affected || column == first_affected && kind.follows_format()
        }).peekable();
        let mut first = first_affected;
        let mut projected = Vec::new();
        let mut shortened_previous = false;
        let joins = self.recording_joins_from(first_affected).filter(|&(column, _)| first_affected == 0 || column > first_affected);
        for (past, detached) in joins.chain([(usize::MAX, false)]) {
            let mapped_first = project(first);
            let mapped_past = project(past);
            let survives = mapped_first < mapped_past;
            let mut keeps_format = false;
            // Move each record's baseline as a unit. Editing its cells does
            // not itself submit the new text or change its saved spelling.
            while let Some(item) = items.next_if(|item| item.key() < submission_join_key(past)) {
                if item.column == past && item.preceding_fragment {
                    if survives { projected.push((mapped_past, item)); }
                    keeps_format = true;
                } else if survives {
                    let column = (mapped_first + item.column.saturating_sub(first)).min(mapped_past - 1);
                    projected.push((column, item));
                }
            }
            projected.sort_by_key(|(column, item)| RecordedItem { column: *column, ..*item }.key());
            for (column, item) in projected.drain(..) { snapshot.push(column, item); }
            while let Some((column, kind)) = ends.next_if(|&(column, kind)| {
                column < past || column == past && !kind.follows_format()
            }) {
                if survives && (project(column) != mapped_first || kind.follows_format()) {
                    snapshot.remember_submission_end(project(column), kind);
                }
            }
            if (survives || keeps_format) && past != usize::MAX {
                snapshot.remember_submission_join(mapped_past, detached);
            }
            if !survives && keeps_format {
                snapshot.remember_submission_end(mapped_past, SubmissionEnd::CollapsedFormat);
            }
            if !survives && first == 0 && past != 0 && continues_previous {
                snapshot.remember_submission_join(mapped_past, detached);
                shortened_previous = true;
            }
            first = past;
        }
        drop((items, ends));
        let detached = self.end_kind.detached();
        if first_affected == 0 {
            *self = snapshot;
        } else {
            // Leave the independent records before this boundary in place.
            let count = self.recorded_positions().len();
            let first = self.recorded_positions().partition_point(|item| item.key() < submission_join_key(first_affected));
            let text_end = if count == 0 {
                first_affected.min(self.text.len())
            } else {
                self.recorded_positions().get(first).map_or(self.text.len(), |item| item.start as usize)
            };
            self.text.truncate(text_end);
            self.positions.drain(first..count);
            let retained = self.positions[first..].partition_point(|item| {
                (item.column as usize, SubmissionEnd::from_flags(item.width).follows_format()) <= (first_affected, false)
            });
            self.positions.truncate(first + retained);
            self.boundary_count = retained as u16;
            let has_detached_join = self.recording_joins().any(|(_, detached)| detached);
            self.has_detached_join = has_detached_join;
            self.end_kind = SubmissionEnd::None;
            self.complete = false;
            for item in snapshot.items() { self.push(item.column, item); }
            for (column, kind) in snapshot.submission_ends() { self.remember_submission_end(column, kind); }
            for (column, detached) in snapshot.recording_joins() { self.remember_submission_join(column, detached); }
        }
        if detached { self.detach_tail(); }
        shortened_previous
    }

    fn without_scopes(&self, scopes: &[Range<usize>], preserve_format_at_start: bool) -> Self {
        let mut retained = Self::default();
        let mut ranges = scopes.iter().peekable();
        for item in self.items() {
            let key = item.key();
            while ranges.next_if(|scope| submission_join_key(scope.end) <= key).is_some() {}
            if ranges.peek().map_or(false, |scope| {
                submission_join_key(scope.start) <= key
                    && !(preserve_format_at_start && item.column == scope.start && item.width == 0)
            }) && !item.collapsed_format { continue; }
            retained.push(item.column, item);
        }
        let tail = retained.column_end();
        let mut positioned_finalization = false;
        for (column, kind) in self.submission_ends() {
            positioned_finalization |= kind.finalized();
            let index = scopes.partition_point(|scope| scope.end < column || scope.end == column && kind.follows_format());
            let removed = scopes.get(index).map_or(false, |scope| {
                scope.start < column || scope.start == column && kind.follows_format()
            });
            if !removed || kind == SubmissionEnd::CollapsedFormat {
                retained.remember_submission_end_at(column, kind.attach(), tail);
            }
        }
        retained.finalized |= scopes.last().map_or(true, |scope| scope.end != usize::MAX)
            && self.implicit_tail_finalized(positioned_finalization);
        for (column, detached) in self.recording_joins() {
            let index = scopes.partition_point(|scope| scope.end <= column);
            if detached || scopes.get(index).map_or(true, |scope| column <= scope.start) {
                retained.remember_submission_join(column, detached);
            }
        }
        if self.end_kind.detached() { retained.detach_tail(); }
        retained
    }
}

type RecordingPoint = (usize, usize);
type RecordingScope = Range<RecordingPoint>;

struct ScopeState {
    columns: RecordingScope,
    revised: bool,
    finalized: bool,
    pending: bool,
    shortened: bool,
    last_content: Option<usize>,
    tab_shapes_changed: bool,
}

impl ScopeState {
    fn new(columns: RecordingScope, comparison: &RecordingLineComparison, last_content: Option<usize>) -> Self {
        Self {
            columns,
            revised: comparison.scope_revised(),
            finalized: comparison.layout & RecordingLineComparison::FINALIZED_SUBMISSION != 0,
            pending: comparison.any_pending,
            shortened: comparison.layout & RecordingLineComparison::SHORTENED != 0,
            last_content,
            tab_shapes_changed: comparison.layout & RecordingLineComparison::TAB_SHAPES_CHANGED != 0,
        }
    }

    fn continues_at(&self, row: usize) -> bool {
        self.last_content.map_or(false, |last| row < last)
    }

    fn may_change_tab_spelling(&self) -> bool {
        !self.revised && self.tab_shapes_changed
    }
}

fn recording_scopes<'a>(rows: impl Iterator<Item = &'a Row>, line: &RecordingLine, first_row: usize) -> Vec<ScopeState> {
    let mut result = Vec::new();
    let mut first = (first_row, 0);
    let mut comparison = RecordingLineComparison::default();
    let mut finish_scope = |end, comparison: &mut RecordingLineComparison| {
        if first < end {
            result.push(ScopeState::new(first..end, comparison, None));
        }
        first = end;
        *comparison = RecordingLineComparison::default();
    };
    for (offset, row) in rows.enumerate() {
        let index = first_row + offset;
        let continues = line.continues_at(offset);
        comparison.include_with_joins(row, row.recording_end(continues), |column, detached, comparison| {
            if detached { finish_scope((index, column), comparison); }
        });
        if row.soft && !row.recording_continues() && continues {
            finish_scope((index + 1, 0), &mut comparison);
        }
    }
    finish_scope((first_row + line.rows, 0), &mut comparison);
    result
}

fn scope_columns(scope: &RecordingScope, row: usize) -> Range<usize> {
    let start = if row == scope.start.0 { scope.start.1 } else { 0 };
    let end = if row == scope.end.0 { scope.end.1 } else { usize::MAX };
    start..end
}

fn scope_rows(scope: &RecordingScope) -> Range<usize> {
    scope.start.0..scope.end.0 + usize::from(scope.end.1 != 0)
}

fn scope_last_content<'a>(columns: &RecordingScope, row_at: impl Fn(usize) -> &'a Row) -> Option<usize> {
    scope_rows(columns).rev().find(|&index| row_at(index).has_text_in_recording_columns(scope_columns(columns, index)))
}

fn inspect_recording_scope<'a>(columns: RecordingScope, row_at: impl Fn(usize) -> &'a Row) -> ScopeState {
    let rows = scope_rows(&columns);
    let last_content = scope_last_content(&columns, &row_at);
    let mut comparison = RecordingLineComparison::default();
    for index in rows.clone() {
        let row = row_at(index);
        let end = row.recording_end(last_content.map_or(false, |last| index < last));
        if let Some(prior) = &row.submitted {
            comparison.include_joined_row(row, prior, end, scope_columns(&columns, index), false, |_, _, _| {});
        } else {
            comparison.include_part(row.compare_submission(end), false, false);
        }
        if index + 1 < rows.end && row.joins_submitted_line() { comparison.finish_submission(); }
        if row.shortened_submission() { comparison.layout |= RecordingLineComparison::SHORTENED; }
    }
    ScopeState::new(columns, &comparison, last_content)
}

fn resolve_scope_tab_spelling<'a>(scope: &mut ScopeState, row_at: impl Fn(usize) -> &'a Row, context: RecordingContext<'_>) {
    if !scope.may_change_tab_spelling() { return; }
    let rows = scope_rows(&scope.columns);
    let mut position = context.position.clone();
    let mut tabs = TextTabs::default();
    let live = rows.clone().flat_map(|index| {
        let row = row_at(index);
        let columns = scope_columns(&scope.columns, index);
        let end = row.recording_end(scope.continues_at(index)).min(columns.end);
        let mut encoder = TextEncoder { position: &mut position, unicode: context.unicode, ambiguous: context.ambiguous, output: None };
        let first = submission_join_key(columns.start);
        let past = submission_join_key(columns.end);
        row.preview_recording_items(end, columns, (index + 1..rows.end).map(&row_at), &mut tabs, &mut encoder)
            .skip_while(move |item| item.key() < first).take_while(move |item| item.key() < past)
    });
    let saved = rows.clone().flat_map(|index| {
        let columns = scope_columns(&scope.columns, index);
        let past = submission_join_key(columns.end);
        row_at(index).submitted.iter().flat_map(move |prior| prior.items_from(columns.start))
            .take_while(move |item| item.key() < past)
            .flat_map(|item| item.text.iter().map(move |unit| (unit, item.tab)))
    });
    scope.revised = RecordingLine::match_recorded_prefix(live, saved, !scope.finalized, true).is_none();
}

fn advance_scope_output<'a>(scope: &ScopeState, output_rows: Range<usize>, row_at: impl Fn(usize) -> &'a Row,
    position: &mut RecordedPosition, context: RecordingContext<'_>,
) {
    if !scope.revised && !scope.pending { return; }
    let mut tabs = TextTabs::default();
    let rows = scope_rows(&scope.columns);
    let past = rows.end.min(output_rows.end);
    for index in rows.start.max(output_rows.start)..past {
        let row = row_at(index);
        let columns = scope_columns(&scope.columns, index);
        let end = row.recording_end(scope.continues_at(index)).min(columns.end);
        tabs.joined = row.split_tab_to_join(end, (index + 1..past).map(&row_at), scope.revised);
        let mut encoder = TextEncoder { position, unicode: context.unicode, ambiguous: context.ambiguous, output: None };
        row.write_recording_columns(end, columns, !scope.revised, &mut tabs, &mut encoder);
    }
}

fn scopes_by_row(scopes: &[RecordingScope], mut edit: impl FnMut(usize, &[Range<usize>])) {
    let mut columns = Vec::new();
    let mut previous = None;
    for scope in scopes {
        for row in scope.start.0..scope.end.0 + usize::from(scope.end.1 != 0) {
            if previous != Some(row) {
                if let Some(previous) = previous { edit(previous, &columns); }
                columns.clear();
                previous = Some(row);
            }
            columns.push(scope_columns(scope, row));
        }
    }
    if let Some(previous) = previous { edit(previous, &columns); }
}

#[derive(Default)]
struct RecordingLine {
    rows: usize,
    submitted_prefix: usize,
    last_content: Option<usize>,
    last_column_anchor: Option<usize>,
    revised: bool,
    shortened: bool,
    finalized: bool,
    excluded: bool,
    restored: Option<RestoredPrefix>,
    tracks_shifts: bool,
    tab_shapes_changed: bool,
    erased_detached_tail: bool,
    has_detached_join: bool,
}

struct RetainedScrollPrefix {
    first: usize,
    // The archived rows before this boundary were already compared and
    // still carry their original submissions.
    fixed_end: Option<usize>,
}

#[derive(Clone, Copy, Default)]
struct RetiringPrefix {
    rows: usize,
    line_rows: usize,
    tab_spelling: bool,
}

struct RetiringScopes {
    continues: bool,
    preserves_open_scope: bool,
    revised: Vec<RecordingScope>,
    verified: RetiringPrefix,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RecordingSplit {
    Inspect,
    KeepSnapshots,
    PendingContinuation,
}

#[derive(Clone, Default)]
struct RestoredPrefix {
    remaining: usize,
    tabs: VecDeque<(usize, RecordedTabColumn)>,
    tab_shapes_changed: bool,
}

impl RestoredPrefix {
    fn finish(mut self) -> Self {
        for (index, _) in &mut self.tabs {
            *index = self.remaining - *index;
        }
        self
    }

    fn next_tab(&mut self) -> Option<RecordedTabColumn> {
        let remaining = self.remaining;
        self.remaining -= 1;
        self.tabs.front().filter(|(index, _)| *index == remaining)?;
        self.tabs.pop_front().map(|(_, tab)| tab)
    }
}

#[derive(Clone, Copy)]
struct RecordingContext<'a> {
    position: &'a RecordedPosition,
    unicode: &'a Unicode,
    ambiguous: usize,
}

#[derive(Default)]
struct RecordingWrap {
    end: usize,
    last_anchor: Option<usize>,
}

impl RecordingWrap {
    fn keeps_columns<'a>(&mut self, index: usize, row: &'a Row, live_end: usize, line: &RecordingLine,
        following: impl Iterator<Item = &'a Row>,
    ) -> bool {
        if line.has_detached_join || !row.soft || live_end >= usize::from(row.wrapped_columns) { return true; }
        if index >= self.end {
            // Edit ownership can reach through multiple display parts. The
            // columns of this wrap require an anchor in its own part.
            self.end = index;
            self.last_anchor = None;
            for row in RecordingLine::through_end(std::iter::once(row).chain(following), |row| row.soft) {
                if row.has_recording_column_anchor() { self.last_anchor = Some(self.end); }
                self.end += 1;
            }
        }
        self.last_anchor.map_or(false, |last| index < last)
    }
}

impl RecordingLine {
    fn start(mut row: usize, mut soft: impl FnMut(usize) -> bool) -> usize {
        while row > 0 && soft(row - 1) { row -= 1; }
        row
    }

    fn through_end<T>(rows: impl Iterator<Item = T>, mut soft: impl FnMut(&T) -> bool) -> impl Iterator<Item = T> {
        let mut continues = true;
        rows.take_while(move |row| std::mem::replace(&mut continues, soft(row)))
    }

    fn fragments<'a>(rows: impl Iterator<Item = &'a Row>) -> impl Iterator<Item = &'a Row> {
        Self::through_end(rows, |row| row.soft || row.recording_continues())
    }

    fn inspect<'a>(rows: impl Iterator<Item = &'a Row> + Clone, context: Option<RecordingContext<'_>>) -> Self {
        Self::inspect_fragments(rows, context, false)
    }

    fn inspect_reflow<'a>(rows: impl Iterator<Item = &'a Row> + Clone) -> Self {
        Self::inspect_fragments(rows, None, true)
    }

    fn inspect_fragments<'a>(
        rows: impl Iterator<Item = &'a Row> + Clone,
        context: Option<RecordingContext<'_>>,
        reflow: bool,
    ) -> Self {
        let mut line = Self::default();
        let mut has_submission = false;
        let mut has_tabs = false;
        let mut comparison_column = None;
        let mut detached = false;
        for row in Self::through_end(rows.clone(), |row| {
            row.soft || row.recording_continues() && (!reflow || row.state & ROW_PENDING_RECORDING_SPLIT != 0)
        }) {
            if reflow && detached && !row.soft && row.reflow_columns() == 0 && row.format_views().is_empty()
                && row.has_recorded_content()
            {
                // Reflow folds this empty fragment into the previous display
                // row. Its deleted text belongs to a different submission.
                line.erased_detached_tail = true;
                line.rows += 1;
                break;
            }
            line.has_detached_join |= detached;
            detached = row.soft && !row.recording_continues();
            if line.submitted_prefix == line.rows && !row.excluded && row.fully_submitted() {
                line.submitted_prefix += 1;
            }
            let anchored = row.has_recording_column_anchor();
            if anchored || !row.format_views().is_empty() {
                line.last_content = Some(line.rows);
            }
            if anchored {
                line.last_column_anchor = Some(line.rows);
            }
            has_submission |= row.has_submission();
            has_tabs |= !row.tabs.is_empty();
            comparison_column = comparison_column.or(row.tab_comparison_column());
            line.tracks_shifts |= row.shifted_submission.is_some();
            line.has_detached_join |= row.submitted.as_ref().map_or(false, |prior| prior.has_detached_join);
            line.finalized |= row.finalized_recording();
            line.excluded |= row.excluded;
            line.shortened |= row.shortened_submission();
            line.rows += 1;
        }
        let recording_rows = line.rows - usize::from(line.erased_detached_tail);
        if !line.excluded && has_submission {
            line.compare_fragments(rows.clone().take(recording_rows), 0, RecordingLineComparison::default());
        }
        if !line.has_detached_join && (line.revised || line.tab_shapes_changed && context.is_some()) {
            // Reflow can place saved cells on different rows from the restored
            // cells. Match the old text at a whole-item boundary in the line.
            let mut fragments = rows.clone().take(recording_rows).enumerate();
            let mut tabs = TextTabs::default();
            let mut position = context.filter(|_| has_tabs).map(|context| context.position.clone());
            if let (Some(position), Some(column)) = (&mut position, comparison_column) {
                position.column = usize::from(column);
                position.cluster.clear();
                position.cluster_breaks = GraphemeState::default();
            }
            let live = std::iter::from_fn(|| {
                let (index, row) = fragments.next()?;
                let end = row.recording_end(line.continues_at(index));
                if let (Some(context), Some(position)) = (context, &mut position) {
                    let plain_prefix = tabs.remaining == 0 && row.tabs.is_empty() && row.fully_submitted()
                        && row.submitted.as_ref().map_or(false, |prior| {
                            prior.recorded_positions().is_empty() && prior.text.len() == end
                                && position.try_advance_ascii(&prior.text, context.unicode, context.ambiguous)
                        });
                    if !plain_prefix {
                        let mut encoder = TextEncoder { position, unicode: context.unicode, ambiguous: context.ambiguous, output: None };
                        return Some(row.preview_recording_items(end, 0..usize::MAX,
                            fragments.clone().map(|(_, row)| row), &mut tabs, &mut encoder));
                    }
                }
                Some(row.items(end))
            }).flatten();
            let saved = rows.take(recording_rows).flat_map(|row| {
                row.submitted.iter().flat_map(RecordedRow::units)
            });
            let restored = Self::match_recorded_prefix(live, saved, !line.finalized, context.is_some());
            line.tab_shapes_changed |= restored.as_ref().map_or(false, |prefix| prefix.tab_shapes_changed);
            let content_revised = line.revised;
            line.revised = restored.is_none();
            if content_revised {
                line.restored = restored;
            }
        }
        line.include_shortening();
        line
    }

    fn compare_fragments<'a>(&mut self, rows: impl Iterator<Item = &'a Row>, offset: usize,
        mut comparison: RecordingLineComparison)
    {
        // Pending text inside a previously recorded line changes its
        // revision, even when it falls between two physical fragments.
        for (index, row) in rows.enumerate() {
            comparison.include(row, row.recording_end(self.continues_at(offset + index)));
        }
        self.revised |= comparison.submission_revised();
        self.tab_shapes_changed |= comparison.layout & RecordingLineComparison::TAB_SHAPES_CHANGED != 0;
        self.shortened |= comparison.layout & RecordingLineComparison::SHORTENED != 0;
    }

    fn include_shortening(&mut self) {
        if self.shortened {
            self.revised = true;
            self.restored = None;
        }
    }

    fn match_recorded_prefix<'a>(
        mut live: impl Iterator<Item = RowItem<'a>>,
        saved: impl Iterator<Item = (&'a u16, Option<RecordedTabColumn>)>,
        allow_suffix: bool,
        compare_tab_spelling: bool,
    ) -> Option<RestoredPrefix> {
        let mut saved = saved.peekable();
        let mut prefix = RestoredPrefix::default();
        let mut tab_span_changed = false;
        let mut tab_spelling_changed = false;
        while let Some(item) = live.next() {
            if saved.peek().is_none() {
                // A suffix containing a displaced recorded item is a revision.
                return (allow_suffix && prefix.remaining != 0 && !item.recorded && !live.any(|item| item.recorded))
                    .then(|| prefix.finish());
            }
            for unit in item.text {
                let (prior, tab) = saved.next()?;
                let shape_changed = item.tab_shape_changed(tab);
                if prior != unit { return None; }
                if compare_tab_spelling {
                    let live_tab = item.recording_item().tab;
                    let continues = |tab: Option<RecordedTabColumn>| tab.map_or(false, |tab| tab.offset != 0);
                    if item.width != 0 && !continues(tab) && !continues(live_tab) {
                        tab_span_changed = false;
                        tab_spelling_changed = false;
                    }
                    // A changed suffix may prevent the matching first
                    // fragment of a previously literal tab from emitting.
                    // Compare the spelling across both overlapping spans.
                    let saved_literal = tab.filter(|tab| tab.emitted).map(|tab| tab.offset == 0);
                    let live_literal = live_tab.filter(|_| item.tab_emitted).map(|tab| tab.offset == 0);
                    tab_span_changed |= shape_changed;
                    tab_spelling_changed |= saved_literal != live_literal;
                    if tab_span_changed && tab_spelling_changed { return None; }
                }
                prefix.tab_shapes_changed |= shape_changed;
                if let Some(tab) = tab {
                    prefix.tabs.push_back((prefix.remaining, tab));
                }
            }
            prefix.remaining += 1;
        }
        saved.next().is_none().then(|| prefix.finish())
    }

    fn continues_at(&self, index: usize) -> bool {
        self.last_column_anchor.map_or(false, |last| index < last)
    }
}

// A tab may occupy several soft-wrapped rows. Its fragments remember where
// they started in the original expansion so later reflow can join them again.
#[derive(Clone, Copy)]
struct TabSpan {
    origin: u64,
    terminal_flags: u8,
    start: u16,
    end: u16,
    offset: u16,
    width: u16,
    // Original extent of an intact TAB clipped by alternate-screen resize.
    alternate_width: u16,
}

impl TabSpan {
    fn new(start: usize, end: usize) -> Self {
        static NEXT_TAB_ORIGIN: AtomicU64 = AtomicU64::new(0);
        Self {
            origin: NEXT_TAB_ORIGIN.fetch_add(1, Ordering::Relaxed),
            terminal_flags: 0,
            start: start as u16,
            end: end as u16,
            offset: 0,
            width: (end - start) as u16,
            alternate_width: 0,
        }
    }

    fn original_columns(self) -> Range<usize> {
        let start = usize::from(self.start.saturating_sub(self.offset));
        start..usize::from(self.start).saturating_add(usize::from(self.width)).saturating_sub(usize::from(self.offset))
    }

    fn intact(self) -> bool {
        self.offset == 0 && self.end - self.start == self.width
    }

    fn resize_alternate(&mut self, columns: u16) -> bool {
        if self.start >= columns { return false; }
        if self.intact() {
            let original = self.width.max(self.alternate_width);
            self.width = original.min(columns - self.start);
            self.end = self.start + self.width;
            self.alternate_width = if self.width < original { original } else { 0 };
        } else {
            self.end = self.end.min(columns);
        }
        true
    }

    fn discard_clipped_suffix(&mut self) {
        if self.alternate_width != 0 {
            // Measure the surviving fragment against the original TAB. It can
            // neither serialize as a whole TAB nor grow again on resize.
            self.width = std::mem::take(&mut self.alternate_width);
        }
    }

    fn joins(self, next: Self) -> bool {
        self.origin == next.origin && self.end == next.start
            && self.offset + self.end - self.start == next.offset
    }

    fn recorded_column(self, column: usize) -> Option<RecordedTabColumn> {
        (self.width <= 8).then(|| RecordedTabColumn {
            width: self.width as u8,
            offset: (column - usize::from(self.start) + usize::from(self.offset)) as u8,
            emitted: false,
        })
    }
}

#[derive(Default)]
struct TextTabs {
    joined: Option<u64>,
    remaining: usize,
    emitted: Vec<u16>,
}

struct RowItem<'a> {
    text: &'a [u16],
    column: usize,
    width: u16,
    revision: i64,
    blank: bool,
    tab: Option<TabSpan>,
    format_index: Option<usize>,
    preceding_fragment: bool,
    collapsed_format: bool,
    recorded: bool,
    tab_emitted: bool,
}

impl<'a> RowItem<'a> {
    fn matches_saved_item(&self, prior: &RecordedItem<'_>) -> bool {
        self.key() == prior.key() && self.width == prior.width && self.text == prior.text
            && !self.tab_shape_changed(prior.tab)
    }

    fn key(&self) -> RecordingItemKey {
        self.recording_item().key()
    }

    fn recording_item(&self) -> RecordedItem<'a> {
        RecordedItem { text: self.text, column: self.column, width: self.width,
            tab: self.tab.and_then(|span| span.recorded_column(self.column)),
            preceding_fragment: self.preceding_fragment, collapsed_format: self.collapsed_format }
    }

    fn tab_shape_changed(&self, prior: Option<RecordedTabColumn>) -> bool {
        let tab = self.tab.and_then(|span| span.recorded_column(self.column));
        match (prior, tab) {
            (Some(prior), Some(tab)) => !prior.same_span(tab),
            // An erased blank can still be covered by the earlier submission.
            // A received space replacing a literal TAB changes its spelling.
            (Some(prior), None) => prior.emitted && (!self.blank || self.tab.is_some()),
            (None, Some(_)) => true,
            (None, None) => false,
        }
    }

    fn replaces_emitted_tab(&self, prior: Option<RecordedTabColumn>) -> bool {
        !self.blank && self.tab.is_none() && prior.map_or(false, |tab| tab.emitted)
    }

}

struct RowItems<'a> {
    row: &'a Row,
    column: usize,
    end: usize,
    formats: std::iter::Peekable<std::iter::Enumerate<std::slice::Iter<'a, FormatView>>>,
    tabs: std::iter::Peekable<std::slice::Iter<'a, TabSpan>>,
    emitted_tabs: Vec<u16>,
    detached_padding: std::vec::IntoIter<Range<usize>>,
    recorded_wrap_padding: Range<u16>,
}

impl<'a> Iterator for RowItems<'a> {
    type Item = RowItem<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let column = self.column;
            let shifted = self.row.shifted_submission.as_deref();
            if let Some((index, mark)) = self.formats.next_if(|(_, mark)| mark.column as usize == column) {
                let preceding_fragment = self.row.format_on_preceding_fragment(index);
                return Some(RowItem {
                    text: &[0xfeff],
                    column,
                    width: 0,
                    revision: mark.revision,
                    blank: false,
                    tab: None,
                    format_index: Some(index),
                    preceding_fragment,
                    collapsed_format: self.row.format_flags(index) & COLLAPSED_FORMAT_ITEM != 0,
                    recorded: shifted.map_or(false, |columns| columns.contains_format(index)),
                    tab_emitted: false,
                });
            }
            if column >= self.end { return None; }
            if let Some(padding) = self.detached_padding.as_slice().first() {
                if column >= padding.end {
                    self.detached_padding.next();
                    continue;
                }
                if column >= padding.start {
                    self.column = padding.end;
                    self.detached_padding.next();
                    continue;
                }
            }
            let cell = self.row.cells.get(column).copied();
            self.column += 1;
            if cell.map_or(false, |cell| cell.width < 0) { continue; }
            let tab = loop {
                match self.tabs.peek() {
                    Some(span) if span.end as usize <= column => { self.tabs.next(); }
                    Some(span) if span.start as usize <= column => break Some(**span),
                    _ => break None,
                }
            };
            let graphic = cell.filter(|cell| cell.width > 0);
            if graphic.is_none() && tab.is_none() && (self.recorded_wrap_padding.contains(&(column as u16))
                || cell.map_or(false, |c| c.blank.display_only())) {
                continue;
            }
            return Some(RowItem {
                text: graphic.map_or(&[32u16][..], |cell| self.row.text(cell)),
                column,
                width: graphic.map_or(1, |cell| cell.width as u16),
                revision: cell.map_or(0, |cell| cell.revision),
                blank: graphic.is_none(),
                tab,
                format_index: None,
                preceding_fragment: false,
                collapsed_format: false,
                recorded: shifted.map_or(false, |columns| columns.contains(column)),
                tab_emitted: tab.map_or(false, |span| self.emitted_tabs.binary_search(&span.start).is_ok()),
            });
        }
    }
}

impl Row {
    // A reflow rebuilds row identities and caches even when every item stays
    // in the same place. Compare the placement that Terminal would capture.
    fn same_terminal_placement(&self, other: &Row) -> bool {
        fn graphics(row: &Row) -> impl Iterator<Item = (usize, i16, i64)> + '_ {
            row.cells.iter().enumerate().filter(|(_, cell)| cell.width > 0)
                .map(|(col, cell)| (col, cell.width, cell.revision))
        }
        let tab = |t: &TabSpan| (t.origin, t.start, t.end, t.offset, t.width);
        let mark = |m: &FormatView| (m.column, m.scalar);
        self.soft == other.soft && (!self.soft || self.recording_end(true) == other.recording_end(true))
            && graphics(self).eq(graphics(other))
            && self.tabs.iter().map(tab).eq(other.tabs.iter().map(tab))
            && self.format_views().iter().map(mark).eq(other.format_views().iter().map(mark))
    }

    fn new(id: i64, columns: usize) -> Self {
        Self {
            id,
            logical: LogicalPosition::start(id),
            revision: 1,
            content_revision: 1,
            submitted_revision: -1,
            tab_revision: 0,
            cells: Vec::with_capacity(columns),
            arena: Vec::with_capacity(columns * 2),
            plain: Vec::new(),
            positions: Vec::new(),
            submitted: None,
            shifted_submission: None,
            split_recording: None,
            tabs: Vec::new(),
            formats: None,
            wrapped_columns: 0,
            display_wrap_columns: 0,
            recorded_wrap_padding: 0..0,
            reflow_padding_width: 0,
            wrap_padding_flags: 0,
            archived_preceding_soft: 0,
            margin_prefix_end: 0,
            graphics: GraphicColumns::default(),
            positioned_wrap_anchors: PositionedWrapAnchors::default(),
            positioned_graphic_query: Default::default(),
            excluded: false,
            soft: false,
            state: ROW_DIRTY,
        }
    }
    fn recycle(&mut self, id: i64) {
        self.id = id;
        self.logical = LogicalPosition::start(id);
        self.revision = 1;
        self.content_revision = 1;
        self.submitted_revision = -1;
        self.tab_revision = 0;
        self.cells.clear();
        self.graphics = GraphicColumns::default();
        self.positioned_wrap_anchors = PositionedWrapAnchors::default();
        self.positioned_graphic_query.set(0);
        self.arena.clear();
        self.plain.clear();
        self.positions = Vec::new();
        self.reset_submission();
        self.tabs.clear();
        if let Some(formats) = &mut self.formats {
            formats.views.clear();
            formats.flags.clear();
            formats.positioned = 0;
        }
        self.wrapped_columns = 0;
        self.display_wrap_columns = 0;
        self.recorded_wrap_padding = 0..0;
        self.wrap_padding_flags = 0;
        self.reflow_padding_width = 0;
        self.excluded = false;
        self.soft = false;
        self.state = ROW_DIRTY;
    }
    fn dirty(&self) -> bool { self.state & ROW_DIRTY != 0 }
    fn owns_pending_edit_ending_at(&self, last_row: i64) -> bool {
        self.split_edits().iter().any(|edit| edit.last_row == last_row && !self.split_edit_restored(edit))
    }

    fn has_pending_split_edit(&self) -> bool {
        // Shortening may still be due after the cell edit was restored.
        self.state & ROW_SPLIT_REVISION_SOURCE != 0 && self.has_cell_revision()
    }

    fn has_pending_recording_split(&self) -> bool { self.state & ROW_PENDING_RECORDING_SPLIT != 0 }
    fn is_pending_recording_gap(&self) -> bool {
        self.has_pending_recording_split() && self.wrapped_columns == 0 && !self.has_recording_content()
    }
    fn is_unedited_inserted_row(&self) -> bool {
        self.is_inserted_recording_row() && self.split_edits().is_empty()
    }

    fn is_inserted_recording_row(&self) -> bool {
        self.state & ROW_INSERTED_RECORDING_ROW != 0
    }
    fn finish_pending_recording_split(&mut self) {
        self.finish_recording_split_link();
        self.state &= !ROW_SPLIT_REVISION_SOURCE;
        self.split_recording = None;
    }

    fn finish_recording_split_link(&mut self) {
        self.state &= !(ROW_PENDING_RECORDING_SPLIT | ROW_RECORDING_CONTINUATION | ROW_RECORDING_BREAK
            | ROW_INSERTED_RECORDING_ROW);
        if !self.soft || self.wrap_padding_flags & SPLIT_EXTENSION_WRAP == 0 {
            self.trim_recording_wrap();
        }
        self.wrap_padding_flags &= !SPLIT_EXTENSION_WRAP;
    }

    fn remember_split_edit(&mut self, first_row: i64, last_row: i64, empty_baseline: bool) {
        self.state |= ROW_SPLIT_REVISION_SOURCE;
        // Record every changed grapheme column, including the saved cells
        // covered by a new wide glyph and the cells removed by an erase.
        if let Some(prior) = self.submitted.as_ref().filter(|_| self.shifted_submission.is_none()) {
            let mut saved = prior.items().peekable();
            let mut columns = Vec::new();
            for item in self.items(self.recording_end(self.soft)) {
                let key = item.key();
                while let Some(old) = saved.next_if(|old| old.key() < key) { columns.push(old.column as u16); }
                let old = saved.next_if(|old| old.key() == key);
                if !old.map_or(false, |old| item.matches_saved_item(&old)) { columns.push(item.column as u16); }
            }
            columns.extend(saved.map(|item| item.column as u16));
            columns.dedup();
            if let Some(split) = &self.split_recording {
                // An edit made after this row was first split can belong to
                // a smaller logical line, even on the same physical row.
                columns.retain(|column| !split.edits.iter().any(|edit| edit.columns.binary_search_by_key(column, |slot| slot.column).is_ok()));
            }
            if !columns.is_empty() {
                self.split_recording.get_or_insert_with(Box::default).edits.push(SplitEdit { first_row, last_row, columns: columns.into_iter().map(SplitColumn::new).collect(), restored_before_write: false, empty_baseline, candidates: Default::default() });
            }
        }
    }

    fn matches_split_column(&self, prior: &RecordedRow, column: u16, empty_baseline: bool) -> bool {
        #[cfg(test)]
        SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.set(visits.get() + 1));
        let column = column as usize;
        let mut live = self.items_from(self.recording_end(self.soft && !empty_baseline), column)
            .take_while(|item| item.column == column)
            .filter(|item| !empty_baseline || !item.blank || item.tab.is_some());
        let mut saved = prior.items_from(column).take_while(|item| item.column == column);
        loop {
            match (live.next(), saved.next()) {
                (Some(item), Some(old)) if item.matches_saved_item(&old) => {}
                (None, None) => break true,
                _ => break false,
            }
        }
    }

    fn split_edit_restored(&self, edit: &SplitEdit) -> bool {
        edit.restored_before_write || self.submitted.as_ref().map_or(false, |prior| {
            let matches = |column| self.matches_split_column(prior, column, edit.empty_baseline);
            while let Some(head) = edit.candidates.get() {
                let slot = &edit.columns[usize::from(head.get() - 1)];
                if !matches(slot.column) { return false; }
                edit.candidates.set(slot.next.take().filter(|&next| next != head));
            }
            // Reflow and structural edits can move a saved column. Verify
            // the baseline before declaring the edit completely restored.
            if let Some(index) = edit.columns.iter().position(|slot| !matches(slot.column)) {
                edit.reconsider(index);
                return false;
            }
            true
        })
    }

    // A new write at a restored column starts another revision. Preserve
    // the completion of the earlier edit even when the bytes differ again.
    fn remember_completed_edits(&mut self, touched: Range<usize>) {
        for i in 0..self.split_edits().len() {
            let edit = &self.split_edits()[i];
            let first = edit.columns.partition_point(|slot| usize::from(slot.column) < touched.start);
            if edit.restored_before_write || !edit.columns.get(first).map_or(false, |slot| usize::from(slot.column) < touched.end) {
                continue;
            }
            if self.split_edit_restored(edit) {
                self.split_recording.as_mut().unwrap().edits[i].restored_before_write = true;
            } else {
                for index in first..edit.columns.len() {
                    if usize::from(edit.columns[index].column) >= touched.end { break; }
                    edit.reconsider(index);
                }
            }
        }
    }

    fn remember_split_body(&mut self) {
        if self.split_body().is_some() || !self.has_recording_content() { return; }
        let mut body = Box::<RecordedColumns>::default();
        body.formats.resize(self.format_views().len(), true);
        for item in self.items(self.recording_end(self.soft)).filter(|item| item.width != 0 && (!item.blank || item.tab.is_some())) {
            body.add(item.column, item.column + usize::from(item.width));
        }
        self.split_recording.get_or_insert_with(Box::default).body = Some(body);
    }

    fn split_body(&self) -> Option<&RecordedColumns> {
        self.split_recording.as_ref().and_then(|split| split.body.as_deref())
    }

    fn split_edits(&self) -> &[SplitEdit] {
        self.split_recording.as_ref().map_or(&[], |split| split.edits.as_slice())
    }
    fn joins_submitted_line(&self) -> bool { self.state & ROW_JOINS_SUBMISSION != 0 }
    fn separates_submissions_at_edge(&self) -> bool { self.ends_text_submission() || self.joins_submitted_line() }
    fn has_detached_end(&self) -> bool {
        self.submitted.as_ref().map_or(false, |prior| prior.end_kind.detached())
    }
    fn separates_submissions(&self) -> bool {
        self.separates_submissions_at_edge() || self.last_interior_submission_join().is_some()
    }

    fn has_fixed_recording_prefix(&self) -> bool {
        !self.excluded && self.soft && self.tabs.iter().all(|tab| tab.intact()) && self.fully_submitted()
            && !self.separates_submissions()
            && self.submitted.as_ref().map_or(false, |prior| {
                let end = self.recording_end(true);
                if prior.recorded_positions().is_empty() { return self.tabs.is_empty() && prior.text.len() == end; }
                let comparison = prior.compare(self.items(end));
                !comparison.revised && !comparison.pending && !comparison.tab_shapes_changed
            })
    }

    fn wholly_replaces_split_body(&self) -> bool {
        if let Some(body) = self.split_body() {
            return body.end() == 0 && !body.formats.contains(&true);
        }
        if self.state & ROW_SPLIT_REVISION_SOURCE != 0 { return false; }
        let prior = match &self.submitted {
            Some(prior) if !prior.text.is_empty() => prior,
            _ => return false,
        };
        let mut saved = prior.items().peekable();
        let mut body = self.items(self.recording_end(false)).peekable();
        body.peek().is_some() && !body.any(|item| {
            let key = item.key();
            while saved.next_if(|old| old.key() < key).is_some() {}
            saved.peek().map_or(false, |old| old.key() == key && old.text == item.text)
        })
    }
    fn last_interior_submission_join(&self) -> Option<usize> {
        self.submitted.as_ref().and_then(|prior| prior.submission_joins().last())
    }
    fn shortened_submission(&self) -> bool { self.state & ROW_SHORTENED_SUBMISSION != 0 }
    fn mark_shortened_submission(&mut self) {
        if let Some(split) = &mut self.split_recording {
            split.inherited_scroll_revisions.clear();
        }
        self.state |= ROW_SHORTENED_SUBMISSION;
    }

    fn inherit_scroll_revision(&mut self, owner: i64) {
        if !self.shortened_submission() || !self.inherited_scroll_revisions().is_empty() {
            self.state |= ROW_SHORTENED_SUBMISSION;
            let owners = &mut self.split_recording.get_or_insert_with(Box::default).inherited_scroll_revisions;
            if !owners.contains(&owner) { owners.push(owner); }
        }
    }

    fn inherit_extension_revision(&mut self, mut extension: Vec<i64>) {
        if self.shortened_submission() && self.inherited_scroll_revisions().is_empty() { return; }
        self.state |= ROW_SHORTENED_SUBMISSION;
        let owners = &mut self.split_recording.get_or_insert_with(Box::default).inherited_scroll_revisions;
        if !owners.is_empty() {
            let existing: std::collections::HashSet<_> = owners.iter().copied().collect();
            extension.retain(|id| !existing.contains(id));
        }
        if owners.is_empty() { *owners = extension; }
        else { owners.append(&mut extension); }
    }

    fn release_inherited_revision(&mut self, owner: i64) {
        if let Some(split) = &mut self.split_recording {
            if let Some(index) = split.inherited_scroll_revisions.iter().position(|&id| id == owner) {
                split.inherited_scroll_revisions.swap_remove(index);
                if split.inherited_scroll_revisions.is_empty() { self.state &= !ROW_SHORTENED_SUBMISSION; }
            }
        }
    }

    fn inherited_scroll_revisions(&self) -> &[i64] {
        self.split_recording.as_ref().map_or(&[], |split| split.inherited_scroll_revisions.as_slice())
    }

    fn promote_submission_join(&mut self, column: usize) {
        let prior = match &mut self.submitted { Some(prior) => prior, None => return };
        if prior.recording_joins_from(column).next() == Some((column, true))
            && (prior.is_collapsed_format(column)
                || prior.items_from(column).any(|item| item.key() >= submission_join_key(column)))
        {
            return;
        }
        match prior.take_submission_join(column) {
            Some(true) => prior.detach_tail(),
            Some(false) => self.state |= ROW_JOINS_SUBMISSION,
            None => return,
        }
        if prior.text.is_empty() && prior.boundary_count == 0 && prior.end_kind == SubmissionEnd::None
            && !prior.finalized && !prior.complete
        {
            self.submitted = None;
        }
    }

    fn clear_submission_joins(&mut self) {
        self.state &= !ROW_JOINS_SUBMISSION;
        if let Some(prior) = &mut self.submitted {
            prior.clear_submission_joins();
        }
    }

    fn reopen_submission_suffix(&mut self, column: usize) {
        if let Some(prior) = &mut self.submitted {
            if prior.split_at_boundary(column).is_some() {
                prior.complete = false;
                self.shifted_submission = None;
            }
        }
    }

    fn reopen_submission_prefix(&mut self, column: usize) {
        if let Some(prior) = &self.submitted {
            self.submitted = Some(prior.retained_suffix(column));
            self.shifted_submission = None;
        }
    }

    fn bytes(&self) -> usize {
        self.cells.capacity() * size_of::<CellView>()
            + self.arena.capacity() * 2
            + self.plain.capacity() * 2
            + self.positions.capacity() * size_of::<TextPosition>()
            + self.submitted.as_ref().map_or(0, |s| {
                s.text.capacity() * 2 + s.positions.capacity() * size_of::<RecordedColumn>()
            })
            + self.shifted_submission.as_ref().map_or(0, |columns| {
                size_of::<RecordedColumns>() + columns.formats.capacity()
            })
            + self.split_recording.as_ref().map_or(0, |split| size_of::<SplitRecording>()
                + split.inherited_scroll_revisions.capacity() * size_of::<i64>()
                + split.edits.capacity() * size_of::<SplitEdit>()
                + split.edits.iter().map(|edit| edit.columns.capacity() * size_of::<SplitColumn>()).sum::<usize>()
                + split.body.as_ref().map_or(0, |body| size_of::<RecordedColumns>() + body.formats.capacity()))
            + self.tabs.capacity() * size_of::<TabSpan>()
            + self.formats.as_ref().map_or(0, |formats| formats.bytes())
    }
    fn pending_units(&self) -> u64 {
        if self.excluded || self.fully_submitted() {
            0
        } else {
            self.potential_units()
        }
    }
    fn has_pending_recording(&self) -> bool {
        self.may_revise_submitted_text() || self.pending_units() != 0
    }
    fn fully_submitted(&self) -> bool {
        self.submission_is_current() && self.submitted.as_ref().map_or(false, |prior| {
            prior.complete && (self.wrapped_columns == 0 || prior.column_end() >= usize::from(self.wrapped_columns))
        })
    }

    fn submission_is_current(&self) -> bool {
        self.submitted_revision == self.content_revision && self.wrap_padding_flags & UNSUBMITTED_TAB_LAYOUT == 0
    }

    fn tab_comparison_column(&self) -> Option<u8> {
        ((self.tab_revision >> 60) as u8).checked_sub(1)
    }

    fn set_tab_comparison_column(&mut self, column: Option<u8>) {
        // Tabs use eight-column stops. Keep the unresolved comparison basis
        // beside the revision without increasing every retained row's charge.
        self.tab_revision = self.tab_revision & ((1 << 60) - 1)
            | column.map_or(0, |column| u64::from(column + 1) << 60);
    }

    fn change_tab_revision(&mut self) {
        self.tab_revision = self.tab_revision & !((1 << 60) - 1)
            | (self.tab_revision.wrapping_add(1) & ((1 << 60) - 1));
        self.wrap_padding_flags |= UNSUBMITTED_TAB_LAYOUT;
    }

    fn accept_submission(&mut self) {
        self.submitted_revision = self.content_revision;
        self.wrap_padding_flags &= !UNSUBMITTED_TAB_LAYOUT;
    }

    fn accept_recording_tab_spelling(&mut self, columns: Range<usize>) {
        // A column edit retains its original receipt and comparison basis.
        // Accepting an equivalent layout must not erase the inverse layout.
        if self.tab_comparison_column().is_some() { return; }
        if self.tabs.is_empty()
            && self.wrap_padding_flags & UNSUBMITTED_TAB_LAYOUT == 0 { return; }
        if let Some(prior) = &mut self.submitted {
            let first = self.tabs.partition_point(|tab| usize::from(tab.end) <= columns.start);
            let past = self.tabs.partition_point(|tab| (tab.start as usize) < columns.end);
            prior.accept_tab_spans(columns, &self.tabs[first..past]);
        }
    }

    fn has_pending_tab_context(&self) -> bool {
        !self.tabs.is_empty() && self.wrap_padding_flags & UNSUBMITTED_TAB_LAYOUT != 0
    }
    fn potential_units(&self) -> u64 {
        (self.arena.len()
            + self.cells.len().max(usize::from(self.wrapped_columns))
            + self.tab_extent()
            + self.format_units()) as u64
    }
    fn plain_growth_bound(&self) -> u64 {
        self.potential_units() * 32 + 128
    }
    fn contains_recordable_text(&self) -> bool {
        self.wrapped_columns != 0 || self.has_text_content()
    }
    fn has_text_content(&self) -> bool {
        !self.format_views().is_empty() || self.has_recording_cells()
    }
    fn has_recording_cells(&self) -> bool {
        !self.tabs.is_empty() || self.has_live_graphic()
    }
    fn has_recording_column_anchor(&self) -> bool {
        self.format_views().last().map_or(false, |mark| mark.column != 0)
            || self.formats.as_ref().map_or(false, |formats| formats.positioned != 0)
            || self.has_recording_cells()
    }

    fn format_units(&self) -> usize {
        self.format_views().len() + self.format_views().last().map_or(0, |mark| mark.column as usize)
    }
    fn format_views(&self) -> &[FormatView] {
        self.formats.as_ref().map_or(&[], |formats| formats.views.as_slice())
    }

    fn format_on_preceding_fragment(&self, index: usize) -> bool {
        self.format_flags(index) & PRECEDING_FORMAT != 0
    }

    fn format_flags(&self, index: usize) -> u8 {
        self.formats.as_ref().and_then(|formats| formats.flags.get(index)).copied().unwrap_or(0)
    }

    fn add_format(&mut self, column: usize, revision: i64, flags: u8) -> Result<usize, i32> {
        let column = column as u32;
        let start = self.format_views().partition_point(|mark| mark.column < column);
        let end = self.format_views().partition_point(|mark| mark.column <= column);
        if end - start >= 256 {
            return Err(RESOURCE);
        }
        let index = if flags == PRECEDING_FORMAT {
            (start..end).find(|&index| self.format_flags(index) & COLLAPSED_FORMAT_ITEM != 0).unwrap_or(end)
        } else { end };
        self.formats.get_or_insert_with(Box::default).insert(
            index,
            FormatView {
                revision,
                column,
                scalar: 0xfeff,
            },
            flags,
        );
        for columns in self.shifted_submission.iter_mut().chain(self.split_recording.iter_mut().flat_map(|split| &mut split.body)) {
            columns.formats.resize(self.formats.as_ref().unwrap().views.len() - 1, false);
            columns.formats.insert(index, false);
        }
        self.invalidate();
        Ok(index)
    }

    fn receive_format(&mut self, column: usize, revision: i64, preceding_fragment: bool, recording: bool) -> Result<(), i32> {
        // A received mark anchors the gap from the last graphic up to its
        // display address, including slots retained across earlier reflows.
        let gap = (self.wrap_padding_flags & STABLE_WRAP_PROJECTION != 0).then(|| self.recording_end(false)..column);
        let fills_exposed_tail = self.fills_exposed_tab_tail(column);
        self.remember_completed_edits(column..column + 1);
        let flags = if preceding_fragment { PRECEDING_FORMAT } else if column != 0 { POSITIONED_FORMAT } else { 0 };
        let index = self.add_format(column, revision, flags)?;
        if recording {
            let formats = self.formats.as_mut().unwrap();
            formats.flags.resize(formats.views.len(), 0);
            formats.flags[index] |= UNWRITTEN_FORMAT;
        }
        if let Some(gap) = gap {
            for cell in self.cells.iter_mut().take(gap.end).skip(gap.start) { cell.blank.set_display_only(false); }
        }
        self.keep_interior_wrap_padding(column, 0, false);
        if fills_exposed_tail { self.shorten_exposed_tab_tail(); }
        self.extend_flushed_submission(column);
        if let Some(prior) = &self.submitted {
            let column = self.format_views()[index].column;
            let first = self.format_views()[..index].partition_point(|mark| mark.column < column);
            let recorded = prior.contains_format(column, index - first);
            if let Some(columns) = &mut self.shifted_submission {
                columns.formats[index] = recorded;
            }
            if recorded { self.check_restoration_after_edit(); }
        }
        Ok(())
    }

    fn retain_formats(&mut self, mut keep: impl FnMut(&FormatView) -> bool) {
        let formats = match &mut self.formats { Some(formats) => formats, None => return };
        let mut inherited = self.split_recording.as_mut().and_then(|split| split.body.as_mut());
        for columns in self.shifted_submission.iter_mut().chain(inherited.iter_mut().map(|body| &mut **body)) {
            columns.formats.resize(formats.views.len(), false);
        }
        let flags = &mut formats.flags;
        let positioned = &mut formats.positioned;
        let mut index = 0;
        let mut retained = 0;
        formats.views.retain(|mark| {
            let keep = keep(mark);
            if keep {
                for columns in self.shifted_submission.iter_mut().chain(inherited.iter_mut().map(|body| &mut **body)) {
                    columns.formats[retained] = columns.formats[index];
                }
                if !flags.is_empty() { flags[retained] = flags[index]; }
                retained += 1;
            } else if flags.get(index).map_or(false, |&flags| flags & POSITIONED_FORMAT != 0) {
                *positioned -= 1;
            }
            index += 1;
            keep
        });
        flags.truncate(retained);
        for columns in self.shifted_submission.iter_mut().chain(inherited) {
            columns.formats.truncate(retained);
        }
    }
    fn invalidate(&mut self) {
        self.wrap_padding_flags &= !KNOWN_MARGIN_PREFIX;
        self.revision += 1;
        self.content_revision += 1;
        self.state |= ROW_DIRTY;
    }
    fn text(&self, c: CellView) -> &[u16] {
        if c.length == NULL {
            &[]
        } else {
            &self.arena[c.offset as usize..c.offset as usize + c.length as usize]
        }
    }

    fn terminal_pending(&self) -> (u64, usize) {
        #[cfg(test)]
        recording_work::visit(&recording_work::ACCOUNTED);
        let mask = CellView::UNWRITTEN | CellView::RETIREMENT_CAPTURE;
        let mut cells = 0;
        let mut items = 0;
        for cell in &self.cells {
            if cell.glyph_flags & mask != 0 { cells += cell.width.max(0) as u64; items += 1; }
        }
        for tab in &self.tabs {
            if tab.terminal_flags & mask != 0 { cells += u64::from(tab.end - tab.start); items += 1; }
        }
        if let Some(formats) = &self.formats {
            items += formats.flags.iter().filter(|f| **f & (UNWRITTEN_FORMAT | RETIRING_FORMAT) != 0).count();
        }
        (cells, items)
    }
    fn glyph_columns(&self, start: usize, end: usize) -> Range<usize> {
        let first = start.saturating_sub(usize::from(self.cells.get(start).map_or(false, |cell| cell.width == -1)));
        let last = end + usize::from(self.cells.get(end).map_or(false, |cell| cell.width == -1));
        first..last
    }

    fn clear_cells(&mut self, start: usize, end: usize, revision: i64) -> bool {
        if start >= end { return false; }
        self.clear_glyph_cells(self.glyph_columns(start, end), revision, None)
    }

    fn clear_glyph_cells(&mut self, Range { start, end }: Range<usize>, revision: i64, tab_glyph: Option<usize>) -> bool {
        self.invalidate_positioned_graphics(start..end);
        for columns in self.shifted_submission.iter_mut().chain(self.split_recording.iter_mut().flat_map(|split| &mut split.body)) {
            columns.clear(start, end);
        }
        self.erase_tab_columns(start as u16, end as u16);
        if start >= self.cells.len() || end <= start {
            return false;
        }
        let end = end.min(self.cells.len());
        if self.graphics.witness().map_or(false, |column| (start..end).contains(&column)) {
            self.graphics.set_witness(None);
        }
        let mut text_changed = false;
        let mut erased_tab_follower = false;
        let trims_tab_slots = self.trimmed_wrap_padding();
        let separated_tab_follower = tab_glyph.map_or(false, |column| {
            self.cells.get(column + 2).map_or(true, |cell| cell.width == 0)
        });
        for (column, cell) in (start..end).zip(&mut self.cells[start..end]) {
            if cell.width != 0 {
                text_changed = true;
                self.graphics.set_count(self.graphics.count() - u16::from(cell.width > 0));
                if column != 0 && cell.width > 0 && cell.anchors_wrap_padding {
                    self.positioned_wrap_anchors.remove(1);
                }
                let mut blank = crate::BlankProvenance::default();
                if cell.blank.after_tab() {
                    erased_tab_follower |= cell.width > 0;
                    blank.remember_tab_tail();
                    if cell.width == 2 {
                        blank.remember_wide_tab_tail();
                        self.wrap_padding_flags |= HAS_ERASED_WIDE_TAB_TAIL;
                    }
                }
                if cell.blank.replaced_tab_slot() {
                    blank.remember_replaced_tab_slot();
                    if cell.width == 2 && self.tabs.last().map_or(false, |tab|
                        tab.original_columns().end == column + 1) {
                        blank.remember_wide_tab_tail();
                    }
                    if trims_tab_slots && self.tabs.last().map_or(false, |tab| usize::from(tab.end) > column + 1
                        && usize::from(tab.start.saturating_sub(tab.offset)) < column)
                        && cell.width == 1 && cell.length == 1
                        && self.arena[cell.offset as usize] != 32 {
                        blank.set_display_only(true);
                    }
                }
                *cell = CellView {
                    revision, blank,
                    ..CellView::blank(Style::default())
                };
            } else {
                let revision = cell.revision;
                let blank = cell.blank;
                let glyph_flags = cell.glyph_flags & CellView::CONSUMED_TAB_SLOT;
                *cell = CellView {
                    revision, blank, glyph_flags,
                    ..CellView::blank(Style::default())
                };
            }
        }
        // Keep the relationship on the surviving glyph if its follower was
        // erased first. Later erases can use it without rescanning the tail.
        if let Some(column) = tab_glyph.filter(|_| erased_tab_follower) {
            self.cells[column].blank.remember_erased_tab_follower(separated_tab_follower);
        }
        while self
            .cells
            .last()
            .map_or(false, |c| c.width == 0 && c.blank == Default::default() && c.style() == Style::default())
        {
            self.cells.pop();
        }
        // Erasing default cells can shorten the backing row. A following
        // insertion must shift the remaining bound, even when no clip runs.
        let end = if self.graphics.count() == 0 { 0 } else { self.graphics.extent().min(self.cells.len()) };
        self.graphics.set_extent(end);
        text_changed
    }
    fn erase_tab_columns(&mut self, start: u16, end: u16) -> bool {
        // Spans are ordered and disjoint, so only the edge spans may survive.
        let first = self.tabs.partition_point(|tab| tab.end <= start);
        let after = self.tabs.partition_point(|tab| tab.start < end);
        if first >= after {
            return false;
        }
        if let Some(body) = self.split_recording.as_mut().and_then(|split| split.body.as_mut()) {
            for tab in &self.tabs[first..after] {
                body.clear(usize::from(start.max(tab.start)), usize::from(end.min(tab.end)));
            }
        }
        let mut left = self.tabs[first];
        let mut right = self.tabs[after - 1];
        left.discard_clipped_suffix();
        right.discard_clipped_suffix();
        let left = (left.start < start).then(|| TabSpan { end: start, ..left });
        let right = (end < right.end).then(|| TabSpan {
            start: end,
            offset: right.offset + end - right.start,
            ..right
        });
        self.tabs.splice(first..after, left.into_iter().chain(right));
        self.change_tab_revision();
        self.state |= ROW_DIRTY;
        true
    }
    fn compact_arena(&mut self) {
        let mut compact = Vec::with_capacity(self.cells.len() * 2);
        for c in &mut self.cells {
            if c.length != NULL {
                let start = c.offset as usize;
                let len = c.length as usize;
                c.offset = compact.len() as u32;
                compact.extend_from_slice(&self.arena[start..start + len]);
            }
        }
        self.arena = compact;
    }
    fn write(
        &mut self,
        column: usize,
        value: &[u16],
        width: usize,
        style: Style,
        revision: i64,
    ) -> Result<bool, i32> {
        if column < self.cells.len() {
            let old = self.cells[column];
            if old.width as usize == width && self.text(old) == value {
                if old.style() != style {
                    self.revision += 1;
                    for index in column..column + width {
                        self.cells[index].foreground = style.fg;
                        self.cells[index].background = style.bg;
                        self.cells[index].flags = style.flags;
                    }
                }
                return Ok(false);
            }
        }
        let covered_input_space = width == 2 && self.cells.get(column + 1).map_or(false, |cell| {
            cell.covered_input_space || cell.width == 1 && self.text(*cell) == [32]
        });
        let same_footprint = self.cells.get(column).map_or(false, |cell| cell.width == width as i16);
        let glyph = self.glyph_columns(column, column + width);
        let margin_cache = if same_footprint {
            self.wrap_padding_flags & KNOWN_MARGIN_PREFIX
        } else {
            self.unaffected_margin_cache(glyph.end)
        };
        self.clear_glyph_cells(glyph, revision, None);
        self.invalidate();
        self.wrap_padding_flags |= margin_cache;
        if self.arena.len() > self.cells.len().max(128) * 8 {
            self.compact_arena();
        }
        if self.arena.len() + value.len() > 1024 * 1024 || value.len() > 512 {
            return Err(RESOURCE);
        }
        if self.cells.len() < column + width {
            self.cells
                .resize(column + width, CellView::blank(Style::default()));
        }
        let offset = self.arena.len() as u32;
        self.arena.extend_from_slice(value);
        self.cells[column] = CellView {
            revision,
            offset,
            length: value.len() as u16,
            width: width as i16,
            foreground: style.fg,
            background: style.bg,
            flags: style.flags,
            covered_input_space: false,
            glyph_flags: 0,
            anchors_wrap_padding: false,
            blank: Default::default(),
        };
        if width == 2 {
            self.cells[column + 1] = CellView {
                width: -1,
                covered_input_space,
                ..CellView::blank(style)
            };
        }
        self.graphics.set_count(self.graphics.count() + 1);
        if self.graphics.witness().is_none() { self.graphics.set_witness(Some(column)); }
        self.graphics.set_extent(self.graphics.extent().max(column + width));
        Ok(true)
    }
    fn anchor_tab_columns_before(&mut self, column: usize) {
        for cell in self.cells.iter_mut().take(column).rev() {
            #[cfg(test)]
            TAB_TAIL_VISITS.with(|visits| visits.set(visits.get() + 1));
            if !cell.blank.after_tab() || !cell.blank.display_only() { break; }
            cell.blank.set_display_only(false);
        }
    }

    fn write_received(
        &mut self,
        column: usize,
        value: &[u16],
        width: usize,
        columns: usize,
        style: Style,
        revision: i64,
        starts_recording_line: bool,
    ) -> Result<(), i32> {
        let clears_wide_tail = self.cells.get(column + width).map_or(false, |cell| cell.width == -1);
        let exposes_tab_tail = clears_wide_tail && self.cells.get(column + width - 1)
            .map_or(false, |cell| cell.blank.replaced_tab_slot());
        if !self.split_edits().is_empty() && !self.cells.get(column).map_or(false, |cell| cell.width == width as i16 && self.text(*cell) == value) {
            self.remember_completed_edits(self.glyph_columns(column, column + width));
        }
        let writes_recorded_space = value == [32] && !clears_wide_tail && self.promoted_wrap_padding()
            && self.recorded_wrap_padding.contains(&(column as u16));
        let fills_tab_tail = self.cells.get(column).map_or(false, |cell| cell.blank.after_tab());
        let fills_exposed_tail = self.fills_exposed_tab_tail(column);
        let tab = self.tabs.partition_point(|tab| usize::from(tab.end) <= column);
        // Original tab membership outlives the glyph that covered it. An
        // overlapping write can expose a blank half before a later write
        // occupies that same consumed slot.
        let base = column.saturating_sub(usize::from(self.cells.get(column).map_or(false, |cell| cell.width == -1)));
        let replaces_live_tab_slot = self.tabs.get(tab).map_or(false, |tab| usize::from(tab.start) <= column);
        let projected_tab_head = self.cells.get(column).map_or(false, |cell| cell.glyph_flags & CellView::PROJECTED_TAB_HEAD != 0)
            || replaces_live_tab_slot && self.tabs[tab].original_columns().start == column;
        let inherits_tab_slot = self.cells.get(base..(column + width).min(self.cells.len()))
            .map_or(false, |cells| cells.iter().any(|cell| cell.blank.replaced_tab_slot() || cell.glyph_flags & CellView::CONSUMED_TAB_SLOT != 0));
        let replaces_tab_slot = replaces_live_tab_slot || inherits_tab_slot;
        let retains_position = self.cells.get(column).map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding)
            || value != [32] && column.checked_sub(1).and_then(|column| self.cells.get(column))
                .map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding && self.text(*cell) != [32]);
        if !self.trimmed_wrap_padding() && self.soft && width != 0 && value != [32]
            && column != 0 && self.tabs.is_empty() && self.wrapped_columns < self.display_wrap_columns && self.text_end() == 0 {
            // A new visible item needs the leading columns of its current
            // fragment, even if an intervening reflow saw only erased cells.
            for cell in self.cells.iter_mut().take(column).rev()
                .take_while(|cell| cell.width == 0 && cell.blank.display_only()) {
                cell.blank.set_display_only(false);
            }
        }
        if self.write(column, value, width, style, revision)? {
            if retains_position { self.set_wrap_anchor(column, true); }
            if fills_tab_tail { self.cells[column].blank.remember_tab_tail(); }
            if base < column && replaces_tab_slot && self.trimmed_wrap_padding() {
                // The uncovered leading half was consumed by this write, even
                // if the next operation only erases its now-empty display cell.
                self.cells[base].blank.set_display_only(true);
            }
            if replaces_tab_slot { self.cells[column].blank.remember_replaced_tab_slot(); }
            if projected_tab_head { self.cells[column].glyph_flags |= CellView::PROJECTED_TAB_HEAD; }
            if inherits_tab_slot && !replaces_live_tab_slot { self.cells[column].remember_inherited_tab_slot(); }
            if exposes_tab_tail && self.trimmed_wrap_padding() {
                // The uncovered half no longer displays a glyph, but still owns
                // the original tab slot consumed by a later write or erase.
                self.cells[column + width].blank.set_display_only(true);
                self.cells[column + width].blank.remember_replaced_tab_slot();
            }
            // A received glyph anchors the physical interval after a tab.
            // Until that write, those slots only position the next screen row.
            self.anchor_tab_columns_before(column);
            self.keep_interior_wrap_padding(column, width, value != [32]);
            if fills_exposed_tail {
                self.shorten_exposed_tab_tail();
            }
            let matches_saved = self.submitted.as_ref().map_or(false, |prior| prior.matches_cell(column, value, width));
            if clears_wide_tail && self.trimmed_wrap_padding() && !self.soft {
                // Replacing a shifted wide cell can uncover part of the
                // display gap before the continuation packed by reflow.
                let tail = column + width;
                if let Some(next) = self.cells[tail..].iter().position(|cell| cell.width > 0) {
                    if !self.cells[tail + next + 1..].iter().any(|cell| cell.width > 0)
                        && !self.tabs.iter().any(|tab| usize::from(tab.start) < tail + next && usize::from(tab.end) > tail)
                    {
                        self.recorded_wrap_padding = tail as u16..(tail + next) as u16;
                    }
                }
            }
            if clears_wide_tail && self.trimmed_wrap_padding() && self.soft && value == [32]
                && columns == usize::from(self.reflow_padding_width) && column + width + 1 == columns
            {
                self.recorded_wrap_padding = (column + width) as u16..columns as u16;
            }
            let inside_narrow_wrap = self.soft && columns < usize::from(self.reflow_padding_width);
            if clears_wide_tail && inside_narrow_wrap
                && (value != [32] || column != 0 || starts_recording_line)
                && usize::from(self.recorded_wrap_padding.start) == column + width + 1
                && !self.recorded_wrap_padding.is_empty()
            {
                // The cleared trailing half abuts existing omitted padding.
                self.recorded_wrap_padding.start = (column + width) as u16;
            }
            if (clears_wide_tail || matches_saved && !writes_recorded_space) && !inside_narrow_wrap
                && (value != [32] || !self.recorded_wrap_padding.is_empty())
            {
                self.trim_projected_wrap();
            }
            self.extend_flushed_submission(column);
            if let Some(prior) = &mut self.submitted {
                if matches_saved {
                    if let Some(columns) = &mut self.shifted_submission {
                        columns.add(column, column + width);
                    }
                    prior.check_restoration = true;
                }
            }
        }
        Ok(())
    }

    fn fills_exposed_tab_tail(&self, column: usize) -> bool {
        self.cells.get(column).map_or(false, |cell| cell.blank.after_tab()) && self.soft && self.promoted_wrap_padding()
            && self.wrapped_columns == self.display_wrap_columns
            && self.recorded_wrap_padding.end == self.wrapped_columns
            && self.tabs.last().map_or(false, |tab| tab.end == self.recorded_wrap_padding.start)
            && self.recorded_wrap_padding.contains(&(column as u16))
    }

    fn shorten_exposed_tab_tail(&mut self) {
        self.wrapped_columns = self.recorded_wrap_padding.start;
        self.set_promoted_wrap_padding(false);
    }

    fn keep_interior_wrap_padding(&mut self, column: usize, width: usize, replaces_left_content: bool) {
        let start = usize::from(self.recorded_wrap_padding.start);
        let end = usize::from(self.recorded_wrap_padding.end);
        // Reflow may place an unpositioned continuation after omitted leading
        // columns. A later write beyond that item needs its own position, but
        // does not give the existing item ownership of the preceding gap.
        if start < end && column > end
            && self.cells.get(end).map_or(false, |cell| cell.width > 0
                && column >= end + cell.width as usize && !cell.anchors_wrap_padding
                && !cell.blank.replaced_tab_slot()) {
            self.set_promoted_wrap_padding(true);
            if width > 0 && self.tabs.is_empty() && column < self.cells.len() { self.set_wrap_anchor(column, true); }
            return;
        }
        if self.promoted_wrap_padding() && self.positioned_wrap_anchors.retains_following()
            && column >= start && column <= end { return; }
        if self.recorded_wrap_padding.is_empty() || column < start && (!replaces_left_content || self.trimmed_wrap_padding())
            || self.submitted.as_ref().map_or(false, |prior| {
                prior.recording_joins_from(column.min(start) + 1)
                    .take_while(|&(join, _)| join <= column.max(start)).any(|(_, detached)| detached)
            })
        {
            return;
        }
        if column < start {
            self.recorded_wrap_padding = 0..0;
        } else {
            self.recorded_wrap_padding.start = ((column + width) as u16).min(self.recorded_wrap_padding.end);
        }
    }

    fn settle_restored_submission(&mut self) {
        let check = self.submitted.as_mut().map_or(false, |prior| std::mem::take(&mut prior.check_restoration));
        if !check || self.excluded { return; }
        let end = self.recording_end(self.soft);
        // An accepted equivalent layout is not an undo. Close the comparison
        // lifetime only when the original item geometry has actually returned.
        let comparison = if self.tab_comparison_column().is_some() {
            self.submitted.as_ref().unwrap().compare(self.items(end))
        } else { self.compare_submission(end) };
        if comparison.revised || comparison.pending || comparison.tab_shapes_changed
            || !self.recorded_columns_match(end, false)
        { return; }
        self.submitted.as_mut().unwrap().complete = true;
        self.shifted_submission = None;
        self.set_tab_comparison_column(None);
        if self.trimmed_wrap_padding() && !self.recorded_wrap_padding.is_empty() {
            self.state &= !ROW_SHORTENED_SUBMISSION;
        }
        self.accept_submission();
    }

    fn recorded_columns_match(&self, end: usize, matching_tab_spelling: bool) -> bool {
        // Equal text can still contain an identical, unsubmitted cell
        // moved into place by a column edit.
        self.shifted_submission.as_ref().map_or(true, |columns| {
            self.submitted.as_ref().map_or(false, |prior| {
                let mut expected = prior.live_columns(self, end);
                if matching_tab_spelling {
                    for item in self.items(end).filter(|item| item.blank && item.tab.is_some()) {
                        let column = item.column;
                        if item.recorded { expected.add(column, column + 1); }
                        else { expected.clear(column, column + 1); }
                    }
                }
                **columns == expected
            })
        })
    }

    fn accept_matching_tab_spelling(&mut self, continues: bool) {
        if !self.may_revise_submitted_text() { return; }
        let end = self.recording_end(continues);
        let comparison = self.compare_submission(end);
        if comparison.tab_shapes_changed && !comparison.revised && !comparison.pending
            && self.recorded_columns_match(end, true)
        {
            // The saved snapshot still describes the emitted bytes. Keep
            // that spelling and accept the current row's equivalent content.
            self.submitted.as_mut().unwrap().complete = true;
            self.shifted_submission = None;
            self.accept_submission();
        }
    }

    fn check_restoration_after_edit(&mut self) {
        if let Some(prior) = &mut self.submitted {
            prior.check_restoration = true;
        }
    }

    fn start_cluster_redraw(&self, column: usize, first: &[u16], retiring_prefix: Option<RedrawPrefix>) -> Option<ClusterRedraw> {
        let inherited = self.split_body().map_or(false, |body| body.contains(column));
        if !inherited && self.shifted_submission.is_none() && retiring_prefix.is_none() { return None; }
        let cell = *self.cells.get(column)?;
        let old = self.text(cell);
        if old.len() <= first.len() || !old.starts_with(first) {
            return None;
        }
        let recorded = self.shifted_submission.as_ref().map(|columns| columns.contains(column));
        Some(ClusterRedraw { text: old.into(), width: cell.width as usize, recorded, inherited, retiring_prefix,
            restored_before_redraw: false })
    }
    fn has_items_in(&self, columns: Range<usize>) -> bool {
        let first_mark = self.format_views().partition_point(|mark| (mark.column as usize) < columns.start);
        self.cells[columns.start.min(self.cells.len())..columns.end.min(self.cells.len())].iter().any(|cell| cell.width != 0)
            || self.tabs.first().map_or(false, |first| usize::from(first.start) < columns.end
                && (usize::from(first.end) > columns.start || self.tabs.get(self.tabs.partition_point(|tab| usize::from(tab.end) <= columns.start))
                    .map_or(false, |tab| usize::from(tab.start) < columns.end)))
            || self.format_views().get(first_mark).map_or(false, |mark| (mark.column as usize) < columns.end)
    }

    fn erase(&mut self, start: usize, end: usize, style: Style, revision: i64) {
        self.erase_glyphs(self.glyph_columns(start, end), style, revision, None);
    }

    fn erase_glyphs(&mut self, Range { start, end }: Range<usize>, style: Style, revision: i64, tab_glyph: Option<usize>) {
        if !self.split_edits().is_empty() && self.has_items_in(start..end) {
            self.remember_completed_edits(start..end);
        }
        let tab_extent = if self.tabs.is_empty() { None } else { Some(self.recording_end(true)) };
        let tab_revision = self.tab_revision;
        let margin_cache = self.unaffected_margin_cache(end);
        let text_changed = self.clear_glyph_cells(start..end, revision, tab_glyph);
        let formats = self.format_views();
        let first = formats.partition_point(|mark| (mark.column as usize) < start);
        let removes_format = formats.get(first).map_or(false, |mark| (mark.column as usize) < end);
        if removes_format {
            self.retain_formats(|mark| !(start..end).contains(&(mark.column as usize)));
        }
        let shortened_tab_tail = tab_extent.map_or(false, |end| end > self.recording_end(true));
        let content_changed = text_changed || removes_format || shortened_tab_tail;
        if content_changed {
            self.invalidate();
            self.wrap_padding_flags |= margin_cache;
        } else {
            self.revision += 1;
        }
        if content_changed || self.tab_revision != tab_revision {
            // An erase adjoining the projected gap can extend that gap.
            // Leave the submitted snapshot intact for the next comparison.
            if self.trimmed_wrap_padding() && !self.soft && (text_changed || self.tab_revision != tab_revision)
                && self.recorded_wrap_padding.is_empty() && end + 1 == self.recording_end(false)
            {
                self.recorded_wrap_padding = end as u16..end as u16 + 1;
            }
            let padding = usize::from(self.recorded_wrap_padding.start);
            if self.trimmed_wrap_padding() && !self.recorded_wrap_padding.is_empty() && start < padding && end >= padding {
                let first_blank = (0..padding).rev().find(|&column| {
                    self.cells.get(column).map_or(false, |cell| cell.width != 0)
                        || self.tabs.iter().any(|tab| usize::from(tab.start) <= column && column < usize::from(tab.end))
                }).map_or(0, |column| column + 1);
                self.recorded_wrap_padding.start = first_blank as u16;
                if first_blank == 0 && text_changed && !self.soft
                    && usize::from(self.recorded_wrap_padding.end) < self.recording_end(false)
                {
                    // The erased prefix and retained continuation share this
                    // physical row. Keep the shortening due after reflow.
                    self.mark_shortened_submission();
                }
            }
            // Keep projected display columns when a narrowed tab loses
            // cells. The unused part of that tab contributes no Text.
            let live = self.recording_end(false) as u16;
            if self.soft && self.trimmed_wrap_padding() && self.tab_revision != tab_revision
                && live < self.wrapped_columns && self.wrapped_columns < self.reflow_padding_width
                && self.submitted.as_ref().map_or(false, |prior| prior.complete)
            {
                self.recorded_wrap_padding = live..self.wrapped_columns;
                self.mark_shortened_submission();
            } else if self.soft && self.trimmed_wrap_padding() && text_changed && live < self.wrapped_columns
                && end >= usize::from(self.wrapped_columns) && self.wrapped_columns >= self.reflow_padding_width
            {
                self.recorded_wrap_padding = live..self.wrapped_columns;
                self.mark_shortened_submission();
            } else if !self.soft || !self.recorded_wrap_padding.is_empty() {
                self.trim_projected_wrap();
            }
            self.check_restoration_after_edit();
        }
        if style != Style::default() {
            if self.cells.len() < end {
                self.cells.resize(end, CellView::blank(Style::default()));
            }
            for cell in &mut self.cells[start..end] {
                *cell = CellView {
                    revision: cell.revision,
                    blank: cell.blank,
                    ..CellView::blank(style)
                };
            }
        }
    }
    fn shift_cells(
        &mut self,
        start: usize,
        count: usize,
        columns: usize,
        content_end: usize,
        insert: bool,
        style: Style,
        revision: i64,
        continues_previous: bool,
        unpositioned_tail: bool,
    ) -> bool {
        let moves_recording_extent = unpositioned_tail && self.soft && !self.trimmed_wrap_padding()
            && self.recorded_wrap_padding.is_empty() && usize::from(self.wrapped_columns) <= content_end;
        let shifts_text = self.shift_reaches_body(start, content_end);
        if !shifts_text && (start >= self.cells.len() && style == Style::default()
            || start + 1 == columns && self.cells.get(start).map_or(false, |cell| cell.width == 0 && cell.style() == style)
                && self.shifted_submission.as_ref().map_or(true, |saved| !saved.contains(start))) {
            return false;
        }
        let first = start - usize::from(self.cells.get(start).map_or(false, |cell| cell.width == -1));
        if shifts_text { self.remember_completed_edits(first..columns); }
        // Capture before editing, since clearing deleted cells may expand to
        // cover both halves of a wide glyph.
        let mut shifted = self.shifted_submission.take();
        if shifted.is_none() {
            if let Some(prior) = &self.submitted {
                let end = start + count;
                let format = self.format_views().last().map(|mark| mark.column as usize);
                // When the entire last independent record is clipped, the
                // saved baseline suffices if no surviving item moves.
                let clips_suffix = if insert {
                    end >= columns && self.format_views()
                        .binary_search_by_key(&(start as u32), |mark| mark.column).is_err()
                } else {
                    end >= content_end.max(prior.column_end()) && format.map_or(true, |column| column < end)
                };
                let no_survivors_move = clips_suffix && !self.recording_continues() && prior.has_detached_join
                    && prior.recording_joins_from(start + 1).next().is_none()
                    && !self.cells.get(start).map_or(false, |cell| cell.width == -1);
                if !no_survivors_move && (start < prior.column_end()
                    || format.map_or(false, |column| column >= start))
                {
                    shifted = Some(Box::new(prior.live_columns(self, content_end)));
                }
            }
        }
        if start < usize::from(self.recorded_wrap_padding.end) {
            self.recorded_wrap_padding.end = self.recorded_wrap_padding.end.min(start as u16);
        }
        let mut clipped_wide = false;
        if insert {
            if self.cells.get(start).map_or(false, |cell| cell.width == -1) {
                self.clear_cells(start, start + 1, revision);
                if let Some(columns) = &mut shifted {
                    columns.clear(start - 1, start + 1);
                }
            }
            self.cells.resize(
                self.cells.len().max(start) + count,
                CellView::blank(Style::default()),
            );
            self.positioned_wrap_anchors.move_suffix(start, 0, count);
            if start == 0 && count != 0 && self.cells.first().map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding) {
                self.positioned_wrap_anchors.add(count);
            }
            let old_end = self.cells.len() - count;
            self.cells.copy_within(start..old_end, start + count);
            self.cells[start..start + count].fill(CellView::blank(style));
            self.shift_graphic_extent(start..start, count);
            clipped_wide = self.clip_cells(columns);
        } else {
            if let Some(columns) = &mut shifted {
                if self.cells.get(start).map_or(false, |cell| cell.width == -1) {
                    columns.clear(start - 1, start);
                }
                if self.cells.get(start + count).map_or(false, |cell| cell.width == -1) {
                    columns.clear(start + count, start + count + 1);
                }
            }
            self.clear_cells(start, start + count, revision);
            if start < self.cells.len() {
                let end = (start + count).min(self.cells.len());
                if start == 0 && end != 0
                    && self.cells.get(end).map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding) {
                    self.positioned_wrap_anchors.remove(1);
                }
                self.positioned_wrap_anchors.move_suffix(start, end - start, 0);
                self.cells.drain(start..end);
                self.shift_graphic_extent(start..end, 0);
            }
            if style != Style::default() {
                self.cells.resize(
                    self.cells.len().max(columns - count),
                    CellView::blank(Style::default()),
                );
                self.cells.resize(columns, CellView::blank(style));
            }
        }
        for coverage in shifted.iter_mut().chain(self.split_recording.iter_mut().flat_map(|split| &mut split.body)) {
            coverage.shift(start, count, columns, insert);
            if clipped_wide {
                coverage.clear(columns - 1, columns);
            }
        }
        self.shifted_submission = shifted;
        if !shifts_text {
            self.revision += 1;
            return false;
        }
        self.check_restoration_after_edit();
        let mut shortened_previous = false;
        if let Some(prior) = self.submitted.as_mut().filter(|prior| prior.has_detached_join) {
            shortened_previous = prior.shift_recording_columns(start, count, columns, insert, continues_previous);
        }
        if !insert && self.submitted.as_ref().map_or(false, |prior| prior.is_collapsed_format(start)) {
            // A surviving end mark of a deleted record is new output on
            // its own. It must not mark the next record as displaced.
            if let Some(formats) = &mut self.formats {
                for (index, mark) in formats.views.iter().enumerate() {
                    if mark.column as usize == start + count {
                        if let Some(flags) = formats.flags.get_mut(index).filter(|flags| **flags & PRECEDING_FORMAT != 0) {
                            *flags |= COLLAPSED_FORMAT_ITEM;
                            if let Some(shifted) = &mut self.shifted_submission {
                                shifted.formats[index] = false;
                            }
                        }
                    }
                }
            }
        }
        self.shift_tabs(start as u16, count as u16, columns as u16, insert);
        if moves_recording_extent && (!insert || self.recording_end(false) > start && !clipped_wide) {
            // A reflowed extent is a column in the edited body, not a
            // permanent minimum width. Transport it with the surviving cells.
            let extent = usize::from(self.wrapped_columns);
            if start < extent {
                self.wrapped_columns = if insert { (extent + count).min(columns) }
                    else { extent.saturating_sub(count).max(start) } as u16;
            }
        }
        if !insert && self.soft && self.trimmed_wrap_padding()
            && columns < usize::from(self.reflow_padding_width) && start + count == columns
            && self.recording_end(false) < columns && self.wrapped_columns as usize == columns
        {
            self.recorded_wrap_padding = self.recording_end(false) as u16..self.wrapped_columns;
            self.mark_shortened_submission();
        } else {
            self.trim_projected_wrap();
        }
        for cell in self.cells.iter_mut().skip(start) {
            cell.revision = revision;
        }
        if let Some(formats) = &mut self.formats {
            let first = formats.views.partition_point(|mark| (mark.column as usize) < start);
            let delete_end = formats.views.partition_point(|mark| (mark.column as usize) < start + count);
            let retain_end = if insert {
                formats.views.partition_point(|mark| mark.column as usize <= columns - count)
            } else { formats.views.len() };
            let removed = if insert { retain_end..formats.views.len() } else { first..delete_end };
            for shifted in self.shifted_submission.iter_mut().chain(self.split_recording.iter_mut().flat_map(|split| &mut split.body)) {
                shifted.formats.resize(formats.views.len(), false);
                shifted.formats.drain(removed.clone());
            }
            formats.remove_columns_and_shift(removed, first, count, insert, revision);
        }
        self.change_tab_revision();
        self.invalidate();
        shortened_previous
    }
    fn shift_tabs(&mut self, start: u16, count: u16, columns: u16, insert: bool) {
        let first = self.tabs.partition_point(|tab| tab.start < start);
        let mut moving = first;
        if insert && first > 0 && self.tabs[first - 1].end > start {
            let tab = &mut self.tabs[first - 1];
            tab.discard_clipped_suffix();
            let right = TabSpan { start, offset: tab.offset + start - tab.start, ..*tab };
            tab.end = start;
            self.tabs.insert(first, right);
        } else if !insert {
            // clear_cells already removed the deleted interval, including its tab columns.
            moving = self.tabs.partition_point(|tab| tab.start < start + count);
        }
        for tab in &mut self.tabs[moving..] {
            tab.discard_clipped_suffix();
            if insert {
                tab.start += count;
                tab.end = (tab.end + count).min(columns);
            } else {
                tab.start -= count;
                tab.end -= count;
            }
        }
        self.tabs.retain(|tab| tab.start < tab.end);
        self.tabs.dedup_by(|next, prior| {
            if prior.joins(*next) {
                prior.end = next.end;
                true
            } else {
                false
            }
        });
    }
    fn add_tab(&mut self, start: usize, end: usize, terminal_recording: bool) -> bool {
        if end <= start {
            return false;
        }
        let index = self.tabs.partition_point(|tab| usize::from(tab.start) < start);
        if self.tabs.get(index).map_or(false, |tab| {
            tab.intact() && usize::from(tab.start) == start && usize::from(tab.end) == end
        }) {
            if terminal_recording { self.tabs[index].terminal_flags = CellView::UNWRITTEN; }
            return true;
        }
        let erased = self.erase_tab_columns(start as u16, end as u16);
        if erased {
            self.revision += 1;
        }
        let index = self.tabs.partition_point(|tab| usize::from(tab.start) < start);
        let span_count = self.tabs.len();
        let mut tab = TabSpan::new(start, end);
        if terminal_recording { tab.terminal_flags = CellView::UNWRITTEN; }
        let mut next_blank = start;
        let occupied = self.cells.iter().enumerate().take(end).skip(start)
            .filter(|(_, cell)| cell.width != 0).map(|(column, _)| column);
        self.tabs.splice(index..index, occupied.chain([end]).filter_map(|stop| {
            let from = std::mem::replace(&mut next_blank, stop + 1);
            (from < stop).then(|| TabSpan {
                start: from as u16, end: stop as u16, offset: (from - start) as u16, ..tab
            })
        }));
        if self.tabs.len() == span_count {
            if erased { self.check_restoration_after_edit(); }
            return erased;
        }
        let added = self.tabs.len() - span_count;
        self.keep_interior_wrap_padding(usize::from(self.tabs[index].start), 0, false);
        self.keep_interior_wrap_padding(usize::from(self.tabs[index + added - 1].end) - 1, 1, false);
        self.extend_flushed_submission(usize::from(self.tabs[index + added - 1].end) - 1);
        if let (Some(columns), Some(prior)) = (&mut self.shifted_submission, &self.submitted) {
            for span in self.tabs[index..].iter().take_while(|span| span.origin == tab.origin) {
                for column in usize::from(span.start)..usize::from(span.end) {
                    let recorded = match span.recorded_column(column) {
                        Some(item) => prior.tab_at(column).map_or(false, |saved| saved.same_span(item)),
                        // A nonstandard span can only serialize as spaces.
                        None => prior.matches_cell(column, &[32], 1),
                    };
                    if recorded {
                        columns.add(column, column + 1);
                    } else {
                        columns.clear(column, column + 1);
                    }
                }
            }
        }
        if self.tabs[index..].first().map_or(false, |span| span.origin == tab.origin && !span.intact()) {
            self.state |= ROW_DIRTY;
            self.revision += 1;
        }
        self.change_tab_revision();
        self.check_restoration_after_edit();
        true
    }

    fn append_tab_column(&mut self, source: TabSpan, column: usize, target: usize) {
        let offset = column as u16 - source.start + source.offset;
        let target = target as u16;
        let next = TabSpan { start: target, end: target + 1, offset, ..source };
        if let Some(previous) = self.tabs.last_mut().filter(|tab| tab.joins(next)) {
            previous.end += 1;
        } else {
            self.tabs.push(next);
        }
    }

    fn capture_submission(&self, end: usize, emitted: &[u16], preserve_spelling: bool) -> RecordedRow {
        let mut saved = RecordedRow { text: Vec::with_capacity(end + self.format_views().len()), complete: true, ..RecordedRow::default() };
        for item in self.items(end) {
            let mut record = item.recording_item();
            if let (Some(tab), Some(span)) = (&mut record.tab, item.tab) {
                tab.emitted = emitted.binary_search(&span.start).is_ok()
                    || preserve_spelling && self.submitted.as_ref().and_then(|prior| prior.tab_at(item.column))
                        .map_or(false, |prior| prior.emitted && prior.same_span(*tab));
            }
            saved.push(item.column, record);
        }
        saved
    }

    fn restore_submission(&mut self, end: usize, prefix: &mut RestoredPrefix, finalized: bool) {
        let mut snapshot = RecordedRow { finalized, ..RecordedRow::default() };
        let mut items = self.items(end);
        for item in items.by_ref().take(prefix.remaining) {
            let mut record = item.recording_item();
            record.tab = prefix.next_tab();
            snapshot.push(item.column, record);
        }
        snapshot.complete = items.next().is_none();
        self.submitted = (snapshot.complete || !snapshot.text.is_empty()).then_some(snapshot);
        self.shifted_submission = None;
        self.accept_submission();
    }

    fn prepare_recording_fragment(&mut self, line: &RecordingLine, index: usize, prefix: &mut Option<RestoredPrefix>) {
        let detached = self.has_detached_end();
        if let Some(prefix) = prefix {
            let end = self.recording_end(line.continues_at(index));
            self.restore_submission(end, prefix, line.finalized && index + 1 == line.rows);
        } else if line.revised {
            self.reset_submission();
        }
        if detached {
            self.submitted.get_or_insert_with(RecordedRow::default).detach_tail();
        }
    }

    fn cover_retired_tab(&mut self, remaining: &mut usize) {
        let columns = self.tabs.first().map_or(0, |tab| usize::from(tab.end - tab.start)).min(*remaining);
        let mut prefix = RecordedRow::default();
        for item in self.items(columns).take_while(|item| item.column < columns) {
            let mut record = item.recording_item();
            if let Some(tab) = &mut record.tab { tab.emitted = true; }
            prefix.push(item.column, record);
        }
        if let Some(prior) = self.submitted.as_mut() {
            prior.prepend_wrapped(prefix);
        } else {
            self.submitted = Some(prefix);
        }
        self.submitted_revision = -1;
        *remaining -= columns;
    }

    fn write_columns(
        &self,
        end: usize,
        pending_only: bool,
        tabs: &mut TextTabs,
        encoder: &mut TextEncoder<'_>,
    ) {
        self.write_recording_items(end, 0..usize::MAX, true, pending_only, tabs, encoder);
    }

    fn write_recording_columns(
        &self,
        end: usize,
        columns: Range<usize>,
        pending_only: bool,
        tabs: &mut TextTabs,
        encoder: &mut TextEncoder<'_>,
    ) -> bool {
        self.write_recording_items(end, columns, false, pending_only, tabs, encoder)
    }

    fn write_recording_items(
        &self,
        end: usize,
        columns: Range<usize>,
        include_leading_mark: bool,
        pending_only: bool,
        tabs: &mut TextTabs,
        encoder: &mut TextEncoder<'_>,
    ) -> bool {
        let mut changed = false;
        tabs.emitted.clear();
        if columns.is_empty() { return false; }
        let mut items = self.items_from(end.min(columns.end), columns.start);
        let mut recorded = self.submitted.iter().flat_map(|prior| prior.items_from(columns.start)).peekable();
        let skipped_columns = self.tabs.first().map_or(0, |tab| {
            let skip = tabs.remaining.min(usize::from(tab.end - tab.start));
            if skip != 0 {
                tabs.emitted.push(tab.start);
            }
            skip
        });
        tabs.remaining -= skipped_columns;
        items.column = items.column.max(skipped_columns);
        while let Some(item) = items.next() {
            if item.key() >= submission_join_key(columns.end) { break; }
            if !include_leading_mark && item.key() < submission_join_key(columns.start) { continue; }
            if !include_leading_mark && item.collapsed_format { continue; }
            let column = item.column;
            if pending_only && compare_recorded_item(&mut recorded, &item).1 {
                continue;
            }
            if let (Some(file_column), Some(tab)) = (encoder.position.column(), item.tab.filter(|tab| tab.start as usize == column)) {
                let to = usize::from(tab.end);
                let intact = !pending_only || recorded.peek().map_or(true, |prior| prior.column >= to);
                if to <= columns.end && intact
                    && (tab.intact() || tabs.joined == Some(tab.origin))
                    && usize::from(tab.width) == 8 - file_column
                    && items.formats.peek().map_or(true, |(_, mark)| mark.column as usize >= to)
                {
                    if !encoder.scalar(9) { break; }
                    changed = true;
                    tabs.emitted.push(tab.start);
                    tabs.remaining = usize::from(tab.width) - (to - column);
                    items.column = to;
                    continue;
                }
            }
            if !encoder.text(item.text) { break; }
            changed = true;
        }
        changed
    }

    fn preview_recording_items<'a>(&'a self, end: usize, columns: Range<usize>, following: impl Iterator<Item = &'a Row>,
        tabs: &mut TextTabs, encoder: &mut TextEncoder<'_>,
    ) -> RowItems<'a> {
        tabs.joined = self.split_tab_to_join(end, following, true);
        self.write_recording_columns(end, columns.clone(), false, tabs, encoder);
        let mut items = self.items_from(end, columns.start);
        items.emitted_tabs = std::mem::take(&mut tabs.emitted);
        items
    }

    fn submit_recording_columns(&mut self, end: usize, columns: Range<usize>, tabs: &mut TextTabs,
        encoder: &mut TextEncoder<'_>) -> bool
    {
        if self.excluded || !self.write_recording_columns(end, columns.clone(), true, tabs, encoder) {
            return false;
        }
        self.replace_recording_columns(end, columns, &tabs.emitted);
        self.set_tab_comparison_column(None);
        self.shifted_submission = None;
        true
    }

    fn can_replace_recording_columns(&self, end: usize, columns: Range<usize>) -> bool {
        let prior = match &self.submitted { Some(prior) => prior, None => return false };
        let past = prior.scope_end_key(columns.end);
        let saved = prior.items_from(columns.start).take_while(|item| item.key() < past)
            .last().map(|item| item.column + usize::from(item.width));
        let live = self.recording_items_in_columns(end, columns.clone())
            .last().map(|item| item.column + usize::from(item.width));
        saved.map_or(true, |end| end <= columns.end)
            && live.map_or(true, |end| end <= columns.end)
            && self.cells.get(columns.start).map_or(true, |cell| cell.width != -1)
    }

    fn recording_items_in_columns(&self, end: usize, columns: Range<usize>) -> impl Iterator<Item = RowItem<'_>> {
        let first = submission_join_key(columns.start);
        let past = submission_join_key(columns.end);
        self.items_from(end.min(columns.end), columns.start)
            .skip_while(move |item| item.key() < first).take_while(move |item| item.key() < past)
            .filter(|item| !item.collapsed_format)
    }

    fn restore_matching_recording_columns(&mut self, end: usize, columns: Range<usize>) -> bool {
        if self.shifted_submission.is_none() { return false; }
        let recorded = match &self.submitted { Some(prior) => prior, None => return false };
        let past = recorded.scope_end_key(columns.end);
        let mut saved = recorded.items_from(columns.start).take_while(|item| item.key() < past);
        let mut live = RecordedRow::default();
        for item in self.recording_items_in_columns(end, columns.clone()) {
            let prior = match saved.next() { Some(prior) => prior, None => return false };
            if prior.width != item.width || prior.text != item.text || item.tab_shape_changed(prior.tab) { return false; }
            live.push(item.column, RecordedItem { column: item.column, ..prior });
        }
        if saved.next().is_some() || live.text.is_empty() { return false; }
        drop(saved);
        self.submitted.as_mut().unwrap().replace_items_at(columns, &live);
        true
    }

    fn revise_recording_columns_in_place(&mut self, end: usize, columns: Range<usize>, tabs: &mut TextTabs,
        encoder: &mut TextEncoder<'_>,
    ) -> bool {
        if self.excluded { return false; }
        let changed = self.write_recording_columns(end, columns.clone(), false, tabs, encoder);
        let mut live = RecordedRow::default();
        for item in self.recording_items_in_columns(end, columns.clone()) {
            let mut saved = item.recording_item();
            if let (Some(tab), Some(span)) = (&mut saved.tab, item.tab) {
                tab.emitted = tabs.emitted.binary_search(&span.start).is_ok();
            }
            live.push(item.column, saved);
        }
        if !changed && !live.text.is_empty() { return false; }
        self.submitted.as_mut().unwrap().replace_items_at(columns, &live);
        self.shifted_submission = None;
        self.submitted_revision = -1;
        changed
    }

    fn replace_recording_columns(&mut self, end: usize, columns: Range<usize>, emitted: &[u16]) {
        let live = self.capture_submission(end, emitted, true);
        let mut submitted = RecordedRow::default();
        let first = submission_join_key(columns.start);
        let past = self.submitted.as_ref().map_or_else(|| submission_join_key(columns.end), |prior| prior.scope_end_key(columns.end));
        let old = self.submitted.iter().flat_map(RecordedRow::items);
        for item in old.take_while(|item| item.key() < first)
            .chain(live.items().skip_while(|item| item.key() < first).take_while(|item| item.key() < past))
            .chain(self.submitted.iter().flat_map(RecordedRow::items).skip_while(|item| item.key() < past))
        {
            submitted.push(item.column, item);
        }
        if let Some(previous) = &self.submitted {
            submitted.keep_joined_boundaries(previous);
            if previous.end_kind.detached() { submitted.detach_tail(); }
        }
        self.submitted = Some(submitted);
        self.submitted_revision = -1;
    }

    fn trailing_split_tab(&self, end: usize, replay: bool) -> Option<TabSpan> {
        let first = *self.tabs.last()?;
        if !self.recording_continues() || first.offset != 0 || first.intact() || first.width > 8
            || usize::from(first.end) != end || !self.can_emit_tab_fragment(first, false, replay)
        {
            return None;
        }
        Some(first)
    }

    fn split_tab_to_join<'a>(
        &self,
        end: usize,
        following: impl Iterator<Item = &'a Row>,
        replay: bool,
    ) -> Option<u64> {
        let first = self.trailing_split_tab(end, replay)?;
        let mut length = first.end - first.start;
        for row in following {
            let fragment = *row.tabs.first()?;
            if fragment.origin != first.origin || fragment.start != 0 || fragment.offset != length {
                return None;
            }
            length += fragment.end;
            let complete = length == first.width;
            if !row.can_emit_tab_fragment(fragment, complete, replay) {
                return None;
            }
            if complete {
                return Some(first.origin);
            }
            if !row.recording_continues() || usize::from(fragment.end) != row.recording_end(true) {
                return None;
            }
        }
        None
    }

    fn can_emit_tab_fragment(&self, tab: TabSpan, complete: bool, replay: bool) -> bool {
        let start = usize::from(tab.start);
        let end = usize::from(tab.end);
        let first_inside_mark = start + usize::from(tab.offset == 0);
        !self.excluded
            && !self.format_views().iter().any(|mark| {
                let column = mark.column as usize;
                column >= first_inside_mark && (column < end || !complete && column == end)
            })
            && (replay || !self.submitted.as_ref().map_or(false, |prior| {
                prior.items().any(|item| {
                    (start..end).contains(&item.column) && (item.width != 0 || item.column >= first_inside_mark)
                })
            }))
    }

    fn tab_extent(&self) -> usize {
        self.tabs.last().map_or(0, |tab| usize::from(tab.end))
    }

    fn display_blank_extent(&self) -> usize {
        self.tabs.iter().filter(|tab| !tab.intact())
            .map(|tab| usize::from(tab.end))
            .max().unwrap_or(0)
            .max(usize::from(self.wrapped_columns))
    }

    fn recording_end(&self, continues: bool) -> usize {
        let end = self.text_end().max(self.tab_extent());
        if continues { end.max(usize::from(self.wrapped_columns)) } else { end }
    }

    fn shift_reaches_body(&self, column: usize, content_end: usize) -> bool {
        column < content_end
            || self.format_views().last().map_or(false, |mark| mark.column as usize == column)
    }

    fn has_retirement_text(&self, continues: bool) -> bool {
        self.recording_end(continues) != 0 || !self.format_views().is_empty()
    }

    fn text_items_in_recording_columns(&self, columns: Range<usize>) -> impl Iterator<Item = RowItem<'_>> {
        self.recording_items_in_columns(self.recording_end(false), columns)
            .filter(|item| !item.blank || item.tab.is_some())
    }

    fn has_text_in_recording_columns(&self, columns: Range<usize>) -> bool {
        self.text_items_in_recording_columns(columns).next().is_some()
    }

    fn has_retiring_text_in_scope(&self, columns: Range<usize>, continues: bool) -> bool {
        self.recording_items_in_columns(self.recording_end(continues), columns).next().is_some()
    }

    fn compare_submission(&self, end: usize) -> RecordingComparison {
        if self.excluded || self.fully_submitted() && end >= usize::from(self.wrapped_columns) {
            return RecordingComparison::default();
        }
        match &self.submitted {
            Some(prior) => prior.compare(self.items(end)),
            None => RecordingComparison {
                pending: end != 0 || !self.format_views().is_empty(),
                displaced_pending: self.shifted_submission.is_some() && self.items(end).any(|item| item.recorded),
                ..RecordingComparison::default()
            },
        }
    }

    fn has_submission(&self) -> bool {
        !self.excluded && self.submitted.is_some()
    }

    fn has_recorded_content(&self) -> bool {
        self.submitted.as_ref().map_or(false, |prior| !prior.text.is_empty())
    }

    fn has_recording_content(&self) -> bool {
        self.has_text_content() || self.has_recorded_content()
    }

    fn finalized_recording(&self) -> bool {
        self.submitted.as_ref().map_or(false, |prior| prior.finalized)
    }

    fn finalize_fragment(&mut self, independent: bool) {
        let prior = self.submitted.get_or_insert_with(RecordedRow::default);
        prior.finalize_tail();
        if independent {
            prior.fragment_end = FragmentEnd::Independent;
            self.accept_submission();
        }
    }

    fn has_current_independent_end(&self) -> bool {
        self.submission_is_current() && self.submitted.as_ref().map_or(false, |s| s.fragment_end == FragmentEnd::Independent && s.finalized)
    }

    fn has_transferable_text_boundary(&self, paused: bool) -> bool {
        self.submitted.as_ref().map_or(false, |prior| {
            // During a pause an explicit boundary belongs to its original
            // row, even if the row is now empty. A display-only reflow
            // fragment can still carry the preceding line's boundary.
            prior.finalized && !(prior.end_kind.finalized() && (paused || prior.text.is_empty()))
        })
    }

    fn extend_flushed_submission(&mut self, column: usize) {
        if self.submitted.as_ref().map_or(false, |prior| column >= prior.column_end()) {
            self.continue_flushed_submission();
        }
    }

    fn continue_flushed_submission(&mut self) {
        if let Some(prior) = self.submitted.as_mut().filter(|prior| prior.end_kind == SubmissionEnd::Flushed) {
            // An append removes this edit boundary, while reflow still needs
            // to know that the owner's line has not received a newline.
            prior.end_kind = SubmissionEnd::ContinuedFlush;
        }
    }

    fn ends_text_submission(&self) -> bool {
        self.submitted.as_ref().map_or(false, |prior| prior.end_kind.ends_submission())
    }

    fn recording_continues(&self) -> bool {
        (self.soft || self.state & ROW_RECORDING_CONTINUATION != 0)
            && !self.submitted.as_ref().map_or(false, |prior| prior.end_kind.detached())
    }

    fn may_revise_submitted_text(&self) -> bool {
        !self.excluded && (self.shortened_submission() || self.has_cell_revision())
    }

    fn has_cell_revision(&self) -> bool {
        !self.excluded && (self.shifted_submission.is_some()
            || self.has_submission() && !self.fully_submitted() && !self.has_current_pending_suffix())
    }

    fn has_current_pending_suffix(&self) -> bool {
        !self.soft && self.submission_is_current()
            && self.submitted.as_ref().map_or(false, |prior| !prior.complete && !prior.finalized)
    }

    fn keep_pending_suffix(&mut self) {
        if self.soft || self.shifted_submission.is_some() || self.submitted.is_none() { return; }
        let comparison = self.compare_submission(self.recording_end(false));
        if comparison.pending && !comparison.revised && !comparison.displaced_pending && !comparison.tab_shapes_changed {
            self.submitted.as_mut().unwrap().complete = false;
            self.accept_submission();
        }
    }

    fn has_no_recorded_text(&self) -> bool {
        !self.has_submission() && !self.may_revise_submitted_text()
    }

    fn reset_submission(&mut self) {
        self.reopen_split_body();
        self.split_recording = None;
    }

    fn reopen_split_body(&mut self) {
        self.submitted = None;
        self.shifted_submission = None;
        self.state &= !ROW_SHORTENED_SUBMISSION;
    }

    fn reopen_recording_columns(&mut self, columns: &[Range<usize>]) {
        if let Some(prior) = &self.submitted {
            self.submitted = Some(prior.without_scopes(columns, false));
            self.submitted_revision = -1;
            self.shifted_submission = None;
        }
        self.state &= !ROW_SHORTENED_SUBMISSION;
    }

    fn track_shifted_submission(&mut self) -> &mut RecordedColumns {
        if self.shifted_submission.is_none() {
            let coverage = self.submitted.as_ref().map_or_else(RecordedColumns::default, |prior| {
                prior.live_columns(self, self.recording_end(true))
            });
            self.shifted_submission = Some(Box::new(coverage));
        }
        self.shifted_submission.as_deref_mut().unwrap()
    }

    fn wide_tail_covers_input_space(&self, column: usize) -> bool {
        self.cells.get(column + 1).map_or(false, |cell| cell.width == -1 && cell.covered_input_space)
    }

    fn reflow_columns(&self) -> usize {
        self.cells.len().max(self.tab_extent())
            .max(self.format_views().last().map_or(0, |mark| mark.column as usize))
            .max(usize::from(self.wrapped_columns))
    }

    // Returns whether the interior gap continues onto an earlier row.
    fn promote_wrap_padding(&mut self, columns: usize, skipped_margin: bool) -> bool {
        if !self.soft || !self.trimmed_wrap_padding() || columns >= usize::from(self.reflow_padding_width)
            && (self.recorded_wrap_padding.is_empty() || usize::from(self.recorded_wrap_padding.end) != columns) {
            return false;
        }
        let end = (columns - usize::from(skipped_margin)) as u16;
        let reflowed_gap = skipped_margin && self.recorded_wrap_padding.is_empty();
        if reflowed_gap {
            self.recorded_wrap_padding.start = end;
            // A mark at the reflowed edge precedes the relocated grapheme.
            if let Some(formats) = &mut self.formats {
                for mark in formats.views.iter_mut().rev().take_while(|mark| mark.column == columns as u32) {
                    mark.column = u32::from(end);
                }
            }
        } else if usize::from(self.recorded_wrap_padding.end) != columns {
            if self.recorded_wrap_padding.start > 0 && !self.recorded_wrap_padding.is_empty()
                && self.has_positioned_graphic(0..usize::from(self.recorded_wrap_padding.start)) {
                self.invalidate();
                self.set_promoted_wrap_padding(true);
                self.wrapped_columns = end;
                return false;
            }
            if self.cells.get(columns - 1).map_or(false, |cell| cell.trimmed_wide_wrap()) && self.wrapped_columns == 0 {
                // An edit on the continuation makes the intervening wide cell's
                // display columns significant even if the glyph is erased later.
                self.wrapped_columns = columns as u16;
                self.recorded_wrap_padding = columns as u16..columns as u16;
                self.set_promoted_wrap_padding(true);
            }
            return false;
        }
        self.recorded_wrap_padding.end = end;
        self.wrapped_columns = end;
        self.set_promoted_wrap_padding(true);
        !reflowed_gap && !self.has_text_content()
    }

    fn unaffected_margin_cache(&self, edit_end: usize) -> u8 {
        if edit_end < usize::from(self.margin_prefix_end) {
            self.wrap_padding_flags & KNOWN_MARGIN_PREFIX
        } else { 0 }
    }

    fn shift_graphic_extent(&mut self, removed: Range<usize>, inserted: usize) {
        self.positioned_graphic_query.set(0);
        if let Some(column) = self.graphics.witness() {
            self.graphics.set_witness(if removed.contains(&column) { None }
                else if column >= removed.end { Some(column - removed.len() + inserted) }
                else { Some(column) });
        }
        let extent = self.graphics.extent();
        if extent > removed.start {
            self.graphics.set_extent(extent.saturating_sub(removed.len()).max(removed.start) + inserted);
        }
    }

    fn set_wrap_anchor(&mut self, column: usize, anchored: bool) {
        if self.cells[column].anchors_wrap_padding != anchored { self.invalidate_positioned_graphics(column..column + 1); }
        let cell = &mut self.cells[column];
        if cell.width > 0 && column != 0 && cell.anchors_wrap_padding != anchored {
            if anchored { self.positioned_wrap_anchors.add(column); }
            else { self.positioned_wrap_anchors.remove(1); }
        }
        cell.anchors_wrap_padding = anchored;
    }

    fn clip_cells(&mut self, columns: usize) -> bool {
        if self.cells.len() <= columns { return false; }
        let clips_wide = self.cells[columns].width == -1;
        if self.graphics.witness().map_or(false, |column| column >= columns - usize::from(clips_wide)) {
            self.graphics.set_witness(None);
        }
        if clips_wide {
            self.set_wrap_anchor(columns - 1, false);
            self.cells[columns - 1] = CellView::blank(Style::default());
            self.graphics.set_count(self.graphics.count() - 1);
        }
        let graphic_end = self.graphics.extent().min(self.cells.len());
        if graphic_end > columns {
            let clipped = self.cells[columns..graphic_end].iter();
            #[cfg(test)]
            let clipped = clipped.inspect(|_| TEXT_CONTENT_COLUMN_VISITS.with(|n| n.set(n.get() + 1)));
            self.graphics.set_count(self.graphics.count() - clipped.filter(|cell| cell.width > 0).count() as u16);
            let retained_end = if self.graphics.count() == 0 { 0 }
            else if let Some(column) = self.graphics.witness().filter(|_| self.graphics.count() == 1) {
                column + self.cells[column].width as usize
            } else {
                let retained = self.cells[..columns].iter();
                #[cfg(test)]
                let retained = retained.inspect(|_| TEXT_CONTENT_COLUMN_VISITS.with(|n| n.set(n.get() + 1)));
                let mut retained = retained;
                // With one survivor the first and last glyph coincide. Search
                // from both edges so either long blank prefix or tail is cheap.
                let last = if self.graphics.count() == 1 {
                    let mut edges = retained.enumerate();
                    loop {
                        let (column, cell) = match edges.next() { Some(item) => item, None => break None };
                        if cell.width > 0 { break Some(column); }
                        if let Some((column, cell)) = edges.next_back() {
                            if cell.width > 0 { break Some(column); }
                        }
                    }
                } else { retained.rposition(|cell| cell.width > 0) };
                last.map_or(0, |column| {
                    self.graphics.set_witness(Some(column));
                    column + self.cells[column].width as usize
                })
            };
            self.graphics.set_extent(retained_end);
        }
        if self.positioned_wrap_anchors.may_be_clipped(columns) {
            let clipped = self.cells[columns..].iter()
                .filter(|cell| cell.width > 0 && cell.anchors_wrap_padding).count() as u16;
            self.positioned_wrap_anchors.remove(clipped);
        }
        self.cells.truncate(columns);
        clips_wide
    }

    fn has_live_graphic(&self) -> bool { self.graphics.count() != 0 }

    // One unchanged witness and one checked empty interval suffice for the
    // complementary prefix/suffix queries. Pack the 1,024-column bounds into
    // the row's inline cache without a separate allocation.
    fn invalidate_positioned_graphics(&self, columns: Range<usize>) {
        let mut query = self.positioned_graphic_query.get();
        let start = (query & 1023) as usize;
        let end = ((query >> 10) & 2047) as usize;
        let witness = (query >> 21) as usize;
        if witness != 0 && columns.contains(&(witness - 1)) { query &= (1 << 21) - 1; }
        if columns.start < end && start < columns.end { query &= !((1 << 21) - 1); }
        self.positioned_graphic_query.set(query);
    }

    fn has_positioned_graphic(&self, columns: Range<usize>) -> bool {
        if columns.is_empty() { return false; }
        let owns_position = |cell: &CellView| cell.width > 0 && cell.anchors_wrap_padding && !cell.blank.replaced_tab_slot();
        if columns.start == 0 && self.cells.first().map_or(false, owns_position) { return true; }
        if self.positioned_wrap_anchors.is_empty() { return false; }
        if let Some(column) = self.positioned_wrap_anchors.single_column() {
            return columns.contains(&column) && self.cells.get(column).map_or(false, owns_position);
        }
        let old = self.positioned_graphic_query.get();
        let witness = (old >> 21) as usize;
        if witness != 0 && columns.contains(&(witness - 1))
            && self.cells.get(witness - 1).map_or(false, owns_position) { return true; }
        let start = (old & 1023) as usize;
        let end = ((old >> 10) & 2047) as usize;
        if start < end && start <= columns.start && columns.end <= end { return false; }
        let end = columns.end.min(self.cells.len());
        if columns.start >= end { return false; }
        let witness = self.cells[columns.start..end].iter().position(owns_position).map(|offset| columns.start + offset);
        let next = if let Some(column) = witness { (old & ((1 << 21) - 1)) | ((column as u32 + 1) << 21) }
            else { (old & !((1 << 21) - 1)) | columns.start as u32 | ((end as u32) << 10) };
        self.positioned_graphic_query.set(next);
        witness.is_some()
    }

    fn replaced_tab_cell_retains_projection(&self, column: usize) -> bool {
        self.cells.get(column).map_or(false, |cell| cell.width > 0 && cell.blank.replaced_tab_slot() && !cell.inherited_tab_slot()
            && (cell.width == 2 || self.format_views().first().map_or(true, |mark| mark.column as usize > column)))
            // A surviving replacement after the remaining tab already defines
            // the suffix. Removing a later endpoint cannot restore its old gap.
            && !(self.format_views().is_empty() && self.tabs.last().map_or(false, |tab| usize::from(tab.end) < column
                && self.cells[usize::from(tab.end)..column].iter()
                    .any(|cell| cell.width > 0 && cell.blank.replaced_tab_slot())))
    }

    fn tab_endpoint_retains_projection(&self, tab: &TabSpan) -> bool {
        let edge = tab.original_columns().end.saturating_sub(1);
        self.cells.get(edge).map_or(false, |cell| cell.width == 2
            || cell.width == 0 && cell.blank.wide_tab_tail())
    }


    fn preserves_preceding_columns(&self) -> bool {
        !self.positioned_wrap_anchors.is_empty() || self.cells.first()
            .map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding)
    }

    fn has_positioned_space_before(&self, end: usize, cache: &mut Option<(i64, i64, usize, usize)>) -> bool {
        let is_space = |cell: &CellView| {
            #[cfg(test)]
            TEXT_CONTENT_COLUMN_VISITS.with(|n| n.set(n.get() + 1));
            cell.width > 0 && cell.anchors_wrap_padding && self.text(*cell) == [32]
        };
        if self.positioned_wrap_anchors.is_empty() { return false; }
        let end = end.min(self.cells.len());
        let (mut witness, checked) = cache.filter(|&(id, _, _, _)| id == self.id)
            .map_or((usize::MAX, 0), |(_, revision, witness, checked)| {
                if revision == self.content_revision { (witness, checked) }
                else { (self.cells.get(witness).filter(|cell| is_space(cell)).map_or(usize::MAX, |_| witness), 0) }
            });
        if witness < end {
            *cache = Some((self.id, self.content_revision, witness, checked));
            return true;
        }
        if let Some(column) = self.positioned_wrap_anchors.single_column() {
            witness = self.cells.get(column).filter(|cell| is_space(cell)).map_or(usize::MAX, |_| column);
        } else if checked < end {
            if let Some(offset) = self.cells[checked..end].iter().position(is_space) { witness = checked + offset; }
        }
        *cache = Some((self.id, self.content_revision, witness, checked.max(end)));
        witness < end
    }

    fn margin_graphic_end(&mut self, margin: usize) -> usize {
        // The caller uses the last possible wide-glyph column. Reflow
        // rebuilds the row and alternate-screen resize invalidates it.
        if self.wrap_padding_flags & KNOWN_MARGIN_PREFIX == 0 {
            let end = self.cells[..margin].iter().rposition(|cell| cell.width > 0).map_or(0, |i| i + 1);
            self.margin_prefix_end = end as u16;
            self.wrap_padding_flags |= KNOWN_MARGIN_PREFIX;
        }
        usize::from(self.margin_prefix_end)
    }

    fn trimmed_wrap_padding(&self) -> bool { self.wrap_padding_flags & TRIMMED_PADDING != 0 }

    fn promoted_wrap_padding(&self) -> bool { self.wrap_padding_flags & PROMOTED_PADDING != 0 }

    fn set_promoted_wrap_padding(&mut self, promoted: bool) {
        if promoted { self.wrap_padding_flags |= PROMOTED_PADDING; }
        else { self.wrap_padding_flags &= !PROMOTED_PADDING; }
    }

    fn omitted_wrap_padding(&self) -> Range<u16> {
        if self.promoted_wrap_padding() { 0..0 } else { self.recorded_wrap_padding.clone() }
    }

    fn items(&self, end: usize) -> RowItems<'_> {
        self.items_from(end, 0)
    }

    fn items_from(&self, end: usize, first: usize) -> RowItems<'_> {
        let mut items = self.row_items(end, self.detached_padding(first..end));
        items.recorded_wrap_padding = self.omitted_wrap_padding();
        items.column = first;
        let marks = self.format_views().partition_point(|mark| (mark.column as usize) < first);
        if marks != 0 { items.formats.nth(marks - 1); }
        let tabs = self.tabs.partition_point(|tab| usize::from(tab.end) <= first);
        if tabs != 0 { items.tabs.nth(tabs - 1); }
        items
    }

    fn detached_padding(&self, columns: Range<usize>) -> Vec<Range<usize>> {
        let mut padding = Vec::new();
        let prior = match self.submitted.as_ref().filter(|prior| prior.has_detached_join) {
            Some(prior) => prior,
            None => return padding,
        };
        let mut first = columns.start;
        for (join, _) in prior.recording_joins_from(first)
            .take_while(|&(column, _)| column <= columns.end).filter(|&(_, detached)| detached)
        {
            let start = first.min(self.cells.len());
            let limit = join.min(self.cells.len());
            let text_end = self.cells[start..limit].iter().rposition(|cell| cell.width != 0)
                .map_or(first, |last| start + last + 1);
            let tab_end = self.tabs[..self.tabs.partition_point(|tab| (tab.start as usize) < join)]
                .last().map_or(first, |tab| usize::from(tab.end).min(join));
            let formats = self.format_views();
            let count = formats.partition_point(|mark| mark.column as usize <= join);
            let format_end = formats[..count].iter().enumerate().rev().find(|&(index, mark)| {
                recording_item_key(mark.column as usize, false, self.format_on_preceding_fragment(index), false)
                    < submission_join_key(join)
            }).map_or(first, |(_, mark)| mark.column as usize);
            let live_end = text_end.max(tab_end).max(format_end);
            if live_end < join { padding.push(live_end..join); }
            first = join;
        }
        padding
    }

    fn row_items(&self, end: usize, padding: Vec<Range<usize>>) -> RowItems<'_> {
        RowItems {
            row: self,
            column: 0,
            end,
            formats: self.format_views().iter().enumerate().peekable(),
            tabs: self.tabs.iter().peekable(),
            emitted_tabs: Vec::new(),
            detached_padding: padding.into_iter(),
            recorded_wrap_padding: 0..0,
        }
    }

    fn display_items(&self) -> RowItems<'_> {
        self.row_items(self.cells.len().max(self.display_blank_extent())
            .max(self.format_views().last().map_or(0, |mark| mark.column as usize)), Vec::new())
    }

    fn spans(&self, mut visit: impl FnMut(usize, usize) -> bool) {
        if self.positions.is_empty() {
            for offset in 0..self.plain.len() {
                if !visit(offset, offset + 1) { break; }
            }
        } else {
            for position in &self.positions {
                if !visit(position.start as usize, position.end as usize) { break; }
            }
        }
    }

    fn continuation(&self) -> RowContinuation {
        let stored = if self.positions.is_empty() { self.plain.len() } else { self.positions.len() };
        self.continuation_after(self.plain.len(), stored)
    }

    fn continuation_after(&self, utf16: usize, stored: usize) -> RowContinuation {
        RowContinuation(self.soft.then(|| LogicalPosition {
            id: self.logical.id,
            utf16: self.logical.utf16 + utf16 as i64,
            stored: self.logical.stored + stored as i64,
        }))
    }

    fn retiring_continuation(&self) -> RowContinuation {
        if !self.soft || !self.dirty() { return self.continuation(); }
        // The display expands uncovered columns to individual spaces.
        // Replace their contributions with those of each actual glyph
        // and count the one-unit format marks without walking them.
        let blanks = self.text_end().max(self.display_blank_extent());
        let formats = self.format_views().len();
        let (mut utf16, mut stored) = (blanks + formats, blanks + formats);
        for cell in self.cells.iter().filter(|cell| cell.width > 0) {
            let width = cell.width as usize;
            utf16 = utf16 - width + self.text(*cell).len();
            stored = stored - width + 1;
        }
        self.continuation_after(utf16, stored)
    }

    fn start_after(&mut self, prior: RowContinuation) {
        self.logical = prior.0.unwrap_or_else(|| LogicalPosition::start(self.id));
    }

    fn advance(&mut self, soft: bool, column: usize) -> RowAdvance {
        self.advance_recording(soft, column, false)
    }

    fn advance_recording(&mut self, soft: bool, column: usize, keep_continuation: bool) -> RowAdvance {
        self.state &= !(ROW_RECORDING_CONTINUATION | ROW_PENDING_RECORDING_SPLIT | ROW_RECORDING_BREAK | ROW_INSERTED_RECORDING_ROW);
        if keep_continuation { self.state |= ROW_RECORDING_CONTINUATION; }
        if !soft { self.state &= !ROW_JOINS_SUBMISSION; }
        if self.soft != soft {
            self.soft = soft;
            self.revision += 1;
            if !soft && !keep_continuation { self.trim_recording_wrap(); }
        }
        self.display_wrap_columns = if soft { column.max(self.recording_end(false)) as u16 } else { 0 };
        let mut recorded_tail = None;
        if soft {
            if let Some(prior) = &mut self.submitted {
                if prior.fragment_end == FragmentEnd::Independent {
                    prior.fragment_end = FragmentEnd::Extended;
                }
                prior.end_kind = prior.end_kind.attach();
            }
            let columns = self.recording_end(false).max(column) as u16;
            if self.wrapped_columns != columns {
                self.wrapped_columns = columns;
                self.submitted_revision = -1;
                self.state |= ROW_DIRTY;
            }
            let column = usize::from(columns);
            let keep_formats = self.format_views().last().map_or(false, |mark| mark.column as usize == column);
            if keep_formats {
                self.formats.as_mut().unwrap().attach_wrap_boundary(column);
                if let Some(prior) = &mut self.submitted { prior.attach_wrap_boundary(column); }
            }
            recorded_tail = self.submitted.as_mut().and_then(|prior| prior.split_at_boundary(column));
            if recorded_tail.is_some() {
                self.submitted_revision = -1;
            }
        }
        RowAdvance {
            row_id: self.id,
            continuation: self.retiring_continuation(),
            excluded: soft && self.excluded,
            tracks_shifts: self.shifted_submission.is_some(),
            recorded_tail,
        }
    }

    fn trim_projected_wrap(&mut self) {
        if self.trimmed_wrap_padding() {
            self.wrapped_columns = self.wrapped_columns.min(self.recording_end(false) as u16);
        }
    }

    fn trim_recording_wrap(&mut self) {
        if self.wrapped_columns == 0 { return; }
        let wrapped = std::mem::take(&mut self.wrapped_columns);
        self.state |= ROW_DIRTY;
        let end = self.recording_end(false);
        if end < usize::from(wrapped) && self.fully_submitted() {
            self.trim_submitted_wrap_padding(end);
        }
    }

    fn trim_submitted_wrap_padding(&mut self, end: usize) {
        let mut prior = self.capture_submission(end, &[], true);
        let submitted = self.submitted.as_ref().unwrap();
        prior.finalized = submitted.finalized;
        for (column, kind) in submitted.submission_ends() {
            prior.remember_submission_end(column.min(prior.column_end()), kind);
        }
        for (column, detached) in submitted.recording_joins() {
            prior.remember_submission_join(column, detached);
        }
        self.submitted = Some(prior);
    }

    fn refresh_plain(&mut self) {
        if !self.dirty() { return; }
        let mut plain = std::mem::take(&mut self.plain);
        plain.clear();
        if self.cells.last().map_or(false, |cell| cell.width != 0) {
            plain.reserve(self.cells.len());
        }
        let mut positions = Vec::new();
        self.visit_display(|text, column, width| append_display(&mut plain, &mut positions, text, column, width));
        self.plain = plain;
        self.positions = positions;
        self.state &= !ROW_DIRTY;
    }

    fn visit_display(&self, mut visit: impl FnMut(&[u16], usize, u16)) {
        let mut column = 0;
        for item in self.display_items().filter(|item| !item.blank) {
            for blank_column in column..item.column {
                visit(&[32], blank_column, 1);
            }
            visit(item.text, item.column, item.width);
            column = column.max(item.column + item.width as usize);
        }
        for blank_column in column..self.display_blank_extent() {
            visit(&[32], blank_column, 1);
        }
    }
    fn text_end(&self) -> usize {
        self.cells
            .iter()
            .rposition(|cell| cell.width != 0)
            .map_or(0, |last| last + 1)
            .max(self.format_views().last().map_or(0, |mark| mark.column as usize))
    }
}
fn append_display(
    plain: &mut Vec<u16>,
    positions: &mut Vec<TextPosition>,
    text: &[u16],
    column: usize,
    width: u16,
) {
    let start = plain.len() as u32;
    let needs_position = start as usize != column || width != 1 || text.len() != 1;
    if positions.is_empty() && needs_position {
        positions.extend((0..start).map(|start| TextPosition {
            start,
            end: start + 1,
            column: start as u16,
            width: 1,
        }));
    }
    let end = start + text.len() as u32;
    if !positions.is_empty() || needs_position {
        positions.push(TextPosition { start, end, column: column as u16, width });
    }
    plain.extend_from_slice(text);
}

#[derive(Default)]
struct Source {
    #[cfg(windows)]
    legacy: Option<Receiver>,
    pending: [u8; 4],
    pending_count: usize,
    text_accounted_bytes: usize,
    started: bool,
    previous_cr: bool,
    escape: u8,
    osc: bool,
    string_bytes: usize,
    parameters: Vec<u8>,
    last_graphic: Vec<u32>,
    graphic_breaks: GraphemeState,
    last_was_graphic: bool,
    charset: Charset,
    pending_interval: u32,
    escape_interval: u32,
    text_sequence: Vec<u8>,
    decoded_sequence: Vec<u8>,
    text_sequence_split: bool,
    previous_interval: u32,
}

#[derive(Clone, Copy, Default)]
struct Charset(u8);

impl Charset {
    fn designate(&mut self, slot: u8, graphics: bool) {
        self.0 = (self.0 & !(1 << slot)) | ((graphics as u8) << slot);
    }

    fn invoke(&mut self, second: bool) {
        self.0 = (self.0 & 3) | ((second as u8) << 2);
    }

    fn graphics(self) -> bool {
        self.0 & (1 << (self.0 >> 2)) != 0
    }

    fn graphic(self, scalar: u32) -> u32 {
        const GRAPHICS: [char; 32] = [
            ' ', '◆', '▒', '␉', '␌', '␍', '␊', '°', '±', '␤', '␋', '┘', '┐', '┌', '└', '┼', '⎺',
            '⎻', '─', '⎼', '⎽', '├', '┤', '┴', '┬', '│', '≤', '≥', 'π', '≠', '£', '·',
        ];
        if self.graphics() && (0x5f..=0x7e).contains(&scalar) {
            GRAPHICS[(scalar - 0x5f) as usize] as u32
        } else {
            scalar
        }
    }
}

#[derive(Clone, Copy)]
struct CursorAnchor {
    row: usize,
    column: usize,
    wrap_pending: bool,
}

impl CursorAnchor {
    fn with_auto_wrap(mut self, auto_wrap: bool) -> Self {
        if self.wrap_pending && !auto_wrap {
            self.column += 1;
            self.wrap_pending = false;
        }
        self
    }

    fn visible_column(self, columns: usize) -> (usize, bool) {
        let column = self.column.min(columns - 1);
        (column, self.wrap_pending && column + 1 == columns)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CellAnchor {
    row: usize,
    column: usize,
}

#[derive(Clone, Copy)]
struct RetainedCursor {
    anchor: CursorAnchor,
    row_id: i64,
}

#[derive(Clone, Copy, Default)]
struct SavedPosition {
    row: usize,
    column: usize,
    wrap_pending: bool,
    archived: Option<RetainedCursor>,
    archive_lost: bool,
    normal_screen: bool,
}

impl SavedPosition {
    fn screen_anchor(self, archived: usize) -> CursorAnchor {
        CursorAnchor {
            row: archived + self.row,
            column: self.column,
            wrap_pending: self.wrap_pending,
        }
    }

    fn discard_archive(&mut self) {
        self.archive_lost |= self.archived.take().is_some();
    }

    fn retire_front(&mut self) {
        if let Some(saved) = &mut self.archived {
            if saved.anchor.row == 0 { self.discard_archive(); }
            else { saved.anchor.row -= 1; }
        }
    }
}

struct Page {
    screen: VecDeque<Row>,
    row: usize,
    column: usize,
    wrap: bool,
    columns: usize,
    rows: usize,
    offscreen_cursor: Option<CursorAnchor>,
}

const DEFAULT_TABS: [u64; 16] = [
    0x0101010101010100,
    0x0101010101010101,
    0x0101010101010101,
    0x0101010101010101,
    0x0101010101010101,
    0x0101010101010101,
    0x0101010101010101,
    0x0101010101010101,
    0x0101010101010101,
    0x0101010101010101,
    0x0101010101010101,
    0x0101010101010101,
    0x0101010101010101,
    0x0101010101010101,
    0x0101010101010101,
    0x0101010101010101,
];

#[derive(Clone, Copy)]
struct SavedCursor {
    position: Option<SavedPosition>,
    style: Style,
    origin: bool,
    auto_wrap: bool,
    charset: Charset,
}

impl Default for SavedCursor {
    fn default() -> Self {
        Self {
            position: None,
            style: Style::default(),
            origin: false,
            auto_wrap: true,
            charset: Charset::default(),
        }
    }
}
#[derive(Clone, Default)]
struct RecordedPosition {
    column: usize,
    cluster: Vec<u32>,
    cluster_breaks: GraphemeState,
    known: bool,
    initialized: bool,
}
struct PreparedOperation {
    valid: bool,
    generation: u64,
    operation: u32,
    source: usize,
    flags: u32,
    length: usize,
    required: u64,
    payload: [u8; 1024],
}

pub struct PreparedResize {
    owner: i64,
    generation: u64,
    columns: usize,
    rows: usize,
    page: ResizePage,
}

enum ResizePage {
    Unchanged,
    Alternate,
    HeightOnly,
    Normal(reflow::Reflow),
}
impl Default for PreparedOperation {
    fn default() -> Self {
        Self {
            valid: false,
            generation: 0,
            operation: 0,
            source: 0,
            flags: 0,
            length: 0,
            required: 0,
            payload: [0; 1024],
        }
    }
}
impl RecordedPosition {
    fn try_advance_ascii(&mut self, text: &[u16], u: &Unicode, ambiguous: usize) -> bool {
        if !text.iter().all(|unit| (0x20..=0x7e).contains(unit)) { return false; }
        let (first, trailing) = match text.split_first() { Some(parts) => parts, None => return true };
        self.append(u32::from(*first), u, ambiguous);
        if let Some(last) = trailing.last() {
            // The first scalar can join the preceding cluster. The rest
            // are separate one-column clusters, including the last scalar.
            self.column = self.column.wrapping_add(trailing.len() - 1) & 7;
            self.cluster.clear();
            self.cluster_breaks = GraphemeState::default();
            self.append(u32::from(*last), u, ambiguous);
        }
        true
    }

    fn append(&mut self, c: u32, u: &Unicode, ambiguous: usize) {
        if !self.initialized {
            self.initialized = true;
            self.known = true;
        }
        if matches!(c, 9 | 10 | 13 | 0xfeff) {
            if c != 0xfeff {
                self.column = 0;
                self.known = true;
            }
            self.cluster.clear();
            self.cluster_breaks = GraphemeState::default();
            return;
        }
        if self.cluster_breaks.push(u, c) {
            self.cluster.clear();
        }
        if self.cluster.len() == 256 {
            // The serialized stream retained the suffix. Its column can no
            // longer be proven by the bounded spelling, so avoid literal TAB.
            self.known = false;
            return;
        }
        let before = if self.cluster.is_empty() {
            0
        } else {
            u.width(&self.cluster, ambiguous)
        };
        self.cluster.push(c);
        let after = u.width(&self.cluster, ambiguous);
        self.column = self.column.wrapping_add(after).wrapping_sub(before) & 7;
    }
    fn column(&self) -> Option<usize> {
        if !self.initialized || self.known {
            Some(self.column)
        } else {
            None
        }
    }
}

struct TextEncoder<'a> {
    position: &'a mut RecordedPosition,
    unicode: &'a Unicode,
    ambiguous: usize,
    output: Option<&'a mut RecordingBuffer>,
}

impl TextEncoder<'_> {
    fn scalar(&mut self, scalar: u32) -> bool {
        if let Some(output) = &mut self.output {
            output.scalar(scalar);
            if output.refused { return false; }
        }
        self.position.append(scalar, self.unicode, self.ambiguous);
        true
    }

    fn text(&mut self, text: &[u16]) -> bool {
        char::decode_utf16(text.iter().copied())
            .all(|scalar| self.scalar(scalar.unwrap_or(char::REPLACEMENT_CHARACTER) as u32))
    }
}
pub struct Model {
    id: i64,
    unicode: Unicode,
    columns: usize,
    screen_rows: usize,
    retained: usize,
    ambiguous: usize,
    decoder_workspace: u64,
    history: history::Scrollback,
    archived_during_operation: usize,
    screen: VecDeque<Row>,
    spares: Vec<Row>,
    cursor_row: usize,
    column: usize,
    wrap_pending: bool,
    // Keep retained positions outside the viewport until input replaces them.
    offscreen_cursor: Option<CursorAnchor>,
    archived_cluster: Option<CellAnchor>,
    style: Style,
    cluster: Vec<u32>,
    cluster_breaks: GraphemeState,
    cluster_redraw: Option<ClusterRedraw>,
    layout_epoch: i64,
    cluster_row: i64,
    cluster_column: usize,
    cluster_width: usize,
    cluster_style: Style,
    sources: [Source; 3],
    logging: Option<u32>,
    recording_interval: u32,
    pub(crate) raw_interval: u32,
    record_unit: bool,
    finished: bool,
    failed: bool,
    auto_wrap: bool,
    origin: bool,
    insert: bool,
    application_cursor: bool,
    application_keypad: bool,
    mouse_tracking: u32,
    mouse_sgr: bool,
    mouse_generation: i32,
    margin_top: usize,
    margin_bottom: usize,
    tab_stops: [u64; 16],
    saved_cursor: SavedCursor,
    saved_position: Option<SavedPosition>,
    parked: Option<Page>,
    alternate: Option<Page>,
    normal_return: Option<SavedCursor>,
    alternate_cr: Option<usize>,
    active_source: usize,
    line_feed_returns: bool,
    bracketed_paste: bool,
    cursor_visible: bool,
    cursor_blink: bool,
    cursor_shape: u32,
    bells: u32,
    terminal_log: RecordingBuffer,
    text_log: RecordingBuffer,
    text_prefix_len: usize,
    terminal_last_line: Option<i64>,
    terminal_previous_cr: bool,
    pub(crate) terminal_threshold: u64,
    terminal_pending_bound: u64,
    terminal_threshold_deferred: bool,
    terminal_threshold_checked: bool,
    retirement_capture: bool,
    terminal_retirement: Option<TerminalRetirement>,
    observe: bool,
    observations: Vec<ReceiveObservation>,
    replies: Vec<u8>,
    position: RecordedPosition,
    view_rows: Vec<RowView>,
    feed_bytes: u64,
    feed_batches: u64,
    snapshots: u64,
    receive_only: bool,
    unsupported: u64,
    accounted: u64,
    peak_owned: u64,
    limit: u64,
    quota: u64,
    generation: u64,
    content_stamp: i64,
    // An uninterrupted batch of inserted layout gaps. Physical row IDs in
    // this interval are ordered by allocation and each row starts its own origin.
    inserted_gaps: InsertedGaps,
    // Unmodified inserted rows between split bodies after reflow. Track their
    // ID bounds too, since a lookup may explicitly request one of those rows.
    reflowed_gap: Option<(Range<usize>, Range<i64>)>,
    // Prefix of the last projected row whose cells have all been erased.
    erased_prefix: Option<ErasedPrefix>,
    erased_tab_suffix: Option<ErasedTabSuffix>,
    // Layout replacement clears both caches. In-place content edits advance
    // the row revisions, including independent tab changes.
    visible_continuation: Option<(i64, i64, usize, usize)>,
    positioned_space: Option<(i64, i64, usize, usize)>,
    tab_follower: Option<TabFollower>,
    pending_tab_rows: PendingTabRows,
    retiring_prefix: RetiringPrefix,
    prepared: PreparedOperation,

}
fn row_ring_bytes(rows: &VecDeque<Row>) -> usize {
    // The pinned Rust toolchain reserves one slot to separate the head and tail.
    (rows.capacity() + 1) * size_of::<Row>()
}

impl Model {
    pub fn new(columns: usize, rows: usize, retained: usize, ambiguous: usize) -> Self {
        let mut screen = VecDeque::with_capacity(rows);
        screen.push_back(Row::new(next_row_id(), columns));
        let mut result = Self {
            id: screen[0].id,
            unicode: Unicode::new(),
            columns,
            screen_rows: rows,
            retained,
            ambiguous,
            decoder_workspace: 0,
            history: history::Scrollback::new(retained),
            archived_during_operation: 0,
            screen,
            spares: Vec::with_capacity(2),
            cursor_row: 0,
            column: 0,
            wrap_pending: false,
            offscreen_cursor: None,
            archived_cluster: None,
            style: Style::default(),
            cluster: Vec::with_capacity(256),
            cluster_breaks: GraphemeState::default(),
            cluster_redraw: None,
            layout_epoch: 0,
            cluster_row: 0,
            cluster_column: 0,
            cluster_width: 0,
            cluster_style: Style::default(),
            sources: [
                Source::default(),
                Source::default(),
                Source {
                    started: true,
                    ..Source::default()
                },
            ],
            logging: None,
            recording_interval: 0,
            raw_interval: 0,
            record_unit: true,
            finished: false,
            failed: false,
            auto_wrap: true,
            origin: false,
            insert: false,
            application_cursor: false,
            application_keypad: false,
            mouse_tracking: 0,
            mouse_sgr: false,
            mouse_generation: 0,
            margin_top: 0,
            margin_bottom: rows - 1,
            tab_stops: DEFAULT_TABS,
            saved_cursor: SavedCursor::default(),
            saved_position: None,
            parked: None,
            alternate: None,
            normal_return: None,
            alternate_cr: None,
            active_source: 0,
            line_feed_returns: false,
            bracketed_paste: false,
            cursor_visible: true,
            cursor_blink: true,
            cursor_shape: 0,
            bells: 0,
            terminal_log: RecordingBuffer::new(),
            text_log: RecordingBuffer::new(),
            text_prefix_len: 0,
            terminal_last_line: None,
            terminal_previous_cr: false,
            terminal_threshold: 10_240,
            terminal_pending_bound: 0,
            terminal_threshold_deferred: false,
            terminal_threshold_checked: false,
            retirement_capture: false,
            terminal_retirement: None,
            observe: false,
            observations: Vec::new(),
            replies: Vec::with_capacity(2048),
            position: RecordedPosition::default(),
            view_rows: Vec::new(),
            feed_bytes: 0,
            feed_batches: 0,
            snapshots: 0,
            receive_only: false,
            unsupported: 0,
            accounted: 0,
            peak_owned: 0,
            limit: u64::MAX,
            quota: 0,
            generation: 0,
            content_stamp: 0,
            inserted_gaps: Default::default(),
            reflowed_gap: None,
            erased_prefix: None,
            erased_tab_suffix: None,
            visible_continuation: None,
            positioned_space: None,
            tab_follower: None,
            pending_tab_rows: PendingTabRows::default(),
            retiring_prefix: RetiringPrefix::default(),
            prepared: PreparedOperation::default(),
        };
        LIVE_MODELS.fetch_add(1, Ordering::Relaxed);
        result.update_accounting();
        result
    }
    fn owned(&self) -> u64 {
        (size_of::<Self>()
            + row_ring_bytes(&self.screen)
            + self.spares.capacity() * size_of::<Row>()
            + self.screen.iter().map(Row::bytes).sum::<usize>()
            + self.spares.iter().map(Row::bytes).sum::<usize>()
            + [&self.parked, &self.alternate]
                .into_iter()
                .flatten()
                .map(|page| {
                    row_ring_bytes(&page.screen)
                        + page.screen.iter().map(Row::bytes).sum::<usize>()
                })
                .sum::<usize>()
            + self.cluster.capacity() * 4
            + self.cluster_redraw.as_ref().map_or(0, |redraw| redraw.text.len() * size_of::<u16>())
            + self.position.cluster.capacity() * 4
            + self
                .sources
                .iter()
                .map(|s| s.parameters.capacity() + s.text_sequence.capacity() + s.decoded_sequence.capacity() + s.last_graphic.capacity() * 4)
                .sum::<usize>()
            + self.terminal_log.bytes.capacity()
            + self.text_log.bytes.capacity()
            + self.observations.capacity() * size_of::<ReceiveObservation>()
            + self.replies.capacity()
            + self.view_rows.capacity() * size_of::<RowView>()) as u64
            + self.decoder_workspace
            + self.history.owned_bytes(self.retained)
    }

    #[cfg(windows)]
    pub fn use_legacy_decoder(&mut self, page: u32, shift_kana: bool) -> Result<(), i32> {
        self.sources[0].legacy = Some(Receiver::new(page, shift_kana)?);
        self.sources[1].legacy = Some(Receiver::new(page, shift_kana)?);
        self.sources[0].started = true;
        self.sources[1].started = true;
        self.decoder_workspace = crate::legacy_receive::workspace_bytes(page);
        self.update_accounting();
        Ok(())
    }
    fn update_accounting(&mut self) {
        self.invalidate_prepared();
        let owned = self.owned();
        account(self.accounted, owned);
        self.accounted = owned;
        self.peak_owned = self.peak_owned.max(owned);
        let cells = self.history.cell_capacity()
            + self
                .screen
                .iter()
                .chain(self.spares.iter())
                .chain([&self.parked, &self.alternate].into_iter().flatten().flat_map(|page| &page.screen))
                .map(|r| r.cells.capacity() as u64)
                .sum::<u64>();
        self.quota = owned + cells * (64 - size_of::<CellView>() as u64);
    }
    pub fn stats(&mut self) -> Stats {
        Stats {
            feed_bytes: self.feed_bytes,
            feed_batches: self.feed_batches,
            snapshot_exports: self.snapshots,
            unsupported: self.unsupported,
            owned_bytes: self.accounted,
            peak_owned_bytes: self.peak_owned,
            rows: (self.history.len() + self.screen.len()) as u64,
        }
    }
    pub fn effects(&self) -> Effects {
        Effects {
            text: self.text_log.bytes.as_ptr(),
            text_length: self.text_log.bytes.len() as u32,
            reserved0: ((self.bracketed_paste as u32) << 4)
                | ((self.application_cursor as u32) << 5)
                | ((self.application_keypad as u32) << 6)
                | ((self.parked.is_some() as u32) << 7)
                | (self.bells << 8),
            terminal: self.terminal_log.bytes.as_ptr(),
            terminal_length: self.terminal_log.bytes.len() as u32,
            reply_length: self.replies.len() as u32,
            replies: self.replies.as_ptr(),
            mouse_tracking: self.mouse_tracking | ((self.mouse_sgr as u32) << 31),
            mouse_generation: self.mouse_generation,
            layout_epoch: self.layout_epoch,
            observations: self.observations.as_ptr(),
            observation_count: self.observations.len() as u32,
            recording_refused: (self.text_log.refused || self.terminal_log.refused) as u32,
        }
    }
    fn start_call(&mut self, flags: u32) -> Result<(), i32> {
        self.invalidate_prepared();
        self.content_stamp = self.content_stamp.checked_add(1).ok_or(RESOURCE)?;
        self.archived_during_operation = 0;
        self.clear_effects();
        if self.failed {
            return Err(UNSUPPORTED);
        }
        self.observe = flags & 4 != 0;
        let flags = flags & 3;
        if let Some(prior) = self.logging {
            if prior != flags {
                self.unsupported += 1;
                self.failed = true;
                return Err(UNSUPPORTED);
            }
        } else {
            self.logging = Some(flags);
        }
        Ok(())
    }
    fn finish_result(&mut self, result: Result<(), i32>) -> Result<(), i32> {
        if let Err(code) = result {
            self.failed = true;
            if code == UNSUPPORTED {
                self.unsupported += 1;
            }
        } else {
            if self.parked.is_none() && self.logging.unwrap_or(0) & 2 != 0 {
                // A redraw may still receive more scalars in the next batch.
                // Preserve its comparison until the grapheme ends or matches.
                let redrawing = self.cluster_redraw.as_ref().map(|_| self.cluster_row);
                for row in &mut self.screen {
                    if Some(row.id) != redrawing { row.settle_restored_submission(); }
                }
            }
            if self.archived_during_operation != 0 {
                // Once history is requested, keep newly archived rows indexed and
                // work through any backlog faster than live output adds to it.
                self.history.index_rows(self.archived_during_operation.saturating_mul(2));
            }
        }
        self.update_accounting();
        result
    }
    pub fn feed(&mut self, index: usize, payload: &[u8], flags: u32) -> Result<(), i32> {
        self.start_call(flags)?;
        if index > 2 || (self.finished && index != 2) {
            return Err(1);
        }
        self.feed_batches += 1;
        self.feed_bytes += payload.len() as u64;
        if payload.first().map_or(false, |byte| *byte != b'\n') { self.terminal_previous_cr = false; }
        if self.receive_only && !payload.is_empty() {
            self.interrupt_text_sequences(Some(index), true);
        }
        self.active_source = index;
        let mut source = std::mem::take(&mut self.sources[index]);
        let result = self.decode(&mut source, payload, false);
        self.sources[index] = source;
        self.finish_result(result)
    }
    pub fn set_receive_only(&mut self) { self.receive_only = true; }

    #[cfg(test)]
    pub fn complete(&mut self, flags: u32) -> Result<(), i32> {
        self.complete_receive(flags, false)
    }

    pub fn complete_receive(&mut self, flags: u32, flush_text: bool) -> Result<(), i32> {
        self.start_call(flags)?;
        if self.finished {
            return Ok(());
        }
        let mut result = Ok(());
        if self.receive_only { self.finish_text_prefix(); }
        for index in 0..2 {
            self.active_source = index;
            #[cfg(all(test, windows))]
            if let Err(error) = check_eof_converter(&self.sources[index], EofConverterWalk::Execute(index)) {
                result = Err(error);
                break;
            }
            let mut source = std::mem::take(&mut self.sources[index]);
            result = self.decode(&mut source, &[], true);
            self.sources[index] = source;
            if result.is_err() {
                break;
            }
        }
        if result.is_ok() {
            self.finished = true;
            if self.receive_only {
                self.interrupt_text_sequences(None, true);
            }
            self.flush_alternate_cr();
            if flush_text && flags & 2 != 0 && self.parked.is_none() {
                self.flush_normal_text();
            }
        }
        self.finish_result(result)
    }
    pub fn flush(&mut self, flags: u32) -> Result<(), i32> {
        self.reflowed_gap = None;
        self.start_call(flags)?;
        if flags & 2 != 0 {
            if self.parked.is_some() {
                self.flush_alternate_cr();
            } else {
                self.flush_normal_text();
            }
        }
        self.update_accounting();
        Ok(())
    }

    const RECORD_RAW: u32 = 8;

    pub fn check_recording_start(&self, flags: u32, interval: u32) -> Result<(), i32> {
        if self.finished || self.failed || flags == 0 || flags & !(3 | Self::RECORD_RAW) != 0 || self.raw_interval != 0 {
            return Err(1);
        }
        if self.logging.map_or(false, |active| active != 0) || flags & Self::RECORD_RAW != 0 && interval == 0 {
            return Err(1);
        }
        Ok(())
    }

    pub fn begin_recording(&mut self, flags: u32, interval: u32) -> Result<(), i32> {
        self.check_recording_start(flags, interval)?;
        self.reflowed_gap = None;
        if flags & Self::RECORD_RAW != 0 {
            self.raw_interval = interval;
        }
        let flags = flags & 3;
        if flags == 0 { return Ok(()); }
        self.logging = Some(flags);
        self.terminal_last_line = None;
        self.terminal_previous_cr = false;
        self.drop_redraw_prefix();
        self.retiring_prefix = RetiringPrefix::default();
        self.recording_interval = interval;
        self.position = RecordedPosition::default();
        if flags & 2 != 0 {
            let screen = if let Some(page) = &mut self.parked {
                &mut page.screen
            } else {
                &mut self.screen
            };
            let mut carry = false;
            let exclude = |row: &mut Row, carry: &mut bool| {
                // Empty snapshots preserve a recorded blank line, including
                // fragments that reflow placed before its line boundary.
                if row.has_recording_content() {
                    row.reset_submission();
                } else {
                    row.shifted_submission = None;
                }
                row.excluded = *carry || row.has_text_content();
                *carry = row.soft && row.excluded;
            };
            self.history.edit_rows(false, |row| exclude(row, &mut carry));
            screen.iter_mut().for_each(|row| exclude(row, &mut carry));
            carry = false;
            let extend = |row: &mut Row, carry: &mut bool| {
                row.excluded |= row.soft && *carry;
                *carry = row.excluded;
            };
            screen.iter_mut().rev().for_each(|row| extend(row, &mut carry));
            self.history.edit_rows(true, |row| extend(row, &mut carry));
        }
        self.update_accounting();
        Ok(())
    }

    pub fn check_cutoff(&mut self, flags: u32, owner: u32, abort: bool) -> Result<(), i32> {
        let projection = flags & 3;
        let raw = if flags & Self::RECORD_RAW != 0 { owner } else { 0 };
        if self.raw_interval != raw || self.logging.unwrap_or(0) != projection
            || projection != 0 && self.recording_interval != owner {
            return Err(1);
        }
        if !abort && projection != 0 { self.admit(2, 0, &[], projection)?; }
        Ok(())
    }

    pub fn cutoff_recording(&mut self, flags: u32, interval: u32, abort: bool) -> Result<(), i32> {
        if flags == Self::RECORD_RAW {
            self.raw_interval = 0;
            self.clear_effects();
            return Ok(());
        }
        let flags = flags & !Self::RECORD_RAW;
        self.reflowed_gap = None;
        if abort {
            self.clear_effects();
            self.text_prefix_len = 0;
            self.alternate_cr = None;
        } else {
            self.admit(2, 0, &[], flags)?;
            self.flush(flags)?;
            if self.receive_only { self.finish_text_prefix(); }
        }
        if self.receive_only { self.interrupt_text_sequences(None, !abort); }
        if flags & 1 != 0 && (!abort || self.parked.is_none()) {
            self.capture_terminal(!abort);
        }
        self.logging = Some(0);
        self.raw_interval = 0;
        self.drop_redraw_prefix();
        self.retiring_prefix = RetiringPrefix::default();
        self.recording_interval = interval;
        self.update_accounting();
        Ok(())
    }
    pub fn prepare_resize(&self, columns: usize, rows: usize) -> Result<PreparedResize, i32> {
        let rows = rows.min(self.retained);
        if self.resize_required(columns, rows) > self.limit {
            return Err(5);
        }
        let page = if columns == self.columns && rows == self.screen_rows {
            ResizePage::Unchanged
        } else if self.parked.is_some() {
            ResizePage::Alternate
        } else if columns == self.columns {
            ResizePage::HeightOnly
        } else {
            ResizePage::Normal(reflow::normal(
                self,
                &self.screen,
                self.reflow_cursors(self.reflow_cursor(), self.auto_wrap),
                self.reflow_cluster(),
                columns,
            )?)
        };
        Ok(PreparedResize {
            owner: self.id,
            generation: self.generation,
            columns,
            rows,
            page,
        })
    }

    pub fn apply_resize(&mut self, plan: PreparedResize) -> Result<(), i32> {
        if !self.can_apply_resize(&plan) {
            return Err(1);
        }
        self.clear_effects();
        self.drop_redraw_prefix();
        if !matches!(plan.page, ResizePage::Unchanged) { self.reflowed_gap = None; }
        let placement_changed = !self.terminal_threshold_deferred || match &plan.page {
            ResizePage::HeightOnly => (self.history.len() + self.screen.len()).saturating_sub(plan.rows) != self.history.len(),
            ResizePage::Normal(reflow) => {
                let current = self.history.iter().chain(&self.screen);
                let placed = |(_, row): &(usize, &Row)| row.soft || row.has_text_content();
                let mut planned = reflow.rows.iter().enumerate().filter(placed);
                reflow.rows.len().saturating_sub(plan.rows) != self.history.len()
                    || !current.enumerate().filter(placed).all(|(at, before)| planned.next()
                        .map_or(false, |(next, after)| at == next && before.same_terminal_placement(after)))
                    || planned.next().is_some()
            }
            _ => false,
        };
        match plan.page {
            ResizePage::Unchanged => return Ok(()),
            ResizePage::Alternate => { self.inserted_gaps = Default::default(); self.clip_alternate(self.columns, plan.columns, plan.rows); }
            ResizePage::HeightOnly => self.resize_normal_height(plan.rows),
            ResizePage::Normal(reflow) => { self.inserted_gaps = Default::default(); self.apply_reflow(reflow, plan.columns, plan.rows); }
        }
        if self.logging.unwrap_or(0) & 1 != 0 && self.parked.is_none() && (placement_changed || self.terminal_retirement.is_some()) {
            self.check_terminal_threshold(0);
        }
        self.erased_prefix = None;
        self.erased_tab_suffix = None;
        self.visible_continuation = None;
        self.positioned_space = None;
        self.layout_epoch = self.layout_epoch.wrapping_add(1);
        self.update_accounting();
        Ok(())
    }

    pub fn can_apply_resize(&self, plan: &PreparedResize) -> bool {
        plan.owner == self.id && plan.generation == self.generation
    }

    #[cfg(test)]
    pub fn resize(&mut self, columns: usize, rows: usize) -> Result<(), i32> {
        self.apply_resize(self.prepare_resize(columns, rows)?)
    }

    pub fn resize_required(&self, columns: usize, rows: usize) -> u64 {
        let staged = self.quota + size_of::<crate::ResizePlan>() as u64;
        if columns == self.columns && rows == self.screen_rows || self.parked.is_some() {
            return staged;
        }
        if columns == self.columns {
            let history_after = (self.history.len() + self.screen.len()).saturating_sub(rows);
            let can_capture = self.logging.unwrap_or(0) & 1 != 0 && self.terminal_threshold != 0
                && self.terminal_pending_bound > self.terminal_threshold
                && (!self.terminal_threshold_deferred || history_after != self.history.len());
            let effect = if can_capture { self.height_resize_terminal_growth() } else { 0 };
            return staged + self.normal_height_growth(&self.screen, rows) + effect;
        }
        self.reflow_required(&self.screen, columns) + size_of::<crate::ResizePlan>() as u64
    }

    fn height_resize_terminal_growth(&self) -> u64 {
        // A height change only moves existing rows. With no pending history,
        // all output comes from the original screen, including line separators.
        let limit = RECORDING_EFFECT_LIMIT as u64;
        let bytes = if self.history.terminal_pending().1 == 0 {
            self.screen.iter().map(|row| 2 * (row.potential_units() + 2)).sum::<u64>().min(limit)
        } else { limit };
        let capacity = self.terminal_log.bytes.capacity() as u64;
        if capacity >= bytes { return 0; }
        // Vec may double the last capacity on the append that crosses it.
        (bytes * 2).max(8) - capacity
    }

    fn normal_height_growth(&self, screen: &VecDeque<Row>, rows: usize) -> u64 {
        let total = self.history.len() + screen.len();
        let visible = total.min(rows);
        let archived = total - visible;
        let growth = |needed: usize, capacity: usize| {
            if needed > capacity {
                (needed + 1).next_power_of_two().max(capacity * 2) * size_of::<Row>()
            } else {
                0
            }
        };
        let transferred = screen.iter().take(archived.saturating_sub(self.history.len()));
        let (revised, owners) = Self::incoming_history_revisions(transferred.clone());
        let revision_growth = self.history.revision_growth(revised) + self.history.inherited_revision_growth(owners);
        let index_growth = if self.history.index_is_current() {
            transferred
                .filter(|row| row.dirty())
                .map(Row::plain_growth_bound)
                .sum()
        } else {
            0
        };
        growth(visible, screen.capacity()) as u64 + growth(archived, self.history.capacity()) as u64 + index_growth + revision_growth
    }

    fn incoming_history_revisions<'a>(rows: impl Iterator<Item = &'a Row>) -> (usize, usize) {
        rows.fold((0, 0), |(revised, owners), row| {
            (revised + usize::from(row.may_revise_submitted_text()), owners + row.inherited_scroll_revisions().len())
        })
    }

    fn resize_normal_height(&mut self, rows: usize) {
        let cursor = self.reflow_cursor();
        let cluster = self.reflow_cluster();
        let (saved_position, saved_cursor) = self.saved_resize_positions();
        let archived = (self.history.len() + self.screen.len()).saturating_sub(rows);
        let moved_into_history = archived.saturating_sub(self.history.len());
        let returned = self.history.len().saturating_sub(archived);
        let index_is_current = self.history.index_is_current();
        // Reserve the final destination while its old buffer is still
        // charged. Intermediate growth can exceed the resize reservation.
        if moved_into_history != 0 {
            self.inserted_gaps.shift(0, self.screen_rows - 1, moved_into_history.min(self.screen_rows), false, false);
            self.pending_tab_rows.shift(0, self.screen_rows - 1, moved_into_history.min(self.screen_rows), false);
        } else if returned != 0 {
            self.inserted_gaps.shift(0, rows - 1, returned.min(rows), true, false);
            self.pending_tab_rows.shift(0, rows - 1, returned.min(rows), true);
        }
        self.screen.reserve(returned);
        self.history.reserve_rows(moved_into_history);
        let (revised, owners) = Self::incoming_history_revisions(self.screen.iter().take(moved_into_history));
        self.history.reserve_revision_indexes(revised, owners);
        if moved_into_history != 0 { self.history.remember_screen_boundary(); }
        while self.history.len() < archived {
            self.history.push(self.screen.pop_front().unwrap());
        }
        while self.history.len() > archived {
            self.screen.push_front(self.history.pop_back().unwrap());
        }
        for index in 0..returned {
            self.pending_tab_rows.set(index, self.screen[index].has_pending_tab_context());
        }
        if index_is_current {
            self.history.index_rows(moved_into_history);
        }
        self.screen_rows = rows;
        self.place_reflow_cursor(cursor, true);
        self.place_reflow_cluster(cluster);
        self.settle_visible_split_restorations(returned);
        self.remap_saved_positions(saved_position, saved_cursor);
        self.margin_top = 0;
        self.margin_bottom = rows - 1;
    }

    fn reflow_cursor(&self) -> CursorAnchor {
        self.offscreen_cursor.unwrap_or(CursorAnchor {
            row: self.history.len() + self.cursor_row,
            column: self.column,
            wrap_pending: self.wrap_pending,
        })
    }

    fn position_after_reflow(&self, mut saved: SavedPosition, mapped: Option<CursorAnchor>) -> SavedPosition {
        saved.archived = None;
        saved.archive_lost = saved.normal_screen && mapped.is_none();
        if let Some(anchor) = mapped {
            if anchor.row < self.history.len() {
                saved.archived = Some(RetainedCursor { anchor, row_id: self.history[anchor.row].id });
            } else {
                // A visible save uses a screen coordinate, even if the text scrolls.
                saved.row = anchor.row - self.history.len();
                saved.column = anchor.column;
                saved.wrap_pending = anchor.wrap_pending;
            }
        }
        saved
    }

    fn remap_saved_positions(&mut self, position: Option<CursorAnchor>, full: Option<CursorAnchor>) {
        self.saved_position = self.saved_position.map(|saved| self.position_after_reflow(saved, position));
        self.saved_cursor.position = self.saved_cursor.position.map(|saved| self.position_after_reflow(saved, full));
    }

    fn resolve_saved_position(&self, saved: SavedPosition) -> Option<CursorAnchor> {
        if !saved.normal_screen || saved.archive_lost { return None; }
        if let Some(archived) = saved.archived {
            return self.history.get(archived.anchor.row).filter(|row| row.id == archived.row_id)
                .map(|_| archived.anchor);
        }
        Some(saved.screen_anchor(self.history.len()))
    }

    fn saved_resize_positions(&self) -> (Option<CursorAnchor>, Option<CursorAnchor>) {
        (
            self.saved_position.and_then(|saved| self.resolve_saved_position(saved)),
            self.saved_cursor.position.and_then(|saved| self.resolve_saved_position(saved)),
        )
    }

    fn reflow_cursors(&self, active: CursorAnchor, auto_wrap: bool) -> reflow::Cursors {
        let (saved_position, saved_cursor) = self.saved_resize_positions();
        reflow::Cursors {
            active,
            auto_wrap,
            saved_position,
            saved_cursor,
            saved_auto_wrap: self.saved_cursor.auto_wrap,
        }
    }

    fn reflow_cluster(&self) -> Option<CellAnchor> {
        if let Some(archived) = self.archived_cluster { return Some(archived); }
        if self.cluster_row == 0 { return None; }
        let index = self.screen.iter().position(|row| row.id == self.cluster_row)?;
        Some(CellAnchor { row: self.history.len() + index, column: self.cluster_column })
    }

    fn place_reflow_cursor(&mut self, cursor: CursorAnchor, retained: bool) {
        let cursor = cursor.with_auto_wrap(self.auto_wrap);
        let archived = self.history.len();
        let visible = archived..archived + self.screen_rows;
        let offscreen = !visible.contains(&cursor.row) || cursor.column >= self.columns;
        self.offscreen_cursor = (retained && offscreen).then_some(cursor);
        self.cursor_row = cursor.row.saturating_sub(archived).min(self.screen_rows - 1);
        (self.column, self.wrap_pending) = cursor.visible_column(self.columns);
    }

    fn place_reflow_cluster(&mut self, cluster: Option<CellAnchor>) {
        self.cluster_row = 0;
        self.archived_cluster = None;
        if let Some(anchor) = cluster {
            if let Some(index) = anchor.row.checked_sub(self.history.len()) {
                if let Some(row) = self.screen.get(index) {
                    self.cluster_row = row.id;
                    self.cluster_column = anchor.column;
                }
            } else {
                self.archived_cluster = Some(anchor);
            }
        }
    }

    fn clear_archived_anchors(&mut self) {
        self.offscreen_cursor = None;
        self.archived_cluster = None;
    }

    fn reflow_required(&self, screen: &VecDeque<Row>, columns: usize) -> u64 {
        let content = self
            .history
            .iter()
            .chain(screen)
            .map(|r| r.reflow_columns() + r.format_units())
            .sum::<usize>();
        let fragments = (self.history.len() + screen.len() + 2 + content / (columns - 1))
            .min(self.retained + 1);
        let copy = self
            .history
            .iter()
            .chain(screen)
            .map(Row::bytes)
            .sum::<usize>();
        self.quota
            + (copy as u64 * 6)
            + (fragments as u64 * (columns as u64 * 96 + 512))
            + 2 * 1024 * 1024
    }

    fn clear_effects(&mut self) {
        self.text_log.clear();
        self.terminal_log.clear();
        self.replies.clear();
        self.observations.clear();
        self.bells = 0;
    }

    fn apply_reflow(&mut self, mut planned: reflow::Reflow, columns: usize, rows: usize) {
        let resumes_restoration = self.cluster_redraw.is_some() && self.reflow_cluster().map_or(false, |anchor| {
            self.normal_row(anchor.row).submitted.as_ref().map_or(false, |prior| prior.check_restoration)
        });
        self.retiring_prefix = RetiringPrefix::default();
        let first = planned.rows.len().saturating_sub(rows);
        self.screen = planned.rows.split_off(first);
        self.pending_tab_rows = PendingTabRows::default();
        for (index, row) in self.screen.iter().enumerate() {
            self.pending_tab_rows.set(index, row.has_pending_tab_context());
        }
        self.history.replace(planned.rows, self.maintains_text_split());
        if planned.terminal.refused {
            self.terminal_log.refuse();
        } else if !planned.terminal.bytes.is_empty() || planned.terminal.pending_terminal_tab.is_some() {
            self.terminal_log.append(&planned.terminal.bytes);
            if !self.terminal_log.refused { self.terminal_log.pending_terminal_tab = planned.terminal.pending_terminal_tab; }
            self.terminal_last_line = planned.terminal_last_line;
            self.terminal_retirement = Some(TerminalRetirement { remainder: RetirementRemainder::RetainedPrefix(self.history.len()), spacing: planned.terminal_spacing });
        }
        self.columns = columns;
        self.screen_rows = rows;
        self.place_reflow_cursor(planned.cursor, planned.cursor_retained);
        self.place_reflow_cluster(planned.cluster);
        if resumes_restoration {
            if let Some(anchor) = self.reflow_cluster() {
                self.edit_retained_row(anchor.row, Row::check_restoration_after_edit);
            }
        }
        self.settle_visible_split_restorations(self.screen.len());
        if self.maintains_text_split() {
            let mut start = 0;
            for index in 0..=self.screen.len() {
                if let Some(row) = self.screen.get(index).filter(|r| r.wrap_padding_flags & INSERTED_LAYOUT_GAP != 0
                    && !r.has_recording_content() && r.split_edits().is_empty()) {
                    self.inserted_gaps.remember(index, row.id);
                }
                if self.screen.get(index).map_or(false, Row::is_unedited_inserted_row) { continue; }
                if index > start && self.reflowed_gap.as_ref().map_or(true, |(span, _)| index - start > span.len()) {
                    let mut ids = self.screen.range(start..index).map(|row| row.id);
                    let first = ids.next().unwrap();
                    let (lo, hi) = ids.fold((first, first), |(lo, hi), id| (lo.min(id), hi.max(id)));
                    self.reflowed_gap = Some((start..index, lo..hi + 1));
                }
                start = index + 1;
            }
        }
        self.remap_saved_positions(planned.saved_position, planned.saved_cursor);
        if planned.text.refused {
            self.text_log.refuse();
        } else {
            self.text_log.append(&planned.text.bytes);
        }
        self.position = planned.position;
        self.margin_top = 0;
        self.margin_bottom = self.screen_rows - 1;
    }

    fn clip_alternate(&mut self, old_columns: usize, columns: usize, rows: usize) {
        let truncated = self.screen.len() > rows;
        self.screen.truncate(rows);
        for (index, row) in self.screen.iter_mut().enumerate() {
            if old_columns == columns && !(truncated && index + 1 == rows && row.soft) { continue; }
            row.clip_cells(columns);
            row.tabs.retain_mut(|tab| tab.resize_alternate(columns as u16));
            row.retain_formats(|mark| mark.column as usize <= columns);
            row.soft = false;
            row.wrapped_columns = 0;
            row.invalidate();
        }
        let cursor_clipped = self.cursor_row >= rows || self.column >= columns;
        if old_columns != columns || cursor_clipped {
            self.wrap_pending = false;
        }
        let adjacent_cluster = self.cluster_column + self.cluster_width == self.column
            && self.screen.get(self.cursor_row).map_or(false, |row| row.id == self.cluster_row);
        if cursor_clipped || (old_columns != columns && !adjacent_cluster) {
            self.cluster_row = 0;
        } else if truncated && !self.screen.iter().any(|row| row.id == self.cluster_row) {
            self.cluster_row = 0;
        }
        self.cursor_row = self.cursor_row.min(rows - 1);
        self.column = self.column.min(columns - 1);
        self.columns = columns;
        self.screen_rows = rows;
        self.margin_top = 0;
        self.margin_bottom = rows - 1;
    }
    fn decode(&mut self, source: &mut Source, payload: &[u8], flush: bool) -> Result<(), i32> {
        #[cfg(windows)]
        if let Some(mut receiver) = source.legacy.take() {
            let requires_apartment = receiver.requires_apartment();
            let mut emitted = false;
            let mut batch = || {
                let mut converter = BatchConverter::default();
                for byte in payload
                    .iter()
                    .copied()
                    .map(Some)
                    .chain(flush.then_some(None))
                {
                    if self.receive_only {
                        self.decode_legacy_text_byte(source, &mut receiver, &mut converter, byte)?;
                        continue;
                    }
                    for item in receiver
                        .decode_byte(&mut converter, byte, source.escape != 0, self.recording_interval)?
                        .into_scalars()
                    {
                        emitted = true;
                        self.apply(source, item.scalar, item.interval)?;
                    }
                }
                Ok(())
            };
            let result = if requires_apartment {
                in_receive_apartment(batch)
            } else {
                batch()
            };
            source.legacy = Some(receiver);
            if result.is_ok() && !emitted && !payload.is_empty() { self.keep_redraw_prefix_current(); }
            return result;
        }
        if self.receive_only {
            return self.decode_received_utf8(source, payload, flush);
        }
        let mut emitted = false;
        for &byte in payload {
            let mut interval = if source.pending_count == 0 {
                source.pending_interval = self.recording_interval;
                self.recording_interval
            } else {
                source.pending_interval
            };
            for scalar in decode_utf8_byte(&mut source.pending, &mut source.pending_count, byte)? {
                emitted = true;
                self.emit(source, scalar, interval)?;
                interval = self.recording_interval;
                source.pending_interval = interval;
            }
        }
        if let Some(scalar) = finish_utf8(flush, &mut source.pending_count) {
            self.emit(source, scalar, source.pending_interval)?;
        } else if !emitted && source.pending_count != 0 {
            self.keep_redraw_prefix_current();
        }
        Ok(())
    }
    fn emit(&mut self, source: &mut Source, c: u32, interval: u32) -> Result<(), i32> {
        if suppress_initial_bom(&mut source.started, c) {
            return Ok(());
        }
        self.apply(source, c, interval)
    }

    #[cfg(windows)]
    fn decode_legacy_text_byte(&mut self, source: &mut Source, receiver: &mut Receiver,
        converter: &mut BatchConverter, byte: Option<u8>) -> Result<(), i32> {
        let recording = self.logging.unwrap_or(0) & 2 != 0;
        let in_vt = legacy_vt_byte(source.escape, byte, true);
        let decoded = receiver.decode_byte(converter, byte, in_vt, self.recording_interval)?;
        let byte = match byte {
            Some(b) => b,
            None => {
                Self::interrupt_text_source(source, &mut self.text_log, recording);
                source.pending_count = 0;
                source.text_accounted_bytes = 0;
                return Ok(());
            }
        };
        let mut bytes = [0; 5];
        let previous = source.pending_count;
        bytes[..previous].copy_from_slice(&source.pending[..previous]);
        bytes[previous] = byte;
        let length = previous + 1;
        let pending = receiver.buffered_bytes();
        if pending > length || pending > source.pending.len() { return Err(RESOURCE); }
        // A control can be delivered independently inside an incomplete JIS designation.
        if pending == previous && pending != 0 && decoded.length == 1 && byte < 0x20 {
            Self::interrupt_text_source(source, &mut self.text_log, recording);
            return self.apply_scalar(source, u32::from(byte), self.recording_interval, Some(&[byte]));
        }
        let used = length - pending;
        let mut accounted = if recording { source.text_accounted_bytes } else { length };
        let count = decoded.length as usize;
        let mut start = 0;
        for (index, item) in decoded.into_scalars().enumerate() {
            // Recovery first emits the faulty unit, then reprocesses the last byte.
            // A VT escape released by the JIS converter consists of single ASCII bytes.
            let end = if index == 0 { used.saturating_sub(count - 1) } else { start + 1 };
            if end > used { return Err(RESOURCE); }
            let raw = &bytes[start..end];
            let skip = accounted.min(raw.len());
            if skip != 0 && recording || item.scalar == 0xfffd {
                self.legacy_text_fragment(source, raw, skip, recording, item.scalar == 0xfffd);
            } else {
                self.apply_scalar(source, item.scalar, self.recording_interval, Some(raw))?;
            }
            accounted -= skip;
            start = end;
        }
        if count == 0 && used != 0 {
            let raw = &bytes[..used];
            let skip = accounted.min(used);
            if recording && skip != 0 {
                self.legacy_text_fragment(source, raw, skip, true, false);
            } else if recording {
                self.release_text_prefix();
                if raw.starts_with(&[27]) && raw.len() > 1 {
                    self.text_log.append(b"!![[ESC:");
                    self.text_log.quoted(std::str::from_utf8(&raw[1..]).map_err(|_| RESOURCE)?);
                    self.text_log.append(b"]]!!");
                } else if raw.len() == 1 && matches!(raw[0], 14 | 15) {
                    self.text_log.single_control(u32::from(raw[0]));
                }
            }
            accounted -= skip;
        }
        source.pending[..pending].copy_from_slice(&bytes[used..length]);
        source.pending_count = pending;
        source.text_accounted_bytes = accounted;
        Ok(())
    }

    #[cfg(windows)]
    fn legacy_text_fragment(&mut self, source: &mut Source, raw: &[u8], skip: usize, recording: bool, invalid: bool) {
        if recording { self.release_text_prefix(); }
        if !source.text_sequence.is_empty() {
            self.text_log.hex_marker(b"FRG", &[&source.text_sequence]);
            source.text_sequence.clear();
            source.decoded_sequence.clear();
        }
        source.text_sequence_split = source.escape != 0;
        if recording && skip < raw.len() {
            if source.escape != 0 && !invalid {
                source.text_sequence.extend_from_slice(&raw[skip..]);
            } else {
                self.text_log.hex_marker(if invalid && skip == 0 { b"BAD" } else { b"FRG" }, &[&raw[skip..]]);
            }
        }
    }

    fn decode_received_utf8(&mut self, source: &mut Source, bytes: &[u8], eof: bool) -> Result<(), i32> {
        let recording = self.logging.unwrap_or(0) & 2 != 0;
        for &byte in bytes {
            source.pending[source.pending_count] = byte;
            source.pending_count += 1;
            if !recording { source.text_accounted_bytes = source.pending_count; }
            while source.pending_count != 0 {
                let pending = &source.pending[..source.pending_count];
                let (value, used) = match next_utf8_unit(pending) {
                    Some(unit) => unit,
                    None => break,
                };
                let skip = used.min(source.text_accounted_bytes);
                if value.is_none() || skip != 0 {
                    if recording { self.release_text_prefix(); }
                    if skip != 0 && recording && source.escape != 0 && value.is_some() {
                        source.text_sequence.extend_from_slice(&pending[skip..used]);
                    } else {
                        if !source.text_sequence.is_empty() {
                            self.text_log.hex_marker(b"FRG", &[&source.text_sequence]);
                            source.text_sequence.clear();
                            source.decoded_sequence.clear();
                        }
                        source.text_sequence_split = source.escape != 0;
                        source.started = true;
                        if recording && skip < used {
                            let name = if skip == 0 && value.is_none() { b"BAD" } else { b"FRG" };
                            self.text_log.hex_marker(name, &[&pending[skip..used]]);
                        }
                    }
                    // Keep the parser in step even when an entire unit was paused.
                    if !recording {
                        if let Some(c) = value { self.apply(source, c, self.recording_interval)?; }
                    }
                } else {
                    self.emit(source, value.unwrap(), self.recording_interval)?;
                }
                source.text_accounted_bytes -= skip;
                source.pending.copy_within(used..source.pending_count, 0);
                source.pending_count -= used;
            }
        }
        if eof {
            Self::interrupt_text_source(source, &mut self.text_log, recording);
            source.pending_count = 0;
            source.text_accounted_bytes = 0;
        }
        Ok(())
    }
    fn capture_terminal(&mut self, submit: bool) {
        self.capture_terminal_rows(submit, 0..self.screen.len(), false);
        self.terminal_pending_bound = 0;
        self.terminal_threshold_deferred = false;
    }

    fn check_terminal_threshold(&mut self, added_width: usize) {
        self.terminal_threshold_checked = true;
        self.terminal_threshold_deferred = false;
        self.terminal_pending_bound = self.terminal_pending_bound.saturating_add(added_width as u64);
        let archived = self.history.len();
        let mut threshold_end = 0;
        if self.terminal_threshold != 0 && self.terminal_pending_bound > self.terminal_threshold {
            // Evaluate after the update, while all surviving cells still count.
            let (outside, outside_items) = self.history.terminal_pending();
            let inside: u64 = self.screen.iter().map(|row| row.terminal_pending().0).sum();
            self.terminal_pending_bound = outside + inside;
            if self.terminal_pending_bound > self.terminal_threshold {
                threshold_end = if outside_items != 0 { archived } else { archived + self.screen.len() };
                self.terminal_pending_bound = if outside_items != 0 { inside } else { 0 };
                self.terminal_threshold_deferred = self.terminal_pending_bound > self.terminal_threshold;
            }
        }

        let mut first_line = None;
        let (history_rows, screen_rows, mut spacing) = match self.terminal_retirement.take() {
            Some(TerminalRetirement { remainder: RetirementRemainder::RetainedPrefix(end), spacing }) => {
                let end = end.max(threshold_end);
                (end.min(archived), 0..end.saturating_sub(archived), spacing)
            }
            Some(TerminalRetirement { remainder: RetirementRemainder::BelowMargin { bottom, wrap_line, wrap_spacing, first_suffix_line }, mut spacing }) => {
                if threshold_end > archived {
                    // Insert the newly selected write in content order. The
                    // old suffix keeps its pre-retirement line and spacing.
                    spacing = wrap_spacing;
                    Self::collect_terminal_columns(&mut self.screen[bottom], wrap_line, &mut self.terminal_log,
                        &mut self.terminal_last_line, &mut spacing, false, true, false, 0..usize::MAX);
                }
                first_line = first_suffix_line;
                (0, bottom + 1..self.screen.len(), spacing)
            }
            None if threshold_end == 0 => return,
            None => (archived, 0..threshold_end - archived, TerminalSpacing::default()),
        };
        if self.terminal_threshold_deferred && !screen_rows.is_empty() {
            self.terminal_pending_bound = self.screen.iter().skip(screen_rows.end).map(|row| row.terminal_pending().0).sum();
            self.terminal_threshold_deferred = self.terminal_pending_bound > self.terminal_threshold;
        }
        let end_of_scope = if screen_rows.is_empty() { history_rows } else { archived + screen_rows.end };
        self.collect_terminal_rows(true, history_rows, screen_rows, false, &mut spacing, first_line);
        self.finish_selected_tab(end_of_scope, &mut spacing, false);
    }

    fn capture_terminal_rows(&mut self, submit: bool, screen_rows: Range<usize>, retiring: bool) {
        let mut spacing = TerminalSpacing::default();
        let end = self.history.len() + screen_rows.end;
        self.collect_terminal_rows(submit, self.history.len(), screen_rows, retiring, &mut spacing, None);
        self.finish_selected_tab(end, &mut spacing, retiring);
    }

    fn terminal_screen_line(&self, row: usize) -> i64 {
        let mut head = row;
        while head > 0 && self.screen[head - 1].soft { head -= 1; }
        let first = &self.screen[head];
        if head != 0 || self.parked.is_some() { first.id }
        else if self.history.is_empty() { first.logical.id }
        else { self.history.terminal_continuation().unwrap_or(first.id) }
    }

    fn collect_terminal_rows(&mut self, submit: bool, history_rows: usize, screen_rows: Range<usize>, retiring: bool,
        spacing: &mut TerminalSpacing, first_line: Option<i64>) {
        let alternate = self.parked.is_some();
        let spacing_continues = spacing.line.is_some();
        if !alternate {
            let buffer = &mut self.terminal_log;
            let last = &mut self.terminal_last_line;
            self.history.edit_terminal_pending(history_rows, spacing_continues, |row, line| {
                Self::collect_terminal_row(row, line, buffer, last, spacing, alternate, submit, retiring)
            });
        }
        if !screen_rows.is_empty() {
            // Insertions and margin scrolls can split a logical line between
            // snapshots. Use the current soft wraps, including the history edge.
            let first_line = first_line.unwrap_or_else(|| self.terminal_screen_line(screen_rows.start));
            if retiring && screen_rows.start != 0 && !alternate {
                // A margin can retire a middle fragment with other pending rows
                // still in history. Finish each selected interval in content order.
                self.finish_selected_tab(history_rows, spacing, retiring);
                if spacing.line == Some(first_line) && self.screen.range(..screen_rows.start).all(|row| row.soft) {
                    for row in self.screen.range(..screen_rows.start) {
                        let end = row.recording_end(true);
                        let glyphs = row.cells.iter().take(end).filter(|cell| cell.width != 0).count();
                        let tabs: usize = row.tabs.iter().map(|tab| usize::from(tab.end - tab.start)).sum();
                        spacing.gap += end - glyphs - tabs;
                    }
                }
                self.collect_tab_before_margin(self.history.len() + screen_rows.start, first_line, spacing);
            }
            let mut continuation = Some(first_line);
            for row in self.screen.range_mut(screen_rows) {
                let line = continuation.unwrap_or(row.id);
                Self::collect_terminal_row(row, line, &mut self.terminal_log, &mut self.terminal_last_line,
                    spacing, alternate, submit, retiring);
                continuation = row.soft.then_some(line);
            }
        }
    }

    // Validate every remaining column before consuming any part outside the
    // selected rows. An erased column leaves the unselected fragments pending.
    fn intact_tab_suffix_end(&self, mut next: usize, origin: u64, mut offset: u16) -> Option<usize> {
        while next < self.history.len() + self.screen.len() {
            let row = self.normal_row(next);
            let tab = row.tabs.first()?;
            if tab.origin != origin || tab.offset != offset || tab.start != 0 || tab.terminal_flags & CellView::UNWRITTEN == 0 {
                return None;
            }
            offset += tab.end;
            next += 1;
            if offset == tab.width { return Some(next); }
            if !row.soft || usize::from(tab.end) != self.columns { break; }
        }
        None
    }

    fn collect_tab_fragment(&mut self, index: usize, tab: TabSpan, line: i64, spacing: &mut TerminalSpacing, retiring: bool) {
        let buffer = &mut self.terminal_log;
        let last = &mut self.terminal_last_line;
        let mut collect = |row: &mut Row| Self::collect_terminal_columns(row, line, buffer, last, spacing, false, true, retiring,
            usize::from(tab.start)..usize::from(tab.end));
        let archived = self.history.len();
        if index < archived { self.history.edit(index, collect); }
        else { collect(&mut self.screen[index - archived]); }
    }

    fn finish_selected_tab(&mut self, next: usize, spacing: &mut TerminalSpacing, retiring: bool) {
        self.collect_intact_tab_suffix(next, spacing, retiring);
        self.terminal_log.finish_terminal_tab();
    }

    fn collect_intact_tab_suffix(&mut self, next: usize, spacing: &mut TerminalSpacing, retiring: bool) {
        if let (Some(tab), Some(line), 0) = (self.terminal_log.pending_terminal_tab, spacing.line, spacing.gap) {
            if let Some(end) = self.intact_tab_suffix_end(next, tab.origin, tab.columns) {
                for index in next..end {
                    self.collect_tab_fragment(index, self.normal_row(index).tabs[0], line, spacing, retiring);
                }
                // The post-scroll scope decision counts even the surviving cells
                // of a TAB already emitted by this retirement.
                self.retirement_capture |= retiring;
            }
        }
    }

    fn collect_tab_before_margin(&mut self, start: usize, line: i64, spacing: &mut TerminalSpacing) {
        let first = match self.normal_row(start).tabs.first() {
            Some(tab) if tab.offset != 0 && tab.start == 0 => *tab,
            _ => return,
        };
        if self.intact_tab_suffix_end(start, first.origin, first.offset).is_none() { return; }
        let mut head = start;
        let mut offset = first.offset;
        while offset != 0 {
            if head == 0 { return; }
            head -= 1;
            let row = self.normal_row(head);
            let tab = match row.tabs.last() { Some(tab) => tab, None => return };
            if !row.soft || usize::from(tab.end) != self.columns || tab.origin != first.origin ||
                tab.terminal_flags & CellView::UNWRITTEN == 0 || tab.offset + (tab.end - tab.start) != offset {
                return;
            }
            offset = tab.offset;
        }
        for index in head..start {
            self.collect_tab_fragment(index, *self.normal_row(index).tabs.last().unwrap(), line, spacing, true);
        }
    }

    fn collect_terminal_row(row: &mut Row, line: i64, buffer: &mut RecordingBuffer, last_line: &mut Option<i64>,
        spacing: &mut TerminalSpacing, alternate: bool, submit: bool, retiring: bool) {
        Self::collect_terminal_columns(row, line, buffer, last_line, spacing, alternate, submit, retiring, 0..usize::MAX);
        if !row.soft { *spacing = TerminalSpacing::default(); }
    }

    fn collect_terminal_columns(row: &mut Row, line: i64, buffer: &mut RecordingBuffer, last_line: &mut Option<i64>,
        spacing: &mut TerminalSpacing, alternate: bool, submit: bool, retiring: bool, columns: Range<usize>) {
        #[cfg(test)]
        recording_work::visit(&recording_work::CAPTURE);
        if spacing.line != Some(line) { *spacing = TerminalSpacing::default(); }
        let mut tab_index = row.tabs.partition_point(|tab| usize::from(tab.end) <= columns.start);
        let mut mark_index = row.format_views().partition_point(|mark| (mark.column as usize) < columns.start);
        let extent = row.recording_end(row.soft);
        let end = extent.max(row.format_views().last().map_or(0, |mark| mark.column as usize + 1)).min(columns.end);
        let start_body = |buffer: &mut RecordingBuffer, last: &mut Option<i64>, line: i64, gap: &mut usize| {
            if last.map_or(false, |prior| prior != line) { buffer.append(b"\r\0\n\0"); }
            *last = Some(line);
            for _ in 0..*gap { buffer.append(b" \0"); }
            *gap = 0;
        };
        let mut column = columns.start;
        while column < end {
            let at = column;
            column += 1;
            let tab = row.tabs.get(tab_index).copied().filter(|tab| usize::from(tab.start) <= at);
            while row.format_views().get(mark_index).map_or(false, |mark| mark.column as usize <= at) {
                if alternate || row.format_flags(mark_index) & UNWRITTEN_FORMAT != 0 {
                    if let Some(flags) = row.formats.as_mut().and_then(|marks| marks.flags.get_mut(mark_index)) {
                        *flags &= !UNWRITTEN_FORMAT;
                        if retiring { *flags |= RETIRING_FORMAT; }
                    }
                    if submit {
                        start_body(buffer, last_line, line, &mut spacing.gap);
                        buffer.terminal_mark(tab, at);
                        spacing.line = Some(line);
                    }
                }
                mark_index += 1;
            }
            let cell = row.cells.get(at).copied();
            let disposition = if retiring { CellView::RETIREMENT_CAPTURE } else { 0 };
            if let Some(tab) = tab {
                column = usize::from(tab.end);
                if let Some(mark) = row.format_views().get(mark_index) { column = column.min(mark.column as usize); }
                if column == usize::from(tab.end) {
                    if alternate || tab.terminal_flags & CellView::UNWRITTEN != 0 { row.tabs[tab_index].terminal_flags = disposition; }
                    tab_index += 1;
                }
                if !alternate && tab.terminal_flags & CellView::UNWRITTEN == 0 { continue; }
            } else if let Some(cell) = cell.filter(|c| c.width > 0) {
                if !alternate && cell.glyph_flags & CellView::UNWRITTEN == 0 { continue; }
                row.cells[at].glyph_flags = cell.glyph_flags & !CellView::UNWRITTEN | disposition;
            } else {
                if at < extent && spacing.line.is_some() && cell.map_or(true, |c| c.width == 0) { spacing.gap += 1; }
                continue;
            }
            if !submit { continue; }
            start_body(buffer, last_line, line, &mut spacing.gap);
            spacing.line = Some(line);
            if let Some(tab) = tab {
                let offset = tab.offset + (at as u16 - tab.start);
                buffer.terminal_tab(TabSpan { start: at as u16, end: column as u16, offset, ..tab });
            } else if let Some(cell) = cell {
                for unit in row.text(cell) { buffer.append(&unit.to_le_bytes()); }
            }
        }
    }

    fn before_terminal_displacement(&mut self, displaced: Range<usize>, archives_rows: bool, wrapping_margin: Option<usize>) {
        let has_unwritten = |row: &Row| row.cells.iter().any(|cell| cell.glyph_flags & CellView::UNWRITTEN != 0)
            || row.tabs.iter().any(|tab| tab.terminal_flags & CellView::UNWRITTEN != 0)
            || row.formats.as_ref().map_or(false, |marks| marks.flags.iter().any(|flags| flags & UNWRITTEN_FORMAT != 0));
        if !displaced.clone().any(|i| has_unwritten(self.normal_row(i))) { return; }
        let archived = self.history.len();
        let has_outside = self.history.terminal_pending().1 != 0;
        if archives_rows && self.terminal_threshold != 0 {
            // Both scopes are prefixes of retained content. Consume only the
            // expiring prefix here. A gap or part of a TAB may reach into
            // either scope after the scroll, even across the history edge.
            let selected_end = if has_outside { archived.max(displaced.end) } else { archived + self.screen.len() };
            let mut spacing = TerminalSpacing::default();
            self.collect_terminal_rows(true, displaced.end.min(archived), 0..displaced.end.saturating_sub(archived), false, &mut spacing, None);
            self.collect_intact_tab_suffix(displaced.end, &mut spacing, true);
            self.terminal_retirement = Some(TerminalRetirement { remainder: RetirementRemainder::RetainedPrefix(selected_end - displaced.end), spacing });
            return;
        }
        if let Some(bottom) = wrapping_margin.filter(|_| !has_outside && self.terminal_threshold != 0) {
            // The glyph that caused this wrap will be written above the
            // unaffected rows below the margin. Serialize those rows last.
            let mut spacing = TerminalSpacing::default();
            let wrap_line = self.terminal_screen_line(bottom);
            let first_suffix_line = self.screen.get(bottom + 1).map(|row| if self.screen[bottom].soft { wrap_line } else { row.id });
            self.collect_terminal_rows(true, archived, 0..bottom, true, &mut spacing, None);
            let row = &mut self.screen[bottom];
            Self::collect_terminal_columns(row, wrap_line, &mut self.terminal_log, &mut self.terminal_last_line,
                &mut spacing, false, true, true, 0..usize::MAX);
            // Only the post-update selection can join the new glyph at the
            // wrap position. Keep the pre-scroll suffix's original boundary.
            let content_end = row.recording_end(false);
            let old_end = if row.soft { content_end.max(usize::from(row.wrapped_columns)) } else { content_end };
            let new_end = content_end.max(self.column);
            let wrap_spacing = TerminalSpacing { line: spacing.line,
                gap: spacing.gap.saturating_sub(old_end.saturating_sub(new_end)) + new_end.saturating_sub(old_end) };
            if !row.soft { spacing = TerminalSpacing::default(); }
            self.collect_intact_tab_suffix(archived + bottom + 1, &mut spacing, true);
            self.retirement_capture = true;
            self.terminal_retirement = Some(TerminalRetirement { remainder: RetirementRemainder::BelowMargin { bottom, wrap_line, wrap_spacing, first_suffix_line }, spacing });
            return;
        }
        let selected = if has_outside {
            displaced.start.saturating_sub(archived)..displaced.end.saturating_sub(archived)
        } else {
            0..self.screen.len()
        };
        // Keep surviving cells in the post-update location/count test for this
        // operation, while excluding their already submitted bytes from its output.
        self.capture_terminal_rows(true, selected, true);
        self.retirement_capture = true;
    }

    fn text_scalar(&mut self, scalar: u32) {
        self.text_log.scalar(scalar);
        self.position.append(scalar, &self.unicode, self.ambiguous);
    }

    fn flush_normal_text(&mut self) {
        self.accept_equivalent_tab_edits();
        self.settle_interrupted_cluster_redraw();
        self.retiring_prefix = RetiringPrefix::default();
        let mut first = 0;
        let mut pending_split = false;
        let total = self.history.len() + self.screen.len();
        for index in 0..total {
            let row = self.normal_row(index);
            pending_split |= row.state & ROW_PENDING_RECORDING_SPLIT != 0;
            if !row.recording_continues() || index + 1 == total {
                self.submit_text_line(first, index + 1, false);
                if pending_split {
                    let mut fragment_start = first;
                    for boundary in first..index + 1 {
                        let row = self.normal_row(boundary);
                        if !row.has_pending_recording_split() { continue; }
                        // A detached empty row stops keeping the gap on its
                        // preceding wrap in the submitted text.
                        if !row.has_text_content() && row.wrapped_columns != 0 {
                            self.trim_preceding_recorded_gap(fragment_start..boundary);
                        }
                        fragment_start = boundary + 1;
                    }
                    self.finish_pending_recording_splits(first..index + 1);
                }
                pending_split = false;
                first = index + 1;
            }
        }
    }

    fn finish_pending_recording_splits(&mut self, rows: Range<usize>) {
        for index in rows {
            if self.normal_row(index).state & (ROW_PENDING_RECORDING_SPLIT | ROW_INSERTED_RECORDING_ROW
                | ROW_SPLIT_REVISION_SOURCE) != 0
            {
                self.edit_recording_row(index, Row::finish_pending_recording_split);
            }
        }
    }

    fn settle_visible_split_restorations(&mut self, rows: usize) {
        // Reflow can put edits on separate physical rows. Release each
        // restored source before settling the logical split clears its edits.
        for index in 0..rows {
            let row = &self.screen[index];
            if row.state & ROW_SPLIT_REVISION_SOURCE != 0 && (self.cluster_redraw.is_none() || row.id != self.cluster_row) {
                self.settle_inherited_scroll_revisions(self.history.len() + index);
            }
        }
        // Settlement may clear the edit metadata of another row in the
        // same line. Defer that while its grapheme can still be extended.
        let pending_line = self.cluster_redraw.as_ref().and_then(|_| {
            self.screen.iter().position(|row| row.id == self.cluster_row && row.state & ROW_SPLIT_REVISION_SOURCE != 0)
        }).map(|index| self.screen_text_line_bounds(index));
        for index in 0..rows {
            let row = &self.screen[index];
            if row.state & ROW_SPLIT_REVISION_SOURCE != 0
                && !pending_line.as_ref().map_or(false, |line| line.contains(&index))
                && (self.cluster_redraw.is_none() || row.id != self.cluster_row)
            {
                let absolute = self.history.len() + index;
                if !self.settle_restored_split_at_archive_edge(absolute) {
                    self.settle_restored_recording_splits(absolute);
                }
            }
        }
    }

    fn settle_interrupted_cluster_redraw(&mut self) {
        if self.cluster_redraw.take().is_none() { return; }
        if let Some(anchor) = self.reflow_cluster() {
            if anchor.row < self.history.len() {
                self.settle_restored_split_at_archive_edge(anchor.row);
            } else {
                self.settle_restored_recording_splits(anchor.row);
            }
        }
    }

    fn settle_restored_split_at_archive_edge(&mut self, index: usize) -> bool {
        let archived = self.history.len();
        // Height reduction can archive part or all of the split. Settle
        // the completed grapheme against its own retained recording line.
        if index > archived {
            return false;
        }
        let row = self.normal_row(index);
        if !row.submitted.as_ref().map_or(false, |prior| prior.check_restoration)
            || !row.split_edits().iter().any(|edit| row.split_edit_restored(edit))
        { return false; }
        self.settle_inherited_scroll_revisions(index);
        let row = self.normal_row(index);
        if row.split_edits().iter().any(|edit| !row.split_edit_restored(edit)) {
            return self.settle_owned_split_edit(index, Row::fully_submitted);
        }
        let first = if index < archived {
            self.history.line_start(index)
        } else {
            self.history.open_line_start().unwrap_or(index)
        };
        let mut start = self.history.next_revision_row(first)
            .filter(|&revision| revision < index)
            .unwrap_or(index);
        let mut fragment = first;
        while let Some(boundary) = self.history.pending_split_before(fragment) {
            // A restored lower source can be separated from its upper
            // neighbour by an inserted gap that is already in history.
            if index >= archived || boundary + 1 != fragment || !self.history[boundary].is_inserted_recording_row() {
                return false;
            }
            let preceding = match (0..boundary).rev().find(|&i| !self.history[i].is_inserted_recording_row()) {
                Some(preceding) if self.history[preceding].has_pending_recording_split() => preceding,
                _ => return false,
            };
            fragment = self.history.line_start(preceding);
            start = self.history.next_revision_row(fragment)
                .filter(|&revision| revision < preceding)
                .unwrap_or(preceding);
        }
        let end = index + RecordingLine::through_end(index..archived + self.screen.len(), |i| {
            self.normal_row(*i).recording_continues()
        }).count();
        if !(start..end).any(|i| self.normal_row(i).is_inserted_recording_row())
            || (start..end).any(|i| self.normal_row(i).has_detached_end())
        { return false; }
        if (start..end).any(|i| i != index && self.normal_row(i).has_pending_split_edit()) {
            return self.settle_owned_split_edit(index, Row::fully_submitted);
        }
        self.edit_retained_row(index, Row::settle_restored_submission);
        self.finish_pending_recording_splits(start..end);
        true
    }

    fn settle_inherited_scroll_revisions(&mut self, index: usize) {
        let source = self.normal_row(index);
        let edits = source.split_edits();
        if !edits.iter().any(|edit| source.split_edit_restored(edit)) { return; }
        let restored = edits.iter().all(|edit| source.split_edit_restored(edit));
        let source_id = source.id;
        // Height-only resize also settles restored edits. Check retained
        // endpoints without allocating scratch storage.
        let releases = |source: &Row, dependent: i64| {
            if restored { return true; }
            if dependent == 0 { return false; }
            let mut matching = source.split_edits().iter()
                .filter(|edit| edit.first_row == dependent || edit.last_row == dependent);
            matching.next().map_or(false, |first| source.split_edit_restored(first)
                && matching.all(|edit| source.split_edit_restored(edit)))
        };
        let mut start = 0;
        while let Some(row) = self.history.next_inherited_revision_row(source_id, start) {
            if releases(self.normal_row(index), self.history[row].id) {
                self.history.release_inherited_revision(row, source_id);
            }
            start = row + 1;
        }
        for row in 0..self.screen.len() {
            let dependent = &self.screen[row];
            if dependent.inherited_scroll_revisions().contains(&source_id)
                && releases(self.normal_row(index), dependent.id)
            {
                self.screen[row].release_inherited_revision(source_id);
            }
        }
    }

    fn settle_restored_recording_splits(&mut self, index: usize) {
        let archived = self.history.len();
        let row_index = match index.checked_sub(archived) { Some(index) => index, None => return };
        if !self.screen[row_index].submitted.as_ref().map_or(false, |prior| prior.check_restoration) { return; }
        self.settle_inherited_scroll_revisions(index);
        // A restored edit can still be carrying a different active edit.
        // Keep the split comparisons until that owner is settled.
        if !self.screen[row_index].inherited_scroll_revisions().is_empty() { return; }
        let archived_boundary = self.history.pending_split_before(archived);
        let archived_split = archived_boundary.is_some();
        if self.screen[row_index].state & ROW_SPLIT_REVISION_SOURCE == 0
            && self.screen_text_line_bounds(row_index).start == 0
        {
            // A visible local undo cannot cancel an edit inherited across
            // a split whose source is still in scrollback.
            // The archive indexes both recording ends and edited rows.
            // The source may be on an earlier wrap, before an inserted gap.
            let first = self.history.open_split_recording_start();
            let mut revised = self.history.next_revision_row(first);
            while let Some(source) = revised {
                if self.history[source].has_pending_split_edit() { return; }
                revised = self.history.next_revision_row(source + 1);
            }
        }
        if !archived_split && !self.screen.iter().any(Row::has_pending_recording_split) {
            // Complete a local undo before a later edit can split the line,
            // including when both arrive in the same receive operation.
            self.screen[row_index].settle_restored_submission();
            return;
        }
        self.screen[row_index].settle_restored_submission();
        let matches_fragment = |row: &Row| row.fully_submitted()
            || row.shifted_submission.is_some() && row.submitted.as_ref().map_or(false, |prior| {
                let comparison = prior.compare(row.items(row.recording_end(false)));
                !comparison.pending && !comparison.revised && !comparison.tab_shapes_changed
            });
        let restores_source = |row: &Row| matches_fragment(row) || !row.split_edits().is_empty()
            && row.split_edits().iter().all(|edit| row.split_edit_restored(edit));
        let screen = self.screen_text_line_bounds(row_index);
        let owns_split_revision = self.screen[row_index].state & ROW_SPLIT_REVISION_SOURCE != 0;
        if owns_split_revision && self.screen[row_index].split_edits().iter()
            .any(|edit| edit.first_row != 0 && self.screen[row_index].split_edit_restored(edit))
            && self.settle_owned_split_edit(index, matches_fragment)
        {
            return;
        }
        if !restores_source(&self.screen[row_index]) { return; }
        let source_start = if owns_split_revision {
            (screen.start..row_index).rev().find(|&i| self.screen[i].state & ROW_RECORDING_BREAK != 0)
                .map_or(screen.start, |i| i + 1)
        } else { screen.start };
        let source_end = if owns_split_revision {
            (row_index..screen.end).find(|&i| self.screen[i].state & ROW_RECORDING_BREAK != 0)
                .map_or(screen.end, |i| i + 1)
        } else { screen.end };
        let active_source = |row: &Row| row.state & ROW_SPLIT_REVISION_SOURCE != 0 && !restores_source(row);
        if self.screen.range(source_start..source_end).any(active_source) {
            // Restoring a later edit does not cancel the revision inherited from an earlier split.
            return;
        }
        if !owns_split_revision && screen.start == 0 && self.history.back().map_or(false, Row::recording_continues)
            && self.screen.range(screen.clone()).any(|row| !row.is_inserted_recording_row()
                && row.may_revise_submitted_text() && !matches_fragment(row))
        {
            // An outstanding visible edit makes an archived comparison unnecessary here.
            return;
        }
        if !(self.screen.range(screen.clone()).any(Row::has_pending_recording_split) || screen.start == 0 && archived_split)
            || !owns_split_revision && screen.start == 0 && self.history.open_line_start()
                .and_then(|first| self.history.next_revision_row(first)).is_some()
        { return; }
        let (first, end) = self.text_line_bounds(index);
        if (first..end).any(|i| self.normal_row(i).is_inserted_recording_row()) {
            if owns_split_revision && !(first..end).any(|i| self.normal_row(i).has_detached_end()) {
                // A later split can have an edit of its own. Keep its wrapped
                // fragments due when removing the original split's links.
                let next_source = (source_end..screen.end).find(|&i| active_source(&self.screen[i]));
                let stop = next_source.and_then(|next| {
                    (source_end..next).rev().find(|&i| self.screen[i].state & ROW_RECORDING_BREAK != 0)
                        .map(|i| i + 1 + archived)
                }).unwrap_or(end);
                self.finish_pending_recording_splits(first..stop);
                return;
            }
            if (first..end).all(|i| {
                let row = self.normal_row(i);
                row.is_inserted_recording_row() || matches_fragment(row)
            }) {
                self.finish_pending_recording_splits(first..end);
                return;
            }
            // A matching fragment can detach from an independent later edit.
            let start = (first..index).rev().find(|&i| self.normal_row(i).state & ROW_RECORDING_BREAK != 0).map_or(first, |i| i + 1);
            let stop = (index..end).find(|&i| self.normal_row(i).state & ROW_RECORDING_BREAK != 0).map_or(end, |i| i + 1);
            if (start..stop).all(|i| matches_fragment(self.normal_row(i))) {
                self.finish_pending_recording_splits(start.saturating_sub(usize::from(start > first))..stop);
                return;
            }
        }
        if self.screen.range(screen).any(|row| !row.is_inserted_recording_row()
            && row.may_revise_submitted_text() && !matches_fragment(row)) { return; }
        let line = self.inspect_recording_line(first..end);
        if !line.revised && !line.tab_shapes_changed {
            self.restore_text_prefix(first, end, &line);
            self.finish_pending_recording_splits(first..end);
        }
    }

    fn settle_owned_split_edit(&mut self, index: usize, matches_fragment: impl Fn(&Row) -> bool) -> bool {
        let (first, end) = self.text_line_bounds(index);
        if (first..end).any(|i| self.normal_row(i).has_detached_end())
        {
            return false;
        }
        let source = self.normal_row(index);
        let restored_source = source.split_edits().iter().all(|edit| source.split_edit_restored(edit));
        // A restored endpoint still inherits a surviving edit in the
        // same revision when a scroll has moved the original split.
        if restored_source
            && (first..index).any(|position| {
                let row = self.normal_row(position);
                row.split_edits().iter().any(|edit| !row.split_edit_restored(edit)
                    && source.split_edits().iter().any(|restored| {
                        (restored.first_row, restored.last_row) == (edit.first_row, edit.last_row)
                    }))
            })
        {
            return true;
        }
        let mut surviving = Vec::new();
        for position in first..end {
            let row = self.normal_row(position);
            if row.state & ROW_SPLIT_REVISION_SOURCE == 0 || matches_fragment(row) { continue; }
            let edits = row.split_edits();
            if edits.is_empty() {
                if row.inherited_scroll_revisions().is_empty() { return false; }
                continue;
            }
            for edit in edits.iter().filter(|edit| !row.split_edit_restored(edit)) {
                let start = (first..=position).rev().find(|&i| self.normal_row(i).id == edit.first_row)
                    .or_else(|| (edit.first_row != 0 && (row.has_pending_recording_split() || row.shortened_submission()
                        || edit.last_row == row.id
                            && edits.iter().any(|other| row.split_edit_restored(other)))).then_some(position));
                let last = (position..end).find(|&i| self.normal_row(i).id == edit.last_row)
                    .or_else(|| {
                        let restores_endpoint = restored_source && source.split_edits().iter().any(|edit| {
                            edit.first_row == source.id || index > position && edit.last_row == source.id
                        });
                        if edit.last_row == 0 || restores_endpoint && row.wholly_replaces_split_body() { return None; }
                        if row.split_recording.as_ref().map_or(false, |split| split.split_after_scroll) {
                            return Some((position..end).find(|&i| self.normal_row(i).state & ROW_RECORDING_BREAK != 0)
                                .unwrap_or(end - 1));
                        }
                        if row.soft {
                            let tail = (position..end).find(|&i| {
                                let row = self.normal_row(i);
                                row.state & ROW_RECORDING_BREAK != 0 || !row.soft
                            }).unwrap_or(end - 1);
                            if tail == index || row.shortened_submission() && tail < index
                                && self.normal_row(tail).split_recording.as_ref().map_or(false, |split| split.split_after_scroll)
                            {
                                return Some(tail);
                            }
                        }
                        None
                    });
                match start.zip(last) {
                    Some((start, last)) => surviving.push(start..last),
                    None => return false,
                }
            }
        }
        for position in first..end {
            let row = self.normal_row(position);
            let closes_link = row.has_pending_recording_split() && !surviving.iter().any(|span| span.contains(&position));
            let edits = row.split_edits();
            let restored_edit = !edits.is_empty() && (matches_fragment(row) || edits.iter().any(|edit| row.split_edit_restored(edit)));
            if closes_link || restored_edit {
                self.edit_recording_row(position, |row| {
                    if closes_link { row.finish_recording_split_link(); }
                    if restored_edit {
                        let mut edits = std::mem::take(&mut row.split_recording.as_mut().unwrap().edits);
                        if !matches_fragment(row) { edits.retain(|edit| !row.split_edit_restored(edit)); }
                        if edits.is_empty() { row.state &= !ROW_SPLIT_REVISION_SOURCE; }
                        else { row.split_recording.as_mut().unwrap().edits = edits; }
                    }
                });
            }
        }
        true
    }

    fn flush_alternate_cr(&mut self) {
        if self.alternate_cr.take().is_some() {
            self.text_scalar(10);
        }
    }

    fn recording_alternate(&self) -> bool {
        self.record_unit && self.parked.is_some() && self.logging.unwrap_or(0) & 2 != 0
    }

    fn ordinary_text(&mut self, c: u32) {
        const PREFIX: &[u8] = b"!![[";
        let mut pending = &PREFIX[..self.text_prefix_len];
        while !pending.is_empty() && !(PREFIX.starts_with(pending) && c == u32::from(PREFIX[pending.len()])) {
            self.text_log.append(&pending[..1]);
            pending = &pending[1..];
        }
        if c == u32::from(PREFIX[pending.len()]) {
            self.text_prefix_len = pending.len() + 1;
            if self.text_prefix_len == PREFIX.len() {
                self.text_log.append(b"!![[!![[]]!!");
                self.text_prefix_len = 0;
            }
        } else {
            self.text_log.scalar(c);
            self.text_prefix_len = 0;
        }
    }

    fn release_text_prefix(&mut self) {
        self.text_log.append(&b"!![["[..self.text_prefix_len]);
        self.text_prefix_len = 0;
    }

    fn finish_text_prefix(&mut self) {
        if self.text_prefix_len != 0 {
            self.text_log.hex_marker(b"FRG", &[&b"!![["[..self.text_prefix_len]]);
            self.text_prefix_len = 0;
        }
    }

    fn interrupt_text_sequences(&mut self, keep: Option<usize>, submit: bool) {
        if submit && keep.is_some() && self.sources.iter().enumerate().any(|(i, source)| {
            keep != Some(i) && (!source.text_sequence.is_empty() || source.text_accounted_bytes < source.pending_count)
        }) {
            self.release_text_prefix();
        }
        for (index, source) in self.sources.iter_mut().enumerate() {
            if keep == Some(index) { continue; }
            Self::interrupt_text_source(source, &mut self.text_log, submit);
        }
    }

    fn interrupt_text_source(source: &mut Source, log: &mut RecordingBuffer, submit: bool) {
        let pending = &source.pending[source.text_accounted_bytes..source.pending_count];
        if submit && (!source.text_sequence.is_empty() || !pending.is_empty()) {
            log.hex_marker(b"FRG", &[&source.text_sequence, pending]);
        }
        source.text_sequence.clear();
        source.decoded_sequence.clear();
        source.text_sequence_split = source.escape != 0;
        source.text_accounted_bytes = source.pending_count;
    }

    fn apply(&mut self, source: &mut Source, c: u32, interval: u32) -> Result<(), i32> {
        self.apply_scalar(source, c, interval, None)
    }

    fn clear_terminal_retirement_flags(&mut self) {
        if self.retirement_capture {
            let clear = |row: &mut Row| {
                for cell in &mut row.cells { cell.glyph_flags &= !CellView::RETIREMENT_CAPTURE; }
                for tab in &mut row.tabs { tab.terminal_flags &= !CellView::RETIREMENT_CAPTURE; }
                if let Some(marks) = &mut row.formats {
                    for flags in &mut marks.flags { *flags &= !RETIRING_FORMAT; }
                }
            };
            self.history.edit_terminal_pending(self.history.len(), false, |row, _| clear(row));
            self.screen.iter_mut().for_each(clear);
            self.retirement_capture = false;
        }
    }

    fn apply_scalar(&mut self, source: &mut Source, c: u32, interval: u32, original: Option<&[u8]>) -> Result<(), i32> {
        if self.observe && self.active_source < 2 {
            let visible = source.escape == 0
                || source.escape != 3 && source.escape != 4 && matches!(c, 9 | 10 | 13);
            self.observations.push(ReceiveObservation {
                scalar: c,
                flags: self.active_source as u32 | ((visible as u32) << 1),
            });
        }
        if is_control(c) {
            source.last_was_graphic = false;
        }
        let crlf = source.previous_cr && source.previous_interval == interval;
        source.previous_cr = c == 13;
        source.previous_interval = interval;
        self.record_unit = interval == self.recording_interval;
        if c == 27 {
            source.escape_interval = interval;
        }
        let alternate_crlf = self.alternate_cr == Some(self.active_source) && c == 10;
        if !alternate_crlf {
            self.flush_alternate_cr();
        }
        let prior_escape = source.escape;
        let previous_cr = std::mem::take(&mut self.terminal_previous_cr);
        let unit = interpret_scalar(
            c,
            &mut source.escape,
            &mut source.osc,
            &mut source.string_bytes,
            Parameters::Live(&mut source.parameters),
        )?;
        if self.receive_only {
            let eligible = self.record_unit && self.logging.unwrap_or(0) & 2 != 0;
            // ESC inside a string is ambiguous until the next byte distinguishes
            // ST from an independent escape. Assign it to exactly one operation.
            let prior_escape = if prior_escape == 4 && c != 92 {
                let new_escape = source.text_sequence.last() == Some(&27);
                if new_escape { source.text_sequence.pop(); }
                if !source.text_sequence.is_empty() {
                    self.text_log.hex_marker(b"FRG", &[&source.text_sequence]);
                }
                source.text_sequence.clear();
                source.decoded_sequence.clear();
                if new_escape {
                    source.text_sequence.push(27);
                    if original.is_some() { source.decoded_sequence.push(27); }
                }
                source.text_sequence_split = !new_escape;
                1
            } else { prior_escape };
            let in_sequence = prior_escape != 0 || c == 27;
            let interrupted = prior_escape != 0 && (matches!(c, 24 | 26)
                || !matches!(prior_escape, 3 | 4) && (c < 32 || c > 126));
            if interrupted {
                if !source.text_sequence.is_empty() {
                    self.text_log.hex_marker(b"FRG", &[&source.text_sequence]);
                }
                source.text_sequence.clear();
                source.decoded_sequence.clear();
                source.text_sequence_split = source.escape != 0 && c != 27;
            }
            let sequence_byte = in_sequence && (!interrupted || c == 27);
            if sequence_byte {
                if eligible {
                    let mut bytes = [0; 4];
                    let encoded = char::from_u32(c).unwrap().encode_utf8(&mut bytes).as_bytes();
                    source.text_sequence.extend_from_slice(original.unwrap_or(encoded));
                    if original.is_some() && !source.text_sequence_split {
                        source.decoded_sequence.extend_from_slice(encoded);
                    }
                } else {
                    source.text_sequence_split = true;
                }
            }
            match unit {
                Unit::Escape(Escape::Designate(slot, graphics)) => source.charset.designate(slot, graphics),
                Unit::Control if c == 14 || c == 15 => source.charset.invoke(c == 14),
                _ => {}
            }
            if eligible {
                if (!matches!(unit, Unit::Graphic) || (0x80..=0x9f).contains(&c)) && self.text_prefix_len != 0 {
                    self.release_text_prefix();
                }
                match unit {
                    _ if sequence_byte && source.text_sequence_split => {
                        if source.escape == 0 && !source.text_sequence.is_empty() {
                            self.text_log.hex_marker(b"FRG", &[&source.text_sequence]);
                        }
                    }
                    _ if (!matches!(prior_escape, 3 | 4) || interrupted) && (0x80..=0x9f).contains(&c) => {
                        let mut encoded = [0; 4];
                        let bytes = char::from_u32(c).unwrap().encode_utf8(&mut encoded);
                        self.text_log.hex_marker(b"CTL", &[original.unwrap_or(bytes.as_bytes())]);
                    }
                    _ if interrupted && c > 127 => self.ordinary_text(source.charset.graphic(c)),
                    _ if prior_escape == 3 && c == 7 && source.osc || prior_escape == 4 && c == 92 => {
                        let sequence = if original.is_some() { &source.decoded_sequence } else { &source.text_sequence };
                        self.text_log.string_marker(sequence, c == 7);
                    }
                    Unit::Escape(_) => {
                        self.text_log.append(b"!![[ESC:");
                        self.text_log.quoted(std::str::from_utf8(&source.text_sequence[1..]).unwrap());
                        self.text_log.append(b"]]!!");
                    }
                    Unit::Ignored if sequence_byte && source.escape == 0 && matches!(prior_escape, 1 | 5) => {
                        self.text_log.hex_marker(b"UNK", &[&source.text_sequence]);
                    }
                    Unit::Graphic => self.ordinary_text(source.charset.graphic(c)),
                    _ if (!matches!(prior_escape, 3 | 4) || interrupted) && (c < 32 && c != 27 || c == 127) => self.text_log.single_control(c),
                    _ if prior_escape == 2 && (0x40..=0x7e).contains(&c) && source.escape_interval == interval => {
                        self.text_log.csi_marker(&source.parameters, c as u8);
                    }
                    _ => {}
                }
            }
            if source.escape == 0 {
                source.text_sequence.clear();
                source.decoded_sequence.clear();
                source.text_sequence_split = false;
            }
            return Ok(());
        }
        // Writes account for themselves. Only completed placement or erase
        // operations need a before/after comparison of deferred content.
        let capture_row = |(index, row): (usize, &Row)| {
            #[cfg(test)]
            recording_work::visit(&recording_work::LAYOUT);
            (row.soft || row.has_text_content()).then(|| (index, row.id, row.content_revision, row.tab_revision, row.soft))
        };
        // Shifting an empty suffix on the last row of a wrap cannot move text
        // across its incoming wrap. Keep the wider check for moves within the
        // wrapped body and for edits that can settle a previous submission.
        let local_edit = self.terminal_threshold_deferred && unit.edits_row_columns() && self.cluster_redraw.is_none()
            && self.screen.get(self.cursor_row).map_or(false, |row| {
                if row.soft { return false; }
                let previous = self.cursor_row.checked_sub(1).and_then(|i| self.screen.get(i))
                    .or_else(|| self.history.back());
                !previous.map_or(false, |row| row.soft)
                    || matches!(unit, Unit::Csi(Csi::Edit(Edit::ShiftCells { .. })))
                        && !row.submitted.as_ref().map_or(false, |prior| prior.check_restoration)
                        && !row.shift_reaches_body(self.column, row.recording_end(false))
            });
        let local_row = |model: &Self| capture_row((model.cursor_row, &model.screen[model.cursor_row]));
        let local_before = local_edit.then(|| local_row(self));
        let prior = (self.terminal_threshold_deferred && !local_edit && unit.may_edit_terminal_layout(c)).then(|| {
            (self.history.len(), self.screen.iter().enumerate().filter_map(capture_row).collect::<Vec<_>>())
        });
        self.terminal_threshold_checked = false;
        let result = self.apply_display_unit(source, unit, c, previous_cr, crlf, alternate_crlf);
        if !self.terminal_threshold_checked && (self.terminal_retirement.is_some() || self.retirement_capture
            || local_before.map_or(false, |before| before != local_row(self)) || prior.map_or(false, |(history, rows)| {
            history != self.history.len() || rows.into_iter().ne(self.screen.iter().enumerate().filter_map(capture_row))
        })) {
            self.check_terminal_threshold(0);
        }
        self.clear_terminal_retirement_flags();
        result
    }

    fn apply_display_unit(&mut self, source: &mut Source, unit: Unit, c: u32, previous_cr: bool, crlf: bool, alternate_crlf: bool) -> Result<(), i32> {
        // A local erase can affect the cached run only by changing membership
        // of its addressed row. Other edits may settle owners on several rows.
        let check_erased_gap = self.reflowed_gap.is_some() && self.cluster_redraw.is_none()
            && matches!(unit, Unit::Csi(Csi::Edit(Edit::EraseRow(_) | Edit::EraseCells(_))));
        let stationary_tab = matches!(unit, Unit::Control) && c == 9 && self.column + 1 == self.columns && self.record_unit;
        if self.reflowed_gap.is_some() && !check_erased_gap && !stationary_tab && !unit.preserves_recording_gap(c) {
            self.reflowed_gap = None;
        }
        match unit {
            Unit::Ignored => {
                self.keep_redraw_prefix_current();
                return Ok(());
            }
            Unit::Bell => {
                self.bells += 1;
                self.keep_redraw_prefix_current();
                return Ok(());
            }
            Unit::Escape(command) => {
                self.record_unit &= source.escape_interval == self.recording_interval;
                return self.escape(source, command);
            }
            Unit::Csi(Csi::Repeat(count)) => {
                self.record_unit &= source.escape_interval == self.recording_interval;
                let mut spelling = [0; 256];
                let spelling = copy_graphic(&source.last_graphic, &mut spelling);
                if spelling.is_empty() {
                    return Ok(());
                }
                for _ in 0..count {
                    for &scalar in spelling {
                        self.print(source, scalar)?;
                        self.clear_terminal_retirement_flags();
                    }
                }
                return Ok(());
            }
            Unit::Csi(command) => {
                self.record_unit &= source.escape_interval == self.recording_interval;
                let result = self.csi(source, command);
                if check_erased_gap && self.reflowed_gap.as_ref().map_or(false, |(gap, _)| gap.contains(&self.cursor_row))
                    && !self.screen.get(self.cursor_row).map_or(false, Row::is_unedited_inserted_row)
                {
                    self.reflowed_gap = None;
                }
                return result;
            }
            Unit::Control => {}
            Unit::Graphic => return self.print(source, source.charset.graphic(c)),
        }
        if control_clears_archived_cursor(c) {
            self.settle_interrupted_cluster_redraw();
            self.clear_archived_anchors();
        }
        match c {
            13 => {
                self.terminal_previous_cr = self.logging.unwrap_or(0) & 1 != 0 && self.parked.is_none();
                if self.recording_alternate() {
                    self.alternate_cr = Some(self.active_source);
                }
                self.cluster_row = 0;
                self.column = 0;
                self.wrap_pending = false;
                return Ok(());
            }
            8 => {
                self.cluster_row = 0;
                self.column = self.column.saturating_sub(1);
                self.wrap_pending = false;
                return Ok(());
            }
            9 => {
                if self.recording_alternate() {
                    self.text_scalar(c);
                }
                self.cluster_row = 0;
                let next = self.next_tab(self.column);
                if next == self.column {
                    self.wrap_pending = false;
                    return Ok(());
                }
                self.ensure_cursor();
                let index = self.history.len() + self.cursor_row;
                self.exclude_unrecorded_unit(index);
                let revision = self.screen[self.cursor_row].tab_revision;
                let recording = self.logging.unwrap_or(0) & 1 != 0 && self.parked.is_none();
                let wrote_tab = self.screen[self.cursor_row].add_tab(self.column, next, recording);
                if recording && wrote_tab { self.check_terminal_threshold(next - self.column); }
                if !self.record_unit || revision != self.screen[self.cursor_row].tab_revision {
                    self.invalidate_retiring_prefix_at(index);
                }
                self.settle_restored_recording_splits(index);
                self.column = next;
                self.wrap_pending = false;
                return Ok(());
            }
            10 | 11 | 12 => {
                self.settle_interrupted_cluster_redraw();
                if c == 10 && self.logging.unwrap_or(0) & 1 != 0 && self.parked.is_none() {
                    self.capture_terminal(true);
                    if previous_cr { self.terminal_log.append(b"\r\0"); }
                    self.terminal_log.append(b"\n\0");
                    self.terminal_last_line = None;
                }
                let mut split = self.non_submitting_recording_split();
                if submits_text_on_advance(c) && self.record_unit && self.logging.unwrap_or(0) & 2 != 0 {
                    if self.parked.is_some() {
                        if alternate_crlf {
                            self.text_scalar(13);
                        }
                        self.alternate_cr = None;
                        self.text_scalar(10);
                    } else {
                        split = self.record_line_feed(crlf);
                    }
                }
                self.move_down(self.line_feed_returns, split);
                return Ok(());
            }
            14 | 15 => {
                source.charset.invoke(c == 14);
                self.keep_redraw_prefix_current();
                return Ok(());
            }
            _ => {}
        }
        Ok(())
    }
    fn print(&mut self, source: &mut Source, c: u32) -> Result<(), i32> {
        if !source.last_was_graphic {
            source.graphic_breaks = GraphemeState::default();
        }
        if source.graphic_breaks.push(&self.unicode, c) {
            source.last_graphic.clear();
        }
        if source.last_graphic.len() < 256 {
            source.last_graphic.push(c);
        }
        source.last_was_graphic = true;
        if self.recording_alternate() {
            self.text_scalar(c);
        }
        if c == 0xfeff {
            self.settle_interrupted_cluster_redraw();
            self.invalidate_retiring_prefix_at(self.history.len() + self.cursor_row);
            self.clear_archived_anchors();
            self.cluster_row = 0;
            self.cluster_redraw = None;
            self.ensure_cursor();
            self.exclude_unrecorded_unit(self.history.len() + self.cursor_row);
            let row = &mut self.screen[self.cursor_row];
            let column = self.column + self.wrap_pending as usize;
            let preceding = self.wrap_pending || column != 0 && row.soft && column == usize::from(row.wrapped_columns);
            let prefix = self.erased_prefix.filter(|p| p.row == row.id && p.revision == row.revision);
            let leading = self.visible_continuation.filter(|&(id, rev, ..)| (id, rev) == (row.id, row.content_revision));
            let before = row.content_revision;
            let recording = self.logging.unwrap_or(0) & 1 != 0 && self.parked.is_none();
            row.receive_format(column, self.content_stamp, preceding, recording)?;
            if let Some(follower) = &mut self.tab_follower {
                if follower.row_id == row.id && follower.revision == before { follower.revision = row.content_revision; }
            }
            if let Some((id, _, first, character)) = leading {
                self.visible_continuation = Some((id, row.content_revision, first, character));
            }
            if let Some(mut prefix) = prefix {
                prefix.revision = row.revision;
                self.erased_prefix = Some(prefix);
            }
            self.settle_restored_recording_splits(self.history.len() + self.cursor_row);
            if recording { self.check_terminal_threshold(0); }
            return Ok(());
        }
        if self.cluster_row == 0 && self.archived_cluster.is_none() {
            self.cluster_breaks = GraphemeState::default();
        }
        if !self.cluster_breaks.push(&self.unicode, c) {
            if let Some(anchor) = self.archived_cluster {
                self.invalidate_retiring_prefix_at(anchor.row);
                self.exclude_unrecorded_unit(anchor.row);
                if self.cluster.len() == 256 { return Ok(()); }
                self.cluster.push(c);
                return self.extend_archived_cluster(anchor);
            }
            let row = if self.screen.get(self.cursor_row).map_or(false, |row| row.id == self.cluster_row) {
                self.cursor_row
            } else {
                self.screen.iter().position(|row| row.id == self.cluster_row).ok_or(RESOURCE)?
            };
            self.discard_verified_prefix_at(self.history.len() + row);
            if !self.record_unit { self.drop_redraw_prefix(); }
            self.exclude_unrecorded_unit(self.history.len() + row);
            if self.cluster.len() == 256 {
                return Ok(());
            }
            self.cluster.push(c);
            self.offscreen_cursor = None;
            return self.extend_cluster(row);
        }
        self.settle_interrupted_cluster_redraw();
        self.clear_archived_anchors();
        self.cluster.clear();
        self.cluster.push(c);
        let width = self.unicode.width(&self.cluster, self.ambiguous);
        if !self.record_unit {
            self.ensure_cursor();
            self.invalidate_retiring_prefix_at(self.history.len() + self.cursor_row);
            self.exclude_unrecorded_unit(self.history.len() + self.cursor_row);
        }
        let skips_margin_cell = !self.wrap_pending && self.auto_wrap && self.column + width > self.columns;
        if skips_margin_cell {
            if let Some(row) = self.screen.get_mut(self.cursor_row) { row.anchor_tab_columns_before(self.column); }
        }
        if self.wrap_pending || (self.auto_wrap && self.column + width > self.columns) {
            self.advance(true);
            self.column = 0;
            self.wrap_pending = false;
        } else if self.column + width > self.columns {
            self.column = self.columns - width;
        }
        self.ensure_cursor();
        let mut text = [0u16; 2];
        let value = char::from_u32(c).unwrap().encode_utf16(&mut text);
        self.cluster_row = self.screen[self.cursor_row].id;
        self.cluster_column = self.column;
        self.cluster_width = width;
        self.cluster_style = self.style;
        let revision = self.screen[self.cursor_row].content_revision;

        if self.insert {
            self.shift_cursor_cells(width, true, false);
        }
        let row = &self.screen[self.cursor_row];
        let retiring_prefix = (!self.insert && self.record_unit && self.retiring_prefix.rows != 0
            && self.history.len() + self.cursor_row < self.retiring_prefix.line_rows
            && row.cells.get(self.column).map_or(false, |cell| cell.width >= width as i16))
            .then_some(RedrawPrefix { receive_stamp: self.content_stamp, row_id: row.id, prefix: self.retiring_prefix });
        let redraw = row.start_cluster_redraw(self.column, value, retiring_prefix).or_else(|| {
            // Restoring the saved base can be the first scalar of an edit
            // that still differs from the saved grapheme.
            (row.split_edits().iter().any(|edit| edit.columns.binary_search_by_key(&(self.column as u16), |slot| slot.column).is_ok())
                && row.submitted.as_ref().map_or(false, |prior| prior.matches_cell(self.column, value, width)))
                .then(|| ClusterRedraw {
                    text: (&*value).into(), width, recorded: None, inherited: false, retiring_prefix: None,
                    restored_before_redraw: row.cells.get(self.column).map_or(false, |cell| cell.width > 0 && row.text(*cell) == value),
                })
        });
        let tail = self.column + width;
        let row_index = self.history.len() + self.cursor_row;
        let following = self.screen.get(self.cursor_row + 1);
        let omits_narrow_wide_tail = (value != [32] || self.column != 0) && row.soft && row.trimmed_wrap_padding()
            && tail + 1 == self.columns && self.columns < usize::from(row.reflow_padding_width)
            && row.cells.get(tail).map_or(false, |cell| {
                if cell.width != -1 { return false; }
                let keeps_space = cell.covered_input_space && following.map_or(false, |next| {
                    next.has_cell_revision() || next.cells.first().map_or(false, |c| c.width == 1 && next.text(*c) == [32])
                });
                let follows_gap = following.map_or(false, |next| {
                    let padding = next.omitted_wrap_padding();
                    padding.start == 0 && !padding.is_empty()
                });
                !keeps_space && (follows_gap || self.column == 0 && value != [32] && (cell.trimmed_wide_wrap()
                    || row_index.checked_sub(1).map_or(false, |index| {
                        let prev = self.normal_row(index);
                        prev.soft && usize::from(prev.wrapped_columns) + 1 == self.columns
                    })))
            });
        let restores_trimmed_tail = omits_narrow_wide_tail && value != [32] && row.cells[tail].trimmed_wide_wrap();
        let wrapped_on_empty = skips_margin_cell && width == 2 && row.soft && row.trimmed_wrap_padding()
            && !row.has_text_content();
        let starts_recording_line = value == [32] && self.column == 0
            && (row_index == 0 || !self.normal_row(row_index - 1).recording_continues());
        let prefix = self.erased_prefix.filter(|p| p.row == row.id && p.revision == row.revision);
        let Range {start: first_changed, end: last_changed} = row.glyph_columns(self.column, tail);
        let reopened = prefix.map_or(0, |p| (first_changed..last_changed.min(p.end))
            .filter(|&column| row.cells.get(column).map_or(false, |cell| cell.blank.erased())).count());
        // Writes after the first non-space cannot change either leading
        // position. Earlier redraws must also preserve the glyph's space class.
        let continuation = self.visible_continuation.filter(|&(id, rev, first, first_character)| {
            id == row.id && rev == row.content_revision && (first_changed > first_character
                || first_changed > first && last_changed <= first_character && value == [32]
                || row.cells.get(self.column).map_or(false, |cell|
                    cell.width == width as i16 && (row.text(*cell) == [32]) == (value == [32])))
        });
        self.screen[self.cursor_row].write_received(
            self.column,
            value,
            width,
            self.columns,
            self.style,
            self.content_stamp,
            starts_recording_line,
        )?;
        if self.logging.unwrap_or(0) & 1 != 0 && self.parked.is_none() {
            self.screen[self.cursor_row].cells[self.column].glyph_flags |= CellView::UNWRITTEN;
        }

        if let Some((id, _, first, character)) = continuation {
            self.visible_continuation = Some((id, self.screen[self.cursor_row].content_revision, first, character));
        }
        if let Some(mut prefix) = prefix {
            prefix.live += reopened;
            prefix.revision = self.screen[self.cursor_row].revision;
            self.erased_prefix = Some(prefix);
        }
        if wrapped_on_empty {
            self.screen[self.cursor_row].cells[self.column + 1].mark_trimmed_wide_wrap();
        }
        if omits_narrow_wide_tail {
            // The cleared wide half extends the omitted gap on the next row.
            let row = &mut self.screen[self.cursor_row];
            row.recorded_wrap_padding = tail as u16..self.columns as u16;
            if restores_trimmed_tail { row.wrapped_columns = 0; }
        }
        self.promote_interior_wrap_padding(skips_margin_cell, self.screen[self.cursor_row].content_revision != revision);
        self.update_positioned_space_after_edit(revision, first_changed..last_changed);
        if self.insert || self.screen[self.cursor_row].content_revision != revision {
            self.invalidate_retiring_prefix_at(self.history.len() + self.cursor_row);
            // The first scalar may temporarily match the saved base before
            // the rest of the replacement grapheme arrives.
            if redraw.is_none() {
                self.settle_restored_recording_splits(self.history.len() + self.cursor_row);
            }
        }
        self.cluster_redraw = redraw;
        self.after_cluster();
        if self.logging.unwrap_or(0) & 1 != 0 && self.parked.is_none() {
            self.check_terminal_threshold(width);
        }
        Ok(())
    }
    fn promote_interior_wrap_padding(&mut self, skips_margin_cell: bool, changed: bool) {
        let current = self.history.len() + self.cursor_row;
        if current == 0 || self.cursor_row == 0 && !self.history.has_trimmed_wraps() {
            return;
        }
        // Every newly received continuation item owns the preceding projection,
        // even if another item already promoted it. Erasing that other item
        // must not release the columns still needed by this one.
        if changed && self.screen[self.cursor_row].preserves_preceding_columns()
            && !self.screen[self.cursor_row].cells.first().map_or(false, |cell|
                cell.width > 0 && self.screen[self.cursor_row].text(*cell) == [32])
            && self.normal_row(current - 1).soft && self.normal_row(current - 1).promoted_wrap_padding() {
            self.screen[self.cursor_row].set_wrap_anchor(self.cluster_column, true);
        }
        if !(skips_margin_cell || changed && (!self.normal_row(current - 1).promoted_wrap_padding()
            || usize::from(self.normal_row(current - 1).wrapped_columns) < self.columns
                && usize::from(self.normal_row(current - 1).recorded_wrap_padding.end) == self.columns)) {
            return;
        }
        let columns = self.columns;
        for index in (0..current).rev() {
            let skipped = skips_margin_cell && index + 1 == current;
            if !self.normal_row(index).soft || !self.normal_row(index).trimmed_wrap_padding() { break; }
            let continues = self.edit_retained_row(index, |row| row.promote_wrap_padding(columns, skipped));
            if index + 1 == current && self.normal_row(index).promoted_wrap_padding() {
                self.screen[self.cursor_row].set_wrap_anchor(self.cluster_column, true);
            }
            if !continues { break; }
        }
    }

    fn extend_cluster(&mut self, index: usize) -> Result<(), i32> {
        // Reflow can map the cursor after an occupied cell into the following row.
        // Resizing the open grapheme still starts at its own row and column.
        self.cursor_row = index;
        self.column = self.cluster_column;
        let width = self.unicode.width(&self.cluster, self.ambiguous);
        if self.cluster_redraw.as_ref().map_or(false, |redraw| width > redraw.width) {
            self.drop_redraw_prefix();
        }
        if self.cluster_redraw.as_ref().map_or(false, |redraw| redraw.restored_before_redraw) {
            self.screen[index].remember_completed_edits(self.cluster_column..self.cluster_column + self.cluster_width);
        }
        let covered_input_space = self.screen[index].wide_tail_covers_input_space(self.cluster_column);
        let end = self.cluster_column + self.cluster_width.max(width);
        let margin = self.screen[index].unaffected_margin_cache(self.screen[index].glyph_columns(self.cluster_column, end).end);
        self.screen[index].invalidate();
        self.screen[index].clear_cells(
            self.cluster_column,
            self.cluster_column + self.cluster_width,
            self.content_stamp,
        );
        self.screen[index].wrap_padding_flags |= margin;
        let crosses_margin = self.cluster_column + width > self.columns;
        if crosses_margin {
            if self.auto_wrap {
                self.advance(true);
                self.cluster_row = self.screen[self.cursor_row].id;
                self.cluster_column = 0;
            } else {
                self.cluster_column = self.columns - width;
            }
        }
        let anchor = CellAnchor { row: self.history.len() + self.cursor_row, column: self.cluster_column };
        let wraps = crosses_margin && self.auto_wrap;
        self.write_extended_cluster(anchor, width, !crosses_margin && covered_input_space, wraps)?;
        if wraps { self.promote_interior_wrap_padding(true, true); }
        self.after_cluster();
        Ok(())
    }

    fn extend_archived_cluster(&mut self, mut anchor: CellAnchor) -> Result<(), i32> {
        let width = self.unicode.width(&self.cluster, self.ambiguous);
        let wrap = self.auto_wrap && anchor.column + width > self.columns;
        let covered_input_space = self.history[anchor.row].wide_tail_covers_input_space(anchor.column);
        let previous_end = anchor.column + self.cluster_width;
        let stamp = self.content_stamp;
        let restored = self.cluster_redraw.as_ref().map_or(false, |redraw| redraw.restored_before_redraw);
        let transition = self.history.edit_content(anchor.row, |row| {
            if restored { row.remember_completed_edits(anchor.column..previous_end); }
            row.invalidate();
            row.clear_cells(anchor.column, previous_end, stamp);
            wrap.then(|| {
                let transition = row.advance(true, anchor.column);
                row.promote_wrap_padding(self.columns, true);
                transition
            })
        });
        if let Some(transition) = transition {
            anchor.row += 1;
            anchor.column = 0;
            self.apply_row_advance(anchor.row, transition);
        } else {
            anchor.column = anchor.column.min(self.columns - width);
        }
        self.write_extended_cluster(anchor, width, !wrap && covered_input_space, wrap)?;
        self.cluster_column = anchor.column;
        if anchor.row < self.history.len() {
            self.archived_cluster = Some(anchor);
        } else {
            self.archived_cluster = None;
            self.cluster_row = self.screen[anchor.row - self.history.len()].id;
        }
        let (column, wrap_pending) = self.cursor_after_cluster();
        self.place_reflow_cursor(CursorAnchor { row: anchor.row, column, wrap_pending }, true);
        Ok(())
    }

    fn edit_retained_row<T>(&mut self, index: usize, edit: impl FnOnce(&mut Row) -> T) -> T {
        let archived = self.history.len();
        if index < archived {
            self.history.edit_content(index, edit)
        } else {
            edit(&mut self.screen[index - archived])
        }
    }

    fn write_extended_cluster(&mut self, anchor: CellAnchor, width: usize, covered_input_space: bool, wrapped: bool) -> Result<(), i32> {
        self.cluster_width = width;
        let mut text = [0u16; 512];
        let mut length = 0;
        for &c in &self.cluster {
            length += char::from_u32(c)
                .unwrap()
                .encode_utf16(&mut text[length..])
                .len();
        }
        let value = &text[..length];
        let mut redraw = self.cluster_redraw.take().filter(|redraw| redraw.text.starts_with(value));
        if let Some(redraw) = &mut redraw {
            redraw.retiring_prefix = redraw.retiring_prefix
                .filter(|redraw| self.content_stamp - redraw.receive_stamp <= 1 && self.normal_row(anchor.row).id == redraw.row_id)
                .map(|redraw| RedrawPrefix { receive_stamp: self.content_stamp, ..redraw });
        }
        let restored = redraw.as_ref().filter(|redraw| length == redraw.text.len() && width == redraw.width);
        let recorded = restored.and_then(|redraw| redraw.recorded);
        let inherited = restored.map_or(false, |redraw| redraw.inherited);
        let retiring_prefix = restored.and_then(|redraw| redraw.retiring_prefix);
        self.cluster_redraw = redraw.filter(|redraw| length < redraw.text.len());
        let style = self.cluster_style;
        let stamp = self.content_stamp;
        let columns = self.columns;
        let starts_recording_line = value == [32] && anchor.column == 0
            && (anchor.row == 0 || !self.normal_row(anchor.row - 1).recording_continues());
        let record_terminal = self.logging.unwrap_or(0) & 1 != 0 && self.parked.is_none();
        self.edit_retained_row(anchor.row, |row| -> Result<(), i32> {
            let replaced_body = row.has_text_content();

            // Extending a grapheme preserves the slot consumed by its base.
            // A later independent write obtains ownership from the current tabs.
            let replaced_tab_slot = row.cells.get(anchor.column).map_or(false, |cell| cell.blank.replaced_tab_slot());
            row.write_received(anchor.column, value, width, columns, style, stamp, starts_recording_line)?;
            if record_terminal { row.cells[anchor.column].glyph_flags |= CellView::UNWRITTEN; }
            if replaced_tab_slot { row.cells[anchor.column].blank.remember_replaced_tab_slot(); }
            if width == 2 && covered_input_space {
                row.cells[anchor.column + 1].covered_input_space = true;
            }
            // A relocated wide glyph occupies the continuation. When erased,
            // only a space received under its trailing half contributes padding.
            if wrapped && row.soft && row.trimmed_wrap_padding() && usize::from(row.wrapped_columns) == width
                && row.recorded_wrap_padding.is_empty() && !row.wide_tail_covers_input_space(anchor.column)
            {
                if replaced_body {
                    row.wrapped_columns = 0;
                } else if width == 2 {
                    row.cells[anchor.column + 1].mark_trimmed_wide_wrap();
                }
            }
            // The complete redraw has the same provenance as the original grapheme.
            match recorded {
                Some(true) => row.track_shifted_submission().add(anchor.column, anchor.column + width),
                Some(false) => {
                    if let Some(columns) = &mut row.shifted_submission {
                        columns.clear(anchor.column, anchor.column + width);
                    }
                }
                None => {}
            }
            if inherited {
                if let Some(body) = row.split_recording.as_mut().and_then(|split| split.body.as_mut()) {
                    body.add(anchor.column, anchor.column + width);
                }
            }
            Ok(())
        })?;
        if record_terminal { self.check_terminal_threshold(width); }
        if self.cluster_redraw.is_none() && !self.settle_restored_split_at_archive_edge(anchor.row) {
            self.settle_restored_recording_splits(anchor.row);
        }
        if self.retiring_prefix.rows == 0 {
            if let Some(redraw) = retiring_prefix { self.retiring_prefix = redraw.prefix; }
        }
        Ok(())
    }
    fn after_cluster(&mut self) {
        (self.column, self.wrap_pending) = self.cursor_after_cluster();
    }

    fn cursor_after_cluster(&self) -> (usize, bool) {
        let next = self.cluster_column + self.cluster_width;
        ((self.columns - 1).min(next), self.auto_wrap && next == self.columns)
    }
    fn new_row(&mut self) -> Row {
        let id = next_row_id();
        if let Some(mut row) = self.spares.pop() {
            row.recycle(id);
            row
        } else {
            Row::new(id, self.columns)
        }
    }
    fn ensure_cursor(&mut self) {
        while self.screen.len() <= self.cursor_row {
            let row = self.new_row();
            self.screen.push_back(row);
            self.retire(0);
        }
    }
    fn advance(&mut self, soft: bool) {
        self.advance_with_recording_split(soft, RecordingSplit::Inspect);
    }

    fn advance_with_recording_split(&mut self, soft: bool, split: RecordingSplit) {
        self.ensure_cursor();
        let motion = downward_motion(self.cursor_row, self.margin_bottom, self.screen_rows, 1);
        if soft && motion.scrolls == 0 && motion.row == self.cursor_row {
            // The write resumes at column zero of the same physical row.
            // Keep its recorded text and boundary attached to that row.
            return;
        }
        self.invalidate_retiring_prefix_at(self.history.len() + self.cursor_row);
        let mut split = split;
        if split == RecordingSplit::Inspect && !soft && self.screen[self.cursor_row].soft && self.maintains_text_split() {
            let index = self.history.len() + self.cursor_row;
            let screen = self.screen_text_line_bounds(self.cursor_row);
            if self.screen.range(screen.clone())
                .any(|row| row.submitted.as_ref().map_or(false, |prior| prior.has_detached_join))
            {
                let (first, end) = self.text_line_bounds(index);
                split = self.split_with_saved_records(first..end, index);
            } else if self.prepare_recording_split(index, screen, None, true, None) {
                split = RecordingSplit::PendingContinuation;
            }
        }
        let shift = if soft { RowShift::Wrap } else { RowShift::Scroll };
        if soft && motion.scrolls != 0 && self.parked.is_none() && self.logging.unwrap_or(0) & 1 != 0
            && !shift.archives(self.margin_top, self.margin_bottom, self.screen_rows, false)
        {
            // Freeze the suffix's line before the wrap redirects the bottom
            // row's soft link from its old neighbor to the inserted row.
            let first = self.history.len() + self.margin_top;
            self.before_terminal_displacement(first..first + 1, false, Some(self.margin_bottom));
        }
        if soft && motion.scrolls != 0 && self.parked.is_none() && self.logging.unwrap_or(0) & 2 != 0
            && !shift.archives(self.margin_top, self.margin_bottom, self.screen_rows, false)
        {
            // The wrap will continue on a new row. Submit the displacement
            // before the bottom row's soft link is applied to its old neighbor.
            self.prepare_displaced_text(self.margin_top..self.margin_top + 1, RowShift::Wrap, [None, None], None);
        }
        if soft {
            let joins_submission = motion.scrolls == 0 && self.screen.get(motion.row).map_or(false, |next| {
                next.has_submission() || next.has_text_content() && self.screen[self.cursor_row].finalized_recording()
            });
            let row = &mut self.screen[self.cursor_row];
            row.keep_interior_wrap_padding(self.column + usize::from(self.wrap_pending), 0, false);
            if joins_submission {
                if !row.recording_continues() { row.state |= ROW_JOINS_SUBMISSION; }
            } else {
                row.continue_flushed_submission();
            }
        }
        let inserted = self.screen[self.cursor_row].is_inserted_recording_row();
        let keep_break = split == RecordingSplit::PendingContinuation && inserted;
        let extends_insertion = soft && inserted && motion.scrolls == 0
            && self.screen.get(motion.row).map_or(false, Row::is_inserted_recording_row);
        let transition = self.screen[self.cursor_row]
            .advance_recording(soft, self.column, split == RecordingSplit::PendingContinuation);
        if split == RecordingSplit::PendingContinuation {
            self.screen[self.cursor_row].state |= ROW_PENDING_RECORDING_SPLIT;
            if keep_break { self.screen[self.cursor_row].state |= ROW_RECORDING_BREAK | ROW_INSERTED_RECORDING_ROW; }
        }
        if extends_insertion { self.screen[self.cursor_row].state |= ROW_INSERTED_RECORDING_ROW; }
        if motion.scrolls != 0 {
            self.scroll_region(self.margin_top, self.margin_bottom, 1, false, shift);
        } else if motion.row != self.cursor_row {
            self.cursor_row = motion.row;
            self.ensure_cursor();
        }
        if motion.scrolls == 0 {
            self.apply_row_advance(self.history.len() + self.cursor_row, transition);
        } else {
            transition.apply(&mut self.screen[self.cursor_row]);
        }
    }


    fn apply_row_advance(&mut self, index: usize, transition: RowAdvance) {
        if let Some(i) = index.checked_sub(self.history.len()) {
            self.inserted_gaps.remove(i);
        }
        let next = self.normal_row(index);
        let joins_mixed_line = transition.continuation.0.is_some()
            && transition.excluded != next.excluded && (!transition.excluded || next.soft)
            && self.parked.is_none() && self.logging.unwrap_or(0) & 2 != 0;
        self.edit_retained_row(index, |row| transition.apply(row));
        if joins_mixed_line {
            let (first, end) = self.text_line_bounds(index);
            self.exclude_text_rows(first..end);
        }
    }
    fn scroll_region(&mut self, top: usize, bottom: usize, count: usize, down: bool, shift: RowShift) {
        self.settle_interrupted_cluster_redraw();
        let normal = self.parked.is_none();
        let archives_rows = normal && shift.archives(top, bottom, self.screen_rows, down);
        if !archives_rows {
            self.invalidate_retiring_prefix_at(self.history.len() + top);
        }
        self.cluster_row = 0;
        while self.screen.len() <= bottom {
            let row = self.new_row();
            self.screen.push_back(row);
        }
        let count = count.min(bottom - top + 1);
        if normal && (shift == RowShift::Scroll || archives_rows) && self.logging.unwrap_or(0) & 1 != 0 {
            let archived = self.history.len();
            let displaced = if archives_rows {
                0..(archived + self.screen.len() + count).saturating_sub(self.retained)
            } else {
                let rows = displaced_rows(top, bottom, count, down);
                archived + rows.start..archived + rows.end
            };
            self.before_terminal_displacement(displaced, archives_rows, None);
        }
        let mut recording_gap = false;
        let retires_gap = self.screen[bottom].is_inserted_recording_row();
        let retires_inserted_body = retires_gap && self.screen[bottom].has_recording_content();
        let restored_neighbor = (down && shift == RowShift::Scroll && self.maintains_text_split()
            && self.screen.get(bottom + 1).map_or(false, Row::fully_submitted)).then(|| {
            let retiring = self.screen.range(bottom + 1 - count..=bottom);
            let retired = retiring.clone().rev().find(|row| row.has_recording_content()).unwrap_or(&self.screen[bottom]);
            // A live edit to a still-joined physical continuation revises
            // the whole fragment, including its surviving suffix.
            if retired.soft && retiring.clone().rev()
                .take_while(|row| row.soft && row.logical.id == retired.logical.id)
                .any(|row| row.split_body().is_some() && row.compare_submission(row.recording_end(true)).revised)
            {
                return None;
            }
            let inserted_after_replacement = count > 1 && top == 0 && !self.history.is_empty()
                && retired.is_inserted_recording_row()
                && self.screen.range(bottom + 1 - count..bottom).any(|row| {
                    !row.soft && !row.is_inserted_recording_row() && row.wholly_replaces_split_body()
                });
            let replacement_before_blank = count > 1 && !self.screen[bottom].has_recording_content()
                && retired.wholly_replaces_split_body();
            // A local rewrite after a restored split cannot reopen its former
            // neighbor when every byte retired here came from a replacement.
            let mut end = None;
            let mut following_end = || *end.get_or_insert_with(|| bottom + 1 + RecordingLine::through_end(bottom + 1..self.screen.len(), |&i| {
                #[cfg(test)]
                SCROLL_NEIGHBOR_VISITS.with(|visits| visits.set(visits.get() + 1));
                self.screen[i].soft
            }).count());
            // An inherited body can reach the margin after all its owners
            // moved into history. Only owners of this particular split count.
            if self.screen[bottom + 1].split_body().is_some() {
                let end = following_end();
                if self.screen.range(bottom + 1..end).all(Row::fully_submitted) {
                    if let Some(covered) = self.restored_split_coverage(end - 1) {
                        return (covered && !self.has_live_split_across(bottom + 1)).then_some(self.screen[end - 1].id);
                    }
                }
            }
            let next = &self.screen[bottom + 1];
            let independent_gap = retired.is_inserted_recording_row() && !retired.soft && next.logical.id == next.id
                && next.split_body().is_some() && !self.has_live_split_across(bottom + 1) && !self.screen.range(bottom + 1..following_end()).any(|row|
                    row.split_edits().iter().any(|edit| !row.split_edit_restored(edit)));
            if (!retired.recording_continues() || independent_gap) && next.split_body().is_some()
                && retiring.clone().all(|row| !row.has_recording_content() || independent_gap && row.is_inserted_recording_row())
            {
                return Some(self.screen[following_end() - 1].id);
            }
            let completed = retired.split_edits().iter().any(|edit| retired.split_edit_restored(edit));
            if !completed && retired.recording_continues() && (retired.soft || retired.state & ROW_RECORDING_BREAK == 0)
                || retired.split_edits().is_empty() && !retired.has_pending_recording_split()
                    && !inserted_after_replacement && !replacement_before_blank
            {
                return None;
            }
            let end = following_end();
            let following = self.screen.range(bottom + 1..end);
            let last = &self.screen[end - 1];
            if !following.clone().all(Row::fully_submitted) { return None; }
            let restored_owner = completed && retired.split_edits().iter().any(|edit| edit.last_row == last.id && retired.split_edit_restored(edit))
                && !retired.owns_pending_edit_ending_at(last.id);
            let independent = if following.clone().all(|row| row.split_edits().is_empty()) {
                (inserted_after_replacement || retired.wholly_replaces_split_body() || restored_owner) && last.finalized_recording()
                    && !retired.owns_pending_edit_ending_at(last.id)
            } else {
                following.clone().all(|row| row.split_edits().iter().all(|edit| {
                    row.split_edit_restored(edit) && retired.split_edits().iter().all(|replaced| {
                        if replaced.last_row != edit.last_row { return true; }
                        // An inner fragment can be restored while its outer
                        // split still belongs to an edit on an earlier row.
                        retired.split_edit_restored(replaced) && (edit.last_row == last.id
                            || !self.screen.range(..bottom + 1 - count)
                                .chain(self.history.revised_rows_from(self.history.open_split_recording_start()))
                                .any(|owner| owner.owns_pending_edit_ending_at(edit.last_row)))
                    })
                }))
            };
            (independent && !self.has_live_split_across(bottom + 1)).then_some(last.id)
        }).flatten();
        // Capture ownership before moving any rows. Retiring the owner submits
        // its change, while an owner still in the model can undo that change.
        self.reflowed_gap = None;
        let retired_rows = bottom + 1 - count..bottom + 1;
        let retiring_owner = down && shift == RowShift::Scroll && bottom + 1 < self.screen.len()
            && self.screen.range(retired_rows.clone()).any(|row| !row.split_edits().is_empty()) && {
                let mut following = self.screen.range(bottom + 1..);
                let last = bottom + 1 + following.position(|row| !row.soft).unwrap_or(self.screen.len() - bottom - 2);
                self.screen.range(retired_rows.clone()).any(|row| row.owns_pending_edit_ending_at(self.screen[last].id))
            };
        let neighbor_owners = restored_neighbor.map(|neighbor| {
            self.history.revised_rows_from(self.history.open_split_recording_start())
                .chain(self.rows_back_to_split_origin(bottom, self.screen[bottom + 1].logical.id))
                .filter(|row| row.owns_pending_edit_ending_at(neighbor))
                .map(|row| row.id)
                .collect::<Vec<_>>()
        });

        let stop_before = neighbor_owners.as_ref().filter(|owners| owners.is_empty()).map(|_| bottom + 1);

        if !archives_rows {
            let mut replacement_links = [false; 2];
            let mut retained_prefix = None;
            let displaced = displaced_rows(top, bottom, count, down);
            let edges = RowShiftEdges::before_shift(top, bottom, count, down, shift, |row| self.screen[row].soft);
            let removes_only_insertion = self.screen.range(displaced.clone()).all(Row::is_inserted_recording_row);
            if normal && (shift != RowShift::Wrap && self.logging.unwrap_or(0) & 2 != 0
                || shift == RowShift::LineEdit && self.logging == Some(0))
            {
                let archived = self.history.len();
                let cuts = [edges.cut_above.then_some(archived + top), edges.cut_inside.map(|row| archived + row + 1)];
                (replacement_links, retained_prefix) = self.prepare_displaced_text(
                    displaced.clone(), shift, cuts, stop_before,
                );
                if shift == RowShift::LineEdit {
                    self.transfer_deleted_submission_join(&displaced);
                }
            }
            let removes_only_gaps = self.screen.range(displaced.clone()).all(|row|
                row.is_pending_recording_gap()
                    || !row.has_recording_content() && !row.has_transferable_text_boundary(false));
            if edges.cut_above {
                if top != 0 {
                    recording_gap = self.cut_scroll_link(self.history.len() + top - 1, &displaced,
                        down || removes_only_gaps || removes_only_insertion, replacement_links[0], shift, retained_prefix.as_ref().map(|prefix| prefix.first));
                } else if normal && !self.history.is_empty() {
                    recording_gap = self.cut_scroll_link(self.history.len() - 1, &displaced,
                        down || removes_only_gaps || removes_only_insertion, replacement_links[0], shift, retained_prefix.as_ref().map(|prefix| prefix.first));
                }
            }
            if let Some(row) = edges.cut_inside {
                let pending = &self.screen[row];
                // Keep the comparison linked across a blank inserted after a
                // surviving fragment whose inherited body is still due.
                let preserves_body = pending.split_body().is_some() && (!down && pending.submitted.is_none() || removes_only_gaps)
                    || pending.is_inserted_recording_row() && pending.has_pending_recording_split();
                if self.cut_scroll_link(self.history.len() + row, &displaced,
                    preserves_body || !down && removes_only_gaps || removes_only_insertion
                        || self.screen.range(displaced.clone()).all(|other| other.logical.id != pending.logical.id)
                        || pending.split_body().is_none() && !pending.has_pending_recording_split()
                            && { let live_body = self.screen_text_line_bounds(row);
                                displaced.start >= live_body.end || live_body.start >= displaced.end },
                    replacement_links[1], shift, retained_prefix.as_ref().map(|prefix| prefix.first))
                {
                    self.screen[row].state |= ROW_RECORDING_BREAK;
                    recording_gap = true;
                }
            }
            if let Some(prefix) = retained_prefix {
                self.edit_recording_row(prefix.first, Row::mark_shortened_submission);
                if let Some(end) = prefix.fixed_end {
                    self.history.cache_fixed_open_prefix(prefix.first..end);
                }
            }
        }
        if retiring_owner { self.screen[bottom + 1].mark_shortened_submission(); }
        // Only an insertion between fragments of the same origin can bridge
        // a split lookup. Blank rows inserted beyond its endpoint are independent.
        let inserts_split_gap = down && shift == RowShift::LineEdit && top > 0
            && self.screen[top - 1].logical.id == self.screen[top].logical.id;
        self.inserted_gaps.shift(top, bottom, count, down, inserts_split_gap);
        if self.parked.is_none() { self.pending_tab_rows.shift(top, bottom, count, down); }
        for remaining in (0..count).rev() {
            let mut old = self.screen.remove(if down { bottom } else { top }).unwrap();
            if archives_rows {
                old.settle_restored_submission();
                self.history.push(old);
                self.archived_during_operation += 1;
            }
            let mut row = self.new_row();
            if inserts_split_gap { row.wrap_padding_flags |= INSERTED_LAYOUT_GAP; }
            row.erase(0, self.columns, self.style.erase(), self.content_stamp);
            if recording_gap { row.state |= ROW_RECORDING_CONTINUATION | ROW_PENDING_RECORDING_SPLIT | ROW_INSERTED_RECORDING_ROW; }
            self.screen.insert(if down { top } else { bottom }, row);
            self.retire(if archives_rows { remaining } else { 0 });
        }
        if recording_gap {
            // The inserted rows keep the original comparison connected until
            // the revision settles, but each blank has its own LF boundary.
            // Existing gaps already have their own boundaries.
            let first = self.history.len() + if down { top } else { bottom + 1 - count };
            for index in first.saturating_sub(1)..first + count {
                if self.normal_row(index).recording_continues() {
                    self.edit_recording_row(index, |row| row.state |= ROW_RECORDING_BREAK);
                }
            }
        }
        if let Some(owners) = neighbor_owners.filter(|_| self.screen[bottom].is_inserted_recording_row()
            || retires_gap && count > 1 && !self.screen[bottom].soft && self.screen[bottom].has_pending_recording_split()) {
            if retires_inserted_body || stop_before.is_some() || count < bottom - top + 1 {
                self.screen[bottom].finish_recording_split_link();
            }
            for owner in owners { self.screen[bottom + 1].inherit_scroll_revision(owner); }
        }
    }

    fn rows_back_to_split_origin(&self, last: usize, origin: i64) -> impl Iterator<Item = &Row> {
        // Independent inserted text may separate an owner from its fragment.
        // Once the original row is reached, earlier screen rows are unrelated.
        let rows = RecordingLine::through_end(self.screen.range(..=last).rev(), move |row| row.id != origin);
        #[cfg(test)]
        let rows = rows.inspect(|_| SCROLL_NEIGHBOR_VISITS.with(|visits| visits.set(visits.get() + 1)));
        rows
    }

    fn has_live_split_across(&self, index: usize) -> bool {
        // Reflow assigns separate display origins to separated fragments.
        // The edit's mapped endpoints still identify its entire original span.
        if self.screen[index].split_body().is_none() && !self.screen[index].is_inserted_recording_row() {
            return false;
        }
        let related = |row: &&Row| row.split_body().is_some() || row.is_inserted_recording_row();
        let rows = |range: Range<usize>, endpoint: Option<i64>| {
            let skip = self.reflowed_gap.as_ref().filter(|(_, ids)| endpoint.map_or(true, |id| !ids.contains(&id)));
            let from = skip.map_or(range.end, |(gap, _)| gap.start.clamp(range.start, range.end));
            let to = skip.map_or(range.end, |(gap, _)| gap.end.clamp(range.start, range.end));
            let rows = self.screen.range(range.start..from).chain(self.screen.range(to..range.end));
            #[cfg(test)]
            let rows = rows.inspect(|_| SPLIT_OWNER_VISITS.with(|visits| visits.set(visits.get() + 1)));
            rows
        };
        let before = |id| rows(0..index + 1, id).rev().chain(self.history.iter().rev()).take_while(related);
        let after = |id| rows(index..self.screen.len(), id).take_while(related);
        before(None).chain(rows(index + 1..self.screen.len(), None).take_while(related)).any(|owner| owner.split_edits().iter().any(|edit| {
            !owner.split_edit_restored(edit)
                && before(Some(edit.first_row)).any(|row| row.id == edit.first_row)
                && after(Some(edit.last_row)).any(|row| row.id == edit.last_row)
        }))
    }

    // A later cut can place the original endpoint beyond the adjacent fragment.
    fn restored_split_coverage(&self, last: usize) -> Option<bool> {
        let neighbor = &self.screen[last];
        // A rewrite on a still-joined prefix owns this suffix. An older
        // restored edit beyond a separate layout gap cannot cancel it.
        let joined = self.screen.range(..last).rev();
        #[cfg(test)]
        let joined = joined.inspect(|_| SCROLL_NEIGHBOR_VISITS.with(|visits| visits.set(visits.get() + 1)));
        let joins_rewritten_prefix = joined.take_while(|row| row.soft && row.logical.id == neighbor.logical.id)
            .any(|row| row.split_body().is_some() && row.compare_submission(row.recording_end(true)).revised || row.wholly_replaces_split_body());
        let same_line = |row: &&Row| row.logical.id == neighbor.logical.id || row.is_inserted_recording_row()
            || !joins_rewritten_prefix && row.wrap_padding_flags & INSERTED_LAYOUT_GAP != 0;
        let earlier = self.rows_back_to_split_origin(last, neighbor.logical.id);
        let later = |identity: i64| {
            let mut next = last + 1;
            let rows = std::iter::from_fn(move || {
                if let Some((gap, ids)) = &self.reflowed_gap {
                    if gap.contains(&next) && !ids.contains(&identity) { next = gap.end; }
                }
                if !joins_rewritten_prefix { next = self.inserted_gaps.next_row(next, identity); }
                let row = self.screen.get(next)?;
                next += 1;
                Some(row)
            }).take_while(same_line);
            #[cfg(test)]
            let rows = rows.inspect(|_| SCROLL_NEIGHBOR_VISITS.with(|visits| visits.set(visits.get() + 1)));
            rows
        };
        let owners = self.history.revised_rows_from(self.history.open_split_recording_start())
            .chain(earlier).chain(later(neighbor.logical.id)).filter(|row| row.logical.id == neighbor.logical.id);
        let mut restored = false;
        let mut pending = false;
        for owner in owners {
            for edit in owner.split_edits() {
                if edit.last_row != neighbor.id && !later(edit.last_row).any(|row| row.id == edit.last_row) { continue; }
                if later(edit.first_row).any(|row| row.id == edit.first_row) { continue; }
                if owner.split_edit_restored(edit) { restored = true; } else { pending = true; }
                if restored && pending { return Some(false); }
            }
        }
        restored.then_some(true)
    }

    fn transfer_deleted_submission_join(&mut self, removed: &Range<usize>) {
        if removed.end >= self.screen.len() { return; }
        let last = &self.screen[removed.end - 1];
        if !last.soft && !last.recording_continues() { return; }
        if last.recording_continues() && !self.screen.range(removed.clone()).any(|row| {
            row.has_detached_end() || row.joins_submitted_line() || row.last_interior_submission_join().is_some()
        }) { return; }
        if let Some(previous) = (self.history.len() + removed.start).checked_sub(1) {
            if self.normal_row(previous).recording_continues() {
                // The removed span joins independent submissions. Keep
                // either survivor's next submission local to that survivor.
                self.edit_recording_row(previous, |row| {
                    row.submitted.get_or_insert_with(RecordedRow::default).detach_tail();
                });
            }
        }
    }

    fn cut_scroll_link(&mut self, index: usize, displaced: &Range<usize>, keep_pending: bool, keeps_replacement: bool, shift: RowShift,
        retained_prefix: Option<usize>,
    ) -> bool {
        let row = self.normal_row(index);
        if !row.soft {
            // The inherited body belongs to the pre-split revision even when
            // the edited cell is on a sibling that does not move.
            return (keep_pending || keeps_replacement || row.split_body().is_some()) && row.has_pending_recording_split();
        }
        let replaces_body = shift == RowShift::Scroll && row.split_body().is_some() && !row.fully_submitted()
            && row.wholly_replaces_split_body();
        let keep = if row.recording_continues() && (keeps_replacement
            || keep_pending && row.submitted.is_none() && row.split_body().is_some()) {
            true
        } else if self.maintains_text_split() {
            let screen = self.screen_text_line_bounds(index.saturating_sub(self.history.len()));
            self.prepare_recording_split(index, screen, Some(displaced), keep_pending, retained_prefix)
        } else { false };
        if shift == RowShift::Scroll && index + 1 < self.history.len() + self.screen.len() {
            let next = self.normal_row(index + 1);
            let keeps_prefix = keep && RecordingLine::through_end(
                self.screen.iter().skip(index + 1 - self.history.len()), |row| row.soft
            ).enumerate().all(|(offset, row)| {
                !displaced.contains(&(index + 1 - self.history.len() + offset))
                    && row.wholly_replaces_split_body() && (row.soft || row.has_pending_recording_split())
            });
            let keeps_suffix = replaces_body
                && !displaced.contains(&(index + 1 - self.history.len()))
                && (next.has_pending_split_edit()
                    || next.split_body().map_or(false, |body| body.end() != 0));
            if keeps_prefix {
                let first = (self.history.len()..index).rev().find(|&i| !self.normal_row(i).soft)
                    .map_or(self.history.len().min(index), |i| i + 1);
                self.edit_recording_row(first, Row::mark_shortened_submission);
            }
            if keeps_suffix {
                self.edit_recording_row(index + 1, Row::mark_shortened_submission);
            }
        }
        self.edit_retained_row(index, |row| {
            let inserted = row.is_inserted_recording_row();
            let transition = row.advance_recording(false, 0, keep);
            if keep {
                row.state |= ROW_PENDING_RECORDING_SPLIT;
                if shift == RowShift::Scroll && row.split_body().is_some() {
                    row.split_recording.as_mut().unwrap().split_after_scroll = true;
                }
                if inserted { row.state |= ROW_INSERTED_RECORDING_ROW; }
            }
            transition
        });
        keep
    }

    fn maintains_text_split(&self) -> bool {
        self.parked.is_none() && self.logging.map_or(false, |flags| flags == 0 || flags & 2 != 0)
    }

    fn screen_text_line_bounds(&self, row: usize) -> Range<usize> {
        let first = RecordingLine::start(row, |row| self.screen[row].recording_continues());
        let end = row + RecordingLine::through_end(self.screen.iter().skip(row), |row| row.recording_continues()).count();
        first..end
    }

    fn prepare_recording_split(&mut self, index: usize, screen: Range<usize>, displaced: Option<&Range<usize>>,
        keep_pending: bool, retained_prefix: Option<usize>,
    ) -> bool {
        // A split at a temporary join restores two original submissions.
        // Comparing both sides as one line would reopen an unchanged neighbor.
        if !self.normal_row(index).recording_continues() || self.normal_row(index).joins_submitted_line() { return false; }
        let archived = self.history.len();
        let tail = index + 1 - archived..screen.end;
        let paused = self.logging == Some(0);
        let transfers_boundary = |row: &Row| row.has_transferable_text_boundary(paused);
        if self.screen.range(tail.clone()).any(transfers_boundary)
            && !self.screen.range(tail.clone()).any(Row::has_recording_content)
        {
            // The blank continuation carries the original line's CRLF.
            self.mark_retained_text_boundary(index);
            for row in self.screen.range_mut(tail.clone()) {
                if transfers_boundary(row) {
                    row.submitted.as_mut().unwrap().finalized = false;
                }
            }
        }
        // Displacement has already prepared revisions for intersecting lines.
        let displaces_recording = displaced.map_or(false, |rows| {
            let start = screen.start.max(rows.start);
            let end = screen.end.min(rows.end);
            start < end && (!keep_pending || self.screen.range(start..end).any(|row| !row.is_pending_recording_gap() && !row.is_inserted_recording_row()))
        });
        if paused || displaces_recording
            || !self.screen.range(screen.clone()).any(Row::has_recording_content)
        { return false; }
        let keeps_extension = |row: &Row| row.split_edits().iter().any(|edit| edit.empty_baseline);
        let split_row = self.normal_row(index);
        if keep_pending && displaced.is_some() && (keeps_extension(split_row)
            || (!split_row.fully_submitted() || split_row.has_pending_recording_split())
                && self.screen.range(tail.clone()).any(keeps_extension))
        {
            // The first split already retained every owner of the append.
            // Inserting another boundary does not submit that revision.
            return true;
        }
        let end = screen.end + archived;
        let archive_continues = screen.start == 0 && self.history.back().map_or(false, Row::recording_continues);
        // Displacement already checked the archived prefix before altering
        // its suffix. Reuse the boundary if the cut still crosses that wrap.
        let inspect_suffix = |model: &Self, first, require_revision: bool| {
            let compare_from = if !require_revision && !model.history[first].has_cell_revision() { first + 1 } else { first };
            let revision = model.history.next_revision_row(compare_from).or_else(|| {
                (!require_revision).then(|| archived.saturating_sub(1))
            }).filter(|&i| i > first)?;
            let suffix = model.inspect_recording_line(revision..end);
            (!suffix.has_detached_join && !suffix.tab_shapes_changed && suffix.last_content.is_some()
                && (!require_revision || suffix.revised)).then_some((revision, suffix))
        };
        let retained = retained_prefix.filter(|&first| {
            archive_continues && self.history.open_line_start() == Some(first)
        }).and_then(|first| inspect_suffix(self, first, false).map(|(revision, suffix)| (first, revision, suffix)));
        let archive = if retained.is_none() && archive_continues { self.history.open_recording_line() } else { None };
        // The archive and screen can each own a revision covering this
        // fragment. A local undo or the ending on an inserted blank settles
        // its own submission without releasing the archived owner's span.
        let inherited_archive_edit = keep_pending && archive_continues && self.history
            .revised_rows_from(self.history.open_split_recording_start())
            .any(|owner| owner.owns_pending_edit_ending_at(self.screen[screen.end - 1].id));
        if !inherited_archive_edit && retained.is_none() && !archive.map_or(false, |prefix| prefix.pending)
            && !self.screen.range(screen.clone()).any(Row::has_pending_recording)
        { return false; }
        let start = retained.as_ref().map(|(first, _, _)| *first)
            .or_else(|| archive.map(|prefix| prefix.first)).unwrap_or(screen.start + archived);
        // An identical archived body cannot change whether the live and saved
        // suffixes match. Compare only the visible suffix when keeping the
        // snapshots, since no archived text or tab position is needed then.
        let moves_only_gaps = displaced.map_or(false, |rows| {
            self.screen.range(rows.clone()).all(|row| {
                row.is_pending_recording_gap() && !row.has_transferable_text_boundary(false)
            })
        });
        let can_keep_by_suffix = keep_pending && archive.map_or(false, |prefix| {
            prefix.first_nonmatching.is_none() || moves_only_gaps && prefix.last_submission_end.is_none()
        });
        let clipped = retained.map(|(_, revision, suffix)| (revision, suffix)).or_else(|| archive.and_then(|prefix| {
            if prefix.excluded || prefix.last_submission_end.is_some() { return None; }
            if keep_pending && prefix.first_nonmatching.is_none() {
                let suffix = RecordingLine::inspect(self.screen.range(screen.clone()), None);
                if suffix.shortened && suffix.revised && suffix.last_content.is_some()
                    && !suffix.has_detached_join && !suffix.tab_shapes_changed
                {
                    return Some((archived, suffix));
                }
            }
            if prefix.first < archived.saturating_sub(1) && self.normal_row(prefix.first).shortened_submission()
                && !self.normal_row(prefix.first).has_cell_revision() && self.history.next_revision_row(prefix.first + 1).is_none()
            {
                if let Some((revision, mut suffix)) = inspect_suffix(self, prefix.first, false) {
                    suffix.shortened = true;
                    suffix.revised = true;
                    return Some((revision, suffix));
                }
            }
            // A fixed archived prefix contributes identical items on both sides.
            // A revised suffix with live text determines the same mismatch on its own.
            if let Some(first_changed) = prefix.first_nonmatching.map(|row| row.get() - 1) {
                if first_changed > prefix.first && first_changed + 1 == archived {
                    let suffix = self.inspect_recording_line(first_changed..end);
                    if suffix.revised && !suffix.has_detached_join && !suffix.tab_shapes_changed && suffix.last_content.is_some() {
                        return Some((first_changed, suffix));
                    }
                }
            }
            if !keep_pending || index.checked_add(1) != Some(archived) { return None; }
            if let Some(row) = prefix.first_nonmatching.map(|row| row.get() - 1) {
                let first = self.normal_row(prefix.first);
                let prefix_only = first.shortened_submission() && !first.has_cell_revision();
                let earliest = self.history.next_revision_row(prefix.first + usize::from(prefix_only));
                if row > prefix.first && earliest.map_or(true, |edit| edit >= row) {
                    let suffix = self.inspect_recording_line(row..end);
                    if !suffix.has_detached_join && !suffix.tab_shapes_changed && suffix.last_content.is_some() {
                        return Some((row, suffix));
                    }
                }
            }
            inspect_suffix(self, prefix.first, true)
        }));
        let fragment_start = clipped.as_ref().map_or(start, |(revision, _)| *revision);
        let line = if let Some((_, suffix)) = clipped {
            suffix
        } else if can_keep_by_suffix {
            let suffix = RecordingLine::inspect(self.screen.range(screen.clone()), None);
            if suffix.revised && suffix.last_content.is_some() && !suffix.shortened && !suffix.has_detached_join
            {
                suffix
            } else {
                self.inspect_screen_recording_line(start..end, archive)
            }
        } else {
            self.inspect_screen_recording_line(start..end, archive)
        };
        // A matching visible suffix still inherits the archived edit. For a
        // revised line, keep its own split snapshots before changing layout.
        if inherited_archive_edit && !line.revised || keep_pending && line.tab_shapes_changed && !line.shortened { return true; }
        if line.revised && line.has_detached_join {
            // The archive caches the start of the display line. A detached
            // boundary at an archived row edge can end a recording earlier.
            let scope_start = archive.and_then(|line| line.last_submission_end)
                .map(|end| end.get()).filter(|&end| self.normal_row(end - 1).has_detached_end())
                .map_or(start, |end| start.max(end));
            if let Some(scope) = self.recording_scope_at(scope_start..end, (index, self.columns)) {
                if scope.revised && keep_pending && !scope.shortened { return true; }
                self.reopen_scopes(std::slice::from_ref(&scope));
            }
        } else if line.revised && line.last_content.is_some() {
            if keep_pending && !line.shortened {
                let archive_start = start;
                let start = (screen.start..index.saturating_sub(archived)).rev()
                    .find(|&i| self.screen[i].state & ROW_RECORDING_BREAK != 0).map_or(screen.start, |i| i + 1);
                let stop = (index + 1 - archived..screen.end).find(|&i| self.screen[i].state & ROW_RECORDING_BREAK != 0)
                    .map_or(screen.end, |i| i + 1);
                let (first_row, last_row) = if displaced.is_some() && start < stop {
                    let first = if start == 0 { archive_start } else { archived + start };
                    (self.normal_row(first).id, self.screen[stop - 1].id)
                } else { (0, 0) };
                let prefix = self.normal_row(index);
                let appended = displaced.is_some() && !tail.is_empty()
                    && prefix.submitted.as_ref().map_or(false, |prior| prior.finalized)
                    && prefix.compare_submission(prefix.recording_end(true)) == RecordingComparison::default()
                    && self.screen.range(tail.clone()).all(|row| {
                        row.submitted.as_ref().map_or(true, |prior| {
                            prior.text.is_empty() && prior.boundary_count == 0 && !prior.end_kind.finalized()
                        })
                    });
                let mut extension_owners = Vec::new();
                let extension = appended.then(|| (prefix.id, self.screen[tail.end - 1].id));
                for (at, row) in self.screen.range_mut(start..stop).enumerate() {
                    if row.is_inserted_recording_row() { continue; }
                    if displaced.is_some() { row.remember_split_body(); }
                    if let Some((prefix_id, tail_id)) = extension.filter(|_| tail.contains(&(start + at))) {
                        if row.has_recording_content() {
                            row.submitted = Some(RecordedRow::default());
                            row.wrap_padding_flags |= SPLIT_EXTENSION_WRAP;
                            row.remember_split_edit(prefix_id, tail_id, true);
                            extension_owners.push(row.id);
                        }
                        continue;
                    }
                    // The split fixes the revision of a formerly independent
                    // line to which new text has been appended.
                    if !appended && displaced.is_some() && row.soft
                        && row.submitted.as_ref().map_or(false, |prior| prior.fragment_end == FragmentEnd::Extended)
                    {
                        row.reopen_split_body();
                    }
                    if row.may_revise_submitted_text() { row.remember_split_edit(first_row, last_row, false); }
                }
                if !extension_owners.is_empty() {
                    self.edit_recording_row(index, |prefix| {
                        let prior = prefix.submitted.as_mut().unwrap();
                        prior.finalized = false;
                        prior.end_kind = SubmissionEnd::None;
                        prefix.inherit_extension_revision(extension_owners);
                    });
                }
                return true;
            }
            if fragment_start > start {
                // The unchanged prefix is still part of the revision.
                self.edit_recording_row(start, Row::mark_shortened_submission);
                if archive.map_or(false, |prefix| prefix.first_nonmatching.is_none() && prefix.recorded && !prefix.excluded
                    && prefix.last_submission_end.is_none()) {
                    self.history.cache_fixed_open_prefix(start..archived);
                }
            }
            self.prepare_text_fragments(fragment_start..end, fragment_start, &line, &mut None);
        } else {
            self.restore_text_prefix(fragment_start, end, &line);
        }
        false
    }

    fn prepare_displaced_text(&mut self, rows: Range<usize>, shift: RowShift, cuts: [Option<usize>; 2],
        stop_before: Option<usize>,
    ) -> ([bool; 2], Option<RetainedScrollPrefix>) {
        let mut replacement_links = [false; 2];
        let mut retained_prefix: Option<RetainedScrollPrefix> = None;
        let line_edit = shift == RowShift::LineEdit;
        let paused = self.logging == Some(0);
        if line_edit {
            for row in self.screen.range_mut(rows.clone()) {
                // A redraw in this packet can already match its submission.
                row.settle_restored_submission();
            }
            if !self.screen.range(rows.clone()).any(|row| row.finalized_recording() || row.has_recorded_content()) {
                return (replacement_links, None);
            }
        }
        let archived = self.history.len();
        let mut next = rows.start;
        // Downward scrolling removes the bottom row first, but Text follows
        // the original row order in either direction.
        while next < rows.end {
            let mut linked = self.screen_text_line_bounds(next);
            let first_removed_record = if line_edit {
                (next..rows.end.min(linked.end)).find(|&row| self.screen[row].has_recorded_content())
            } else { None };
            if first_removed_record.is_some() {
                // Attribute the removal to its display fragment before
                // comparing the surviving parts across a temporary split.
                if linked.start == 0 {
                    let mut boundary = archived;
                    while let Some(split) = self.history.pending_split_before(boundary) {
                        self.finish_pending_recording_splits(split..split + 1);
                        boundary = split;
                    }
                }
                if self.screen.range(linked.clone()).any(Row::has_pending_recording_split) {
                    self.finish_pending_recording_splits(linked.start + archived..linked.end + archived);
                    linked = self.screen_text_line_bounds(next);
                }
            }
            let first = linked.start;
            // A restored neighbor keeps its independent submission even if
            // a temporary split still connects it to the retiring fragment.
            let line_end = linked.end.min(stop_before.unwrap_or(linked.end));
            let last = rows.end.min(line_end);
            let displaced = next + archived..last + archived;
            if line_edit && !paused {
                let mut submitted = self.screen.range(next..last).enumerate()
                    .filter(|(_, row)| !row.excluded && row.has_recorded_content())
                    .map(|(offset, _)| displaced.start + offset);
                if let Some(start) = submitted.next() {
                    let end = submitted.next_back().unwrap_or(start) + 1;
                    self.prepare_deleted_submission(first..line_end, displaced, start..end);
                    next = last;
                    continue;
                }
            }
            if line_edit {
                if self.screen.range(next..last).any(Row::finalized_recording) {
                    // A boundary-only transfer needs the extent, not a scan
                    // of the archived fragments' recording state.
                    let start = if next == 0 { self.history.open_line_start().unwrap_or(archived) } else { first + archived };
                    if !(start < displaced.start && self.normal_row(displaced.start - 1).ends_text_submission()) {
                        self.preserve_displaced_text_boundary(start..line_end + archived, displaced);
                    }
                }
                next = last;
                continue;
            }
            // A pending inserted gap has no text or saved ending to retire.
            // The scroll still transfers its structural links below.
            if shift == RowShift::Scroll && first == 0 && archived != 0
                && self.screen.range(next..last).all(|row| {
                row.is_pending_recording_gap() && !row.has_transferable_text_boundary(false)
            }) {
                next = last;
                continue;
            }
            let screen = self.screen.range(first..line_end);
            let archive = if first == 0 { self.history.open_recording_line() } else { None };
            let archived_split = (first == 0).then(|| self.history.pending_split_before(archived)).flatten();
            let mut replay_prefix = None;
            let mut keeps_archived_link = false;
            let fixed = archive.filter(|line| line.first_nonmatching.is_none()
                && !line.excluded && line.recorded && line.last_submission_end.is_none());

            let start = if shift == RowShift::Scroll && archived_split.is_none() && fixed.is_some()
                && (next > 0 || self.screen.range(first..line_end).any(Row::has_cell_revision)
                    || fixed.map_or(false, |line| self.normal_row(line.first).shortened_submission())) {
                // At the first screen row an internal cut can use the verified archive
                // directly. Other cuts also compare the fragment crossing the boundary.
                let boundary = if next == 0 && cuts[0].is_none() && cuts[1].is_some()
                    && !self.normal_row(archived - 1).has_pending_recording_split()
                { archived } else { archived - 1 };
                replay_prefix = fixed.filter(|line| line.first < boundary).map(|line| line.first);
                boundary
            } else if let Some(split) = archived_split {
                // Only the archived revisions and the boundary can change
                // the result of retiring rows from this screen fragment.
                let earliest = self.history.open_split_recording_start();
                let revision = self.history.next_revision_row(earliest);
                // A shortened submission can mark an unchanged prefix as
                // due without making it part of the cell comparison.
                let retained = revision == Some(earliest) && earliest < split
                    && self.normal_row(earliest).shortened_submission() && !self.normal_row(earliest).has_cell_revision();
                let revision = if retained { self.history.next_revision_row(earliest + 1) } else { revision };
                revision.filter(|&index| index < split || retained && index == split)
                    .map(|revision| {
                        if earliest < revision { replay_prefix = Some(earliest); }
                        revision
                    })
                    .unwrap_or_else(|| {
                        let original = earliest.min(archive.map_or(archived, |line| line.first));
                        // A hard split at the end of this previously recorded
                        // wrap can start comparison at the split. Retain the
                        // prefix in the revision if the scroll submits text.
                        if split + 1 == archived && original < split && self.history.line_start(split) == original {
                            replay_prefix = Some(original);
                            split
                        } else { original }
                    })
            } else {
                archive.map_or(first + archived, |line| {
                    // A batched scroll can retire the gap together with a
                    // replacement. Start at the same archived revision the
                    // individual scrolls would use.
                    let mixed_retirement = self.screen.range(next..last).any(Row::is_pending_recording_gap)
                        && self.screen.range(next..last).any(Row::has_cell_revision);
                    let cuts_above_region = shift == RowShift::Scroll && cuts[0].is_some();
                    let suffix = line.first_nonmatching.map(|row| row.get() - 1).filter(|&row| {
                        if shift != RowShift::Scroll || row <= line.first { return false; }
                        // The cached first nonmatching row bounds the verified prefix
                        // even when several fragments have returned to history.
                        if row + 1 != archived {
                            return next == 0 && cuts[0] == Some(archived)
                                && self.normal_row(line.first).shortened_submission()
                                && !self.normal_row(line.first).has_cell_revision()
                                && self.history.next_revision_row(line.first + 1) == Some(row);
                        }
                        if next == 0 && cuts[0].is_none() && cuts[1].is_some() && self.normal_row(row).has_pending_split_edit() {
                            return true;
                        }
                        let prefix = self.normal_row(line.first);
                        if !prefix.shortened_submission() || prefix.has_cell_revision() { return false; }
                        // A shortened prefix is still due for output, but an unchanged
                        // stretch before the last archived edit needs no comparison.
                        match self.history.next_revision_row(line.first + 1) {
                            None => next == 0,
                            Some(edit) => edit == row && cuts[0].map_or(false, |cut| cut > archived),
                        }
                    });
                    if (mixed_retirement || cuts_above_region || suffix.is_some()) && line.last_submission_end.is_none() && !line.excluded {
                        if let Some(revision) = suffix.or_else(|| self.history.next_revision_row(line.first).filter(|&i| i > line.first)) {
                            let mut retired = self.screen.range(next..last);
                            let retires_independent_insert = retired.clone()
                                .any(|row| row.is_inserted_recording_row() && row.has_recording_content());
                            let retires_inherited_body = retired
                                .any(|row| !row.is_inserted_recording_row() && row.has_recording_content()
                                    && !row.wholly_replaces_split_body());
                            if !retires_independent_insert
                                || self.screen.range(next..last).any(|row| !row.is_inserted_recording_row() && row.has_recording_content())
                            {
                                replay_prefix = Some(line.first);
                            }
                            // A counted scroll can remove the inherited
                            // fragment and the inserted row together. Keep
                            // the archived link that two single moves retain.
                            keeps_archived_link = retires_independent_insert && retires_inherited_body
                                && cuts[0] == Some(archived) && displaced.start == archived;
                            return revision;
                        }
                    }
                    line.first
                })
            };
            let line_rows = start..line_end + archived;
            if archive.map_or(false, |line| line.excluded) || screen.clone().any(|row| row.excluded) {
                if let Some(line) = archive.filter(|line| line.eligible) {
                    self.exclude_text_rows(line.first..archived);
                }
                self.exclude_text_rows(first + archived..line_end + archived);
            } else {
                let mut revised = false;
                // Pending text in the archive cannot produce output from an
                // empty screen fragment. Still transfer a surviving boundary.
                let archived_revision = archived_split.is_some()
                    && self.history.next_revision_row(start).map_or(false, |revision| revision < archived);
                if screen.clone().any(Row::has_recording_content)
                    && (archived_revision || archive.map_or(false, |line| line.pending) || screen.clone().any(Row::has_pending_recording))
                {
                    let line = if archived_split.is_some() || archive.map_or(false, |prefix| prefix.first < start) {
                        self.inspect_recording_line(line_rows.clone())
                    } else {
                        self.inspect_screen_recording_line(line_rows.clone(), archive)
                    };
                    revised = line.revised;
                    // A temporarily erased fragment still owns its pending revision.
                    // Retiring another erased fragment can sever its only link to that
                    // revision without writing any of the surviving fragment's bytes.
                    let newest_erased_origin = if shift == RowShift::Scroll && revised {
                        self.screen.range(next..last).filter(|row| row.has_cell_revision() && row.has_recorded_content()
                            && !row.has_retirement_text(false))
                            .map(|row| row.logical.id).min()
                    } else { None };
                    let submission = self.submit_text_range(line_rows.clone(), displaced.clone(), &line, false, cuts);
                    if let Some(newest) = newest_erased_origin {
                        // IDs decrease with allocation. Gaps newer than every
                        // displaced origin cannot contain any of its survivors.
                        let mut index = self.inserted_gaps.next_row(last, newest);
                        while index < line_end {
                            let row = &mut self.screen[index];
                            if row.split_body().is_some()
                                && row.has_cell_revision() && row.has_recorded_content() && !row.has_text_content()
                            {
                                row.reopen_split_body();
                            }
                            index = self.inserted_gaps.next_row(index + 1, newest);
                        }
                    }
                    if let Some(prefix) = replay_prefix.filter(|_| submission.changed || revised) {
                        if shift == RowShift::Scroll {
                            // Cut the visible links before changing the archived prefix summary.
                            let fixed_end = archive.filter(|line| {
                                cuts[0].map_or(true, |cut| cut > archived) && cuts[1].is_some() && prefix == line.first
                                    && line.first_nonmatching.map(|row| row.get()) == Some(start + 1)
                                    && start + 1 == archived && self.history.next_revision_row(prefix).map_or(true, |row| row >= start)
                            }).map(|_| start).or_else(|| fixed.map(|_| archived));
                            retained_prefix = Some(match retained_prefix {
                                None => RetainedScrollPrefix { first: prefix, fixed_end },
                                Some(previous) => RetainedScrollPrefix { first: previous.first.min(prefix), fixed_end: None },
                            });
                        } else {
                            self.edit_recording_row(prefix, Row::mark_shortened_submission);
                        }
                    }
                    if keeps_archived_link && submission.changed { replacement_links[0] = true; }
                    if submission.keeps_replacement_link {
                        for (keep, cut) in replacement_links.iter_mut().zip(cuts) {
                            *keep |= cut.map_or(false, |edge| line_rows.start < edge && edge < line_rows.end);
                        }
                    }
                }
                if !revised {
                    self.preserve_displaced_text_boundary(line_rows, displaced);
                }
            }
            next = last;
        }
        (replacement_links, retained_prefix)
    }

    fn prepare_deleted_submission(&mut self, screen: Range<usize>, removed: Range<usize>, submitted: Range<usize>) {
        let archived = self.history.len();
        let screen_start = archived + screen.start;
        // A multi-row edit can remove unsubmitted text next to an entire
        // independent submission. Only removed recorded rows reopen coverage.
        let starts_inside_removed_row = self.normal_row(submitted.start).submitted.as_ref()
            .map_or(false, RecordedRow::starts_recorded_text_after_join);
        let left = if starts_inside_removed_row {
            Some(submitted.start)
        } else {
            (screen_start..submitted.start).rev().find(|&index| self.normal_row(index).separates_submissions())
        };
        let archive = if left.is_none() && screen.start == 0 { self.history.open_recording_line() } else { None };
        let start = archive.filter(|line| line.recorded).map_or(screen_start, |line| line.first);
        let left = left.or(archive.and_then(|line| line.last_submission_end).map(|end| end.get() - 1));
        let first = left.map_or(start, |index| index + 1);
        let screen_end = archived + screen.end;
        let mut end = screen_end;
        let mut right_continues_submission = false;
        for index in submitted.end - 1..screen_end {
            let row = self.normal_row(index);
            if index >= removed.end {
                if let Some(column) = row.submitted.as_ref().and_then(|prior| prior.submission_joins().next()) {
                    self.edit_recording_row(index, |row| row.reopen_submission_prefix(column));
                    end = index;
                    right_continues_submission = true;
                    break;
                }
            }
            if row.separates_submissions_at_edge() {
                end = index + 1;
                break;
            }
        }
        let mut joins_surviving_suffix = false;
        if let Some(index) = left.filter(|&index| index < removed.start) {
            let row = self.normal_row(index);
            if !row.separates_submissions_at_edge() {
                if let Some(column) = row.last_interior_submission_join() {
                    let detached = row.submitted.as_ref().map_or(false, |prior| {
                        prior.recording_joins_from(column).next() == Some((column, true))
                    });
                    self.edit_recording_row(index, |row| row.reopen_submission_suffix(column));
                    // Across a detached join the suffix already belongs to
                    // the independent record being shortened by this edit.
                    joins_surviving_suffix = (detached || index < archived) && index + 1 == removed.start;
                }
            }
        }
        if first >= removed.start && end <= removed.end { return; }
        if first < archived && left.is_none() && end == screen_end {
            // Keep the retained snapshot intact until the revised line is
            // emitted. A sequence of DLs can shorten it many times.
            let surviving = if removed.end < end {
                Some(end - 1)
            } else if first < removed.start {
                Some(removed.start - 1)
            } else {
                None
            };
            if let Some(index) = surviving {
                if removed.end < end
                    && (removed.start..removed.end).any(|index| {
                        let row = self.normal_row(index);
                        row.has_detached_end() || row.joins_submitted_line() || row.last_interior_submission_join().is_some()
                    })
                {
                    // The affected archived prefix and the screen survivor
                    // belong to different submissions.
                    self.edit_recording_row(removed.start - 1, Row::mark_shortened_submission);
                }
                self.edit_recording_row(index, Row::mark_shortened_submission);
                return;
            }
        }
        let revision = RecordingLine { revised: true, ..RecordingLine::default() };
        self.prepare_surviving_text_revision(&(first..end), &removed, &revision);
        if let Some(left) = left.filter(|_| first == removed.start && !right_continues_submission && !joins_surviving_suffix) {
            self.edit_recording_row(left, |row| {
                if let Some(prior) = &mut row.submitted {
                    prior.end_kind = prior.end_kind.detach();
                }
            });
        }
    }

    fn inspect_screen_recording_line(&self, line_rows: Range<usize>, archive: Option<history::OpenRecordingLine>) -> RecordingLine {
        let archived = self.history.len();
        let screen = self.screen.range(line_rows.start.saturating_sub(archived)..line_rows.end - archived);
        let offset = archived.saturating_sub(line_rows.start);
        let mut from_end = screen.clone().enumerate().rev();
        let last = from_end.find(|(_, row)| row.has_text_content());
        let last_content = last.map(|(index, _)| offset + index);
        let last_column_anchor = last.and_then(|(index, row)| {
            if row.has_recording_column_anchor() { Some(offset + index) }
            else { from_end.find(|(_, row)| row.has_recording_column_anchor()).map(|(index, _)| offset + index) }
        });
        let mut line = RecordingLine { last_content, last_column_anchor, ..RecordingLine::default() };
        if archive.map_or(false, |line| line.recorded) || screen.clone().any(|row| !row.has_no_recorded_text()) {
            if let Some(prefix) = archive.filter(|_| last_column_anchor.is_some()) {
                line.finalized = prefix.finalized || screen.clone().any(Row::finalized_recording);
                line.compare_fragments(screen, offset, prefix.comparison);
                if !line.revised && !line.tab_shapes_changed {
                    line.include_shortening();
                    return line;
                }
            }
            return self.inspect_recording_line(line_rows);
        }
        line
    }

    fn preserve_displaced_text_boundary(&mut self, line: Range<usize>, removed: Range<usize>) {
        // Reflow can put a recorded CRLF on a fragment with no live text.
        // Keep it with the unchanged line if that fragment leaves retention.
        let paused = self.logging == Some(0);
        if !removed.clone().any(|index| self.normal_row(index).has_transferable_text_boundary(paused)) { return; }
        let index = if removed.start > line.start {
            if self.normal_row(removed.start - 1).joins_submitted_line() { return; }
            removed.start - 1
        } else if removed.end < line.end {
            line.end - 1
        } else {
            return;
        };
        self.mark_retained_text_boundary(index);
    }

    fn mark_retained_text_boundary(&mut self, index: usize) {
        self.edit_recording_row(index, |row| row.submitted.get_or_insert_with(RecordedRow::default).finalized = true);
    }

    fn edit_recording_row(&mut self, index: usize, edit: impl FnOnce(&mut Row)) {
        let archived = self.history.len();
        if index < archived {
            self.history.edit(index, edit);
        } else {
            edit(&mut self.screen[index - archived]);
        }
    }

    fn mark_retained_submission_end(&mut self, index: usize, kind: SubmissionEnd) {
        self.edit_recording_row(index, |row| {
            let prior = row.submitted.get_or_insert_with(RecordedRow::default);
            prior.remember_submission_end(prior.column_end(), kind);
        });
    }

    fn prepare_surviving_text_revision(&mut self, line_rows: &Range<usize>, removed: &Range<usize>, line: &RecordingLine) {
        let first = line_rows.start;
        self.prepare_text_fragments(first..removed.start, first, line, &mut None);
        self.prepare_text_fragments(removed.end..line_rows.end, first, line, &mut None);
    }

    fn move_down(&mut self, left: bool, split: RecordingSplit) {
        self.settle_interrupted_cluster_redraw();
        self.clear_archived_anchors();
        self.cluster_row = 0;
        self.advance_with_recording_split(false, split);
        if left {
            self.column = 0;
        }
        self.wrap_pending = false;
    }

    fn non_submitting_recording_split(&self) -> RecordingSplit {
        if self.screen.get(self.cursor_row).map_or(false, |row| row.state & ROW_PENDING_RECORDING_SPLIT != 0) {
            RecordingSplit::PendingContinuation
        } else {
            RecordingSplit::Inspect
        }
    }
    fn invalidate_retiring_prefix_at(&mut self, row: usize) {
        if self.cluster_redraw.as_ref().and_then(|redraw| redraw.retiring_prefix)
            .map_or(false, |redraw| row < redraw.prefix.line_rows)
        {
            self.drop_redraw_prefix();
        }
        self.discard_verified_prefix_at(row);
    }

    fn drop_redraw_prefix(&mut self) {
        if let Some(redraw) = &mut self.cluster_redraw { redraw.retiring_prefix = None; }
    }

    fn keep_redraw_prefix_current(&mut self) {
        // Parser and rendition changes that leave the verified text
        // unchanged may span another receive without losing the prefix.
        if let Some(redraw) = self.cluster_redraw.as_mut().and_then(|redraw| redraw.retiring_prefix.as_mut()) {
            if self.content_stamp - redraw.receive_stamp == 1 {
                redraw.receive_stamp = self.content_stamp;
            }
        }
    }

    fn discard_verified_prefix_at(&mut self, row: usize) {
        if self.retiring_prefix.rows != 0 && row < self.retiring_prefix.line_rows {
            self.retiring_prefix = RetiringPrefix::default();
        }
    }

    fn retire(&mut self, incoming_archive_rows: usize) {
        if self.parked.is_some() {
            return;
        }
        while self.history.len() + self.screen.len() > self.retained {
            if self.history.is_empty() {
                break;
            }
            self.drop_redraw_prefix();
            let mut old = self.history.pop_front(self.screen.front_mut()).unwrap();
            if let Some(saved) = &mut self.saved_position { saved.retire_front(); }
            if let Some(saved) = &mut self.saved_cursor.position { saved.retire_front(); }
            self.offscreen_cursor = self.offscreen_cursor.and_then(|mut cursor| {
                cursor.row = cursor.row.checked_sub(1)?;
                Some(cursor)
            });
            self.archived_cluster = self.archived_cluster.and_then(|mut anchor| {
                anchor.row = anchor.row.checked_sub(1)?;
                Some(anchor)
            });
            if self.logging.unwrap_or(0) & 2 != 0 && !old.excluded {
                let continues = self.prepare_retiring_row(&mut old);
                if old.shortened_submission() && old.recording_continues() && self.history.len() + self.screen.len() != 0 {
                    self.edit_recording_row(0, Row::mark_shortened_submission);
                }
                // A full-screen scroll commits its row count at once. Only
                // those additional evictions may complete a split tab here.
                let retiring = (self.history.len() + self.screen.len() + incoming_archive_rows)
                    .saturating_sub(self.retained);
                let following = self.history.iter().chain(&self.screen).take(retiring);
                let joined = old.split_tab_to_join(old.recording_end(continues), following, false);
                let mut tabs = TextTabs { joined, ..TextTabs::default() };
                record_retirement(
                    &mut old,
                    continues,
                    self.logging,
                    &mut self.text_log,
                    &mut self.position,
                    &self.unicode,
                    self.ambiguous,
                    &mut tabs,
                );
                if !self.text_log.refused {
                    for index in 0..retiring.min(self.history.len()) {
                        if tabs.remaining == 0 { break; }
                        self.history.edit(index, |row| row.cover_retired_tab(&mut tabs.remaining));
                    }
                    for row in self.screen.iter_mut().take(retiring.saturating_sub(self.history.len())) {
                        if tabs.remaining == 0 { break; }
                        row.cover_retired_tab(&mut tabs.remaining);
                    }
                }
            }
            if self.spares.len() < 2 {
                old.recycle(0);
                self.spares.push(old);
            }
        }
    }

    fn prepare_retiring_row(&mut self, old: &mut Row) -> bool {
        if self.retiring_prefix.rows != 0 {
            self.retiring_prefix.rows -= 1;
            self.retiring_prefix.line_rows -= 1;
            return true;
        }
        let reaches_screen = old.soft
            && RecordingLine::through_end(self.screen.iter(), |row| row.recording_continues()).any(Row::may_revise_submitted_text)
            && self.history.front_recording_reaches_screen();
        if reaches_screen {
            for row in RecordingLine::through_end(self.screen.iter_mut(), |row| row.recording_continues()) {
                row.settle_restored_submission();
            }
        }
        let has_wrapped_gap = old.recording_continues() && usize::from(old.wrapped_columns) > old.recording_end(false);
        // A hard display split can still carry the prefix of an open
        // recording revision whose edit is in a later fragment.
        let has_submitted_split_prefix = old.has_pending_recording_split() && old.has_recorded_content();
        if old.may_revise_submitted_text() || has_wrapped_gap && old.fully_submitted()
            || has_submitted_split_prefix
            || old.soft && (
                self.history.first_revision_continues_front_recording()
                || reaches_screen && RecordingLine::through_end(self.screen.iter(), |row| row.recording_continues())
                    .any(Row::may_revise_submitted_text)
        )
        {
            let mut boundary = None;
            if let Some(plan) = self.retiring_recording_scopes(old) {
                scopes_by_row(&plan.revised, |index, columns| {
                    if index == 0 {
                        old.reopen_recording_columns(columns);
                    } else {
                        self.edit_recording_row(index - 1, |row| row.reopen_recording_columns(columns));
                        self.history.include_retired_edit(index - 1, &mut boundary);
                    }
                });
                if plan.preserves_open_scope { self.preserve_open_recording_scope(0); }
                self.retiring_prefix = plan.verified;
                return plan.continues;
            }
            let rows = std::iter::once(&*old).chain(self.history.iter().chain(&self.screen));
            let line = RecordingLine::inspect(rows, Some(self.recording_context()));
            let continues = line.continues_at(0);
            if line.revised && !old.has_retirement_text(continues) {
                // No revision leaves retention here. Keep the following rows'
                // saved text and boundary available for a later redraw.
                return continues;
            }
            let archived = (line.rows - 1).min(self.history.len());
            let mut restored = line.restored.clone();
            if line.revised || restored.is_some() {
                // Keep the line's submission decision after its first fragment leaves retention.
                old.prepare_recording_fragment(&line, 0, &mut restored);
                for index in 0..line.rows - 1 {
                    let mut closes_gap = false;
                    self.edit_recording_row(index, |row| {
                        closes_gap = line.revised && row.is_pending_recording_gap();
                        row.prepare_recording_fragment(&line, index + 1, &mut restored);
                        if closes_gap { row.finish_pending_recording_split(); }
                    });
                    self.history.include_retired_edit(index, &mut boundary);
                    // The revised prefix has left. Its inserted display gap
                    // keeps an independent newline if it returns to view.
                    if closes_gap && index > 0 {
                        self.finish_pending_recording_splits(index - 1..index);
                    }
                }
            } else if line.tab_shapes_changed {
                old.accept_matching_tab_spelling(line.continues_at(0));
                let mut next = 0;
                while let Some(index) = self.history.next_revision_row(next).filter(|&index| index < archived) {
                    self.history.edit(index, |row| row.accept_matching_tab_spelling(line.continues_at(index + 1)));
                    next = index + 1;
                }
                for (index, row) in self.screen.iter_mut().take(line.rows - 1 - archived).enumerate() {
                    row.accept_matching_tab_spelling(line.continues_at(archived + index + 1));
                }
            } else if !line.finalized {
                match line.rows - 1 {
                    0 => old.keep_pending_suffix(),
                    index if index <= archived => self.history.edit(index - 1, Row::keep_pending_suffix),
                    index => self.screen[index - archived - 1].keep_pending_suffix(),
                }
            }
            if !line.revised && line.restored.is_none() {
                // Full-screen scrolling retains the order and spelling of the
                // still-submitted prefix, even if a later cell is pending.
                self.retiring_prefix = RetiringPrefix {
                    rows: line.submitted_prefix.min(line.last_content.unwrap_or(0)).saturating_sub(1),
                    line_rows: line.rows - 1,
                    tab_spelling: line.tab_shapes_changed,
                };
            }
            return continues;
        }
        has_wrapped_gap && RecordingLine::fragments(self.history.iter().chain(&self.screen)).any(Row::has_text_content)
    }

    fn retiring_recording_scopes(&self, old: &Row) -> Option<RetiringScopes> {
        let mut ends = Vec::new();
        if let Some(prior) = old.submitted.as_ref().filter(|prior| prior.has_detached_join) {
            ends.extend(prior.recording_joins().filter_map(|(column, detached)| detached.then_some((0, column))));
        }
        let mut end = (1, 0);
        let mut separated = old.soft && !old.recording_continues();
        if old.recording_continues() {
            for (index, row) in self.history.iter().chain(&self.screen).enumerate() {
                let index = index + 1;
                if let Some(column) = row.submitted.as_ref().filter(|prior| prior.has_detached_join)
                    .and_then(|prior| prior.recording_joins().find_map(|(column, detached)| detached.then_some(column)))
                {
                    end = (index, column);
                    separated = true;
                    break;
                }
                end = (index + 1, 0);
                if !row.recording_continues() {
                    separated = row.soft;
                    break;
                }
            }
        }
        if ends.is_empty() && !separated { return None; }
        ends.push(end);
        let mut start = (0, 0);
        let mut continues = false;
        let mut preserves_open_scope = false;
        let mut revised = Vec::new();
        let mut verified = RetiringPrefix::default();
        let row_at = |index| if index == 0 { old } else { self.normal_row(index - 1) };
        let mut scopes: Vec<_> = ends.into_iter().filter(|&end| end != (0, 0)).map(|end| {
            let scope = inspect_recording_scope(start..end, row_at);
            start = end;
            scope
        }).collect();
        self.resolve_ordered_tab_spelling(&mut scopes, 0..1, row_at);
        for scope in scopes {
            continues = scope.continues_at(0);
            preserves_open_scope = continues && !scope.revised && scope.pending;
            if scope.revised {
                let columns = scope_columns(&scope.columns, 0);
                if old.has_retiring_text_in_scope(columns.clone(), continues) {
                    revised.push(scope.columns);
                } else {
                    // Drop stale coverage on the retiring row, keeping the
                    // comparison for any continuation still in retention.
                    revised.push(scope.columns.start..if columns.end == usize::MAX { (1, 0) } else { (0, columns.end) });
                }
            } else if continues && !scope.pending && !scope.tab_shapes_changed {
                let rows = scope_rows(&scope.columns).end - 1;
                verified = RetiringPrefix {
                    rows: rows.min(scope.last_content.unwrap()).saturating_sub(1),
                    line_rows: rows,
                    tab_spelling: false,
                };
            }
        }
        Some(RetiringScopes { continues, preserves_open_scope, revised, verified })
    }

    fn preserve_open_recording_scope(&mut self, index: usize) {
        if self.normal_row(index).submitted.as_ref().map_or(false, |prior| prior.end_kind == SubmissionEnd::ContinuedFlush) {
            // The detached boundary that kept this record open was in the
            // discarded prefix. Its surviving fragment still starts a scope.
            self.edit_recording_row(index, |row| row.submitted.as_mut().unwrap().remember_submission_join(0, true));
        }
    }
    fn normal_row(&self, index: usize) -> &Row {
        if index < self.history.len() {
            &self.history[index]
        } else {
            &self.screen[index - self.history.len()]
        }
    }

    fn restore_text_prefix(&mut self, first: usize, end: usize, line: &RecordingLine) {
        if line.restored.is_some() {
            self.prepare_text_fragments(first..end, first, line, &mut line.restored.clone());
        }
    }

    fn prepare_text_fragments(&mut self, rows: Range<usize>, first: usize, line: &RecordingLine, prefix: &mut Option<RestoredPrefix>) {
        let archived = self.history.len();
        for index in rows {
            let mut prepare = |row: &mut Row| {
                if prefix.is_some() || !row.is_inserted_recording_row() {
                    row.prepare_recording_fragment(line, index - first, prefix);
                }
            };
            if index < archived {
                self.history.edit(index, prepare);
            } else {
                prepare(&mut self.screen[index - archived]);
            }
        }
    }

    fn exclude_text_rows(&mut self, rows: Range<usize>) {
        let archived = self.history.len();
        for index in rows {
            if index >= archived {
                self.screen[index - archived].excluded = true;
            } else if !self.history[index].excluded {
                self.history.edit(index, |row| row.excluded = true);
            }
        }
    }

    fn exclude_unrecorded_unit(&mut self, index: usize) {
        if self.record_unit || self.normal_row(index).excluded { return; }
        // Apply the source interval before a wrap can split or evict a row.
        let (first, end) = if self.parked.is_none() && self.logging.unwrap_or(0) & 2 != 0 {
            self.text_line_bounds(index)
        } else {
            (index, index + 1)
        };
        self.exclude_text_rows(first..end);
    }

    fn inspect_recording_line(&self, rows: Range<usize>) -> RecordingLine {
        RecordingLine::inspect(rows.map(|index| self.normal_row(index)), Some(self.recording_context()))
    }

    fn submit_text_line(&mut self, first: usize, end: usize, boundary: bool) -> bool {
        let line = if first + 1 == end && !self.normal_row(first).may_revise_submitted_text() {
            RecordingLine::default()
        } else {
            self.inspect_recording_line(first..end)
        };
        let changed = self.submit_text_range(first..end, first..end, &line, boundary, [None, None]).changed;
        if changed && !boundary {
            if let Some(last) = (first..end).rev().find(|&index| self.normal_row(index).has_recorded_content()) {
                self.mark_retained_submission_end(last, SubmissionEnd::Flushed);
            }
        }
        changed
    }

    fn reopen_scopes(&mut self, scopes: &[ScopeState]) {
        let revised: Vec<_> = scopes.iter().filter(|scope| scope.revised).map(|scope| scope.columns.clone()).collect();
        scopes_by_row(&revised, |index, columns| {
            self.edit_recording_row(index, |row| row.reopen_recording_columns(columns));
        });
    }

    fn resolve_ordered_tab_spelling<'a>(&self, scopes: &mut [ScopeState], output_rows: Range<usize>,
        row_at: impl Fn(usize) -> &'a Row,
    ) {
        let last_tab = match scopes.iter().rposition(ScopeState::may_change_tab_spelling) {
            Some(index) => index,
            None => return,
        };
        let mut position = self.position.clone();
        for (index, scope) in scopes[..=last_tab].iter_mut().enumerate() {
            let context = RecordingContext { position: &position, ..self.recording_context() };
            resolve_scope_tab_spelling(scope, &row_at, context);
            if index != last_tab {
                advance_scope_output(scope, output_rows.clone(), &row_at, &mut position, self.recording_context());
            }
        }
    }

    fn recording_output_end(&self, index: usize, rows: Range<usize>, line: &RecordingLine,
        scoped_continuations: Option<&[bool]>, erased_tail: Option<usize>,
        empty_wrap_end: &mut usize, recording_wrap: &mut RecordingWrap,
    ) -> usize {
        let first = rows.start;
        let end = rows.end;
        let row = self.normal_row(index);
        let continues = scoped_continuations.map_or_else(
            || line.continues_at(index - first), |rows| rows[index - first]);
        let continues = continues && row.state & ROW_RECORDING_BREAK == 0
            && erased_tail.map_or(true, |last| index < last);
        // A format mark at the start of a continuation has no display
        // width. Retain empty preceding rows only for positioned text.
        if continues && row.soft && index >= *empty_wrap_end && !row.has_recording_column_anchor() {
            *empty_wrap_end = index + RecordingLine::through_end(index..end, |&i| self.normal_row(i).soft)
                .take_while(|&i| !self.normal_row(i).has_recording_column_anchor()).count();
        }
        let trailing_erased = index < *empty_wrap_end && (*empty_wrap_end == end
            || !self.normal_row(*empty_wrap_end - 1).soft);
        let live_end = row.recording_end(false);
        let keeps_columns = continues && !trailing_erased && recording_wrap.keeps_columns(index, row, live_end, line,
            (index + 1..end).map(|i| self.normal_row(i)));
        if keeps_columns { live_end.max(usize::from(row.wrapped_columns)) } else { live_end }
    }

    fn submit_text_range(&mut self, line_rows: Range<usize>, rows: Range<usize>, line: &RecordingLine, boundary: bool,
        cuts: [Option<usize>; 2],
    ) -> TextSubmission {
        let first = line_rows.start;
        let end = line_rows.end;
        self.invalidate_retiring_prefix_at(first);
        if line.excluded { return TextSubmission::default(); }
        if line.revised && !boundary && line.last_content.is_none() {
            return TextSubmission::default();
        }
        self.restore_text_prefix(first, end, line);
        if !line.has_detached_join && !line.revised && line.tab_shapes_changed {
            // An equivalent spelling is a receipt even when no bytes are due.
            // Freeze it before a boundary changes the output tab column.
            for index in rows.clone() {
                self.edit_recording_row(index, |row| row.accept_recording_tab_spelling(0..usize::MAX));
            }
        }
        let scoped_continuations = line.has_detached_join.then(|| {
            let mut scopes = recording_scopes(line_rows.clone().map(|index| self.normal_row(index)), line, first);
            let mut continues = vec![false; end - first];
            for scope in &mut scopes {
                if scope.revised && scope_rows(&scope.columns).len() > 1 {
                    *scope = inspect_recording_scope(scope.columns.clone(), |index| self.normal_row(index));
                }
                scope.last_content = scope_last_content(&scope.columns, |index| self.normal_row(index));
                if let Some(last) = scope.last_content {
                    continues[scope.columns.start.0 - first..last - first].fill(true);
                }
                self.restore_matching_shifted_scope(scope);
            }
            self.resolve_ordered_tab_spelling(&mut scopes, rows.clone(), |index| self.normal_row(index));
            for scope in scopes.iter().filter(|scope| scope.may_change_tab_spelling() && !scope.pending) {
                self.accept_scope_tab_spelling(scope);
            }
            self.reopen_scopes(&scopes);
            if rows.start == first && rows.end < end && scopes.iter().any(|scope| {
                !scope.revised && scope.pending && scope.columns.start.0 < rows.end && scope.continues_at(rows.end - 1)
            }) {
                self.preserve_open_recording_scope(rows.end);
            }
            continues
        });
        let replay_line = line.revised && !line.has_detached_join;
        let retires_revision = replay_line && (rows.start != first || rows.end != end)
            && !rows.clone().all(|i| self.normal_row(i).is_inserted_recording_row()) && (
            boundary || rows.clone().any(|index| {
                let row = self.normal_row(index);
                row.has_retirement_text(line.continues_at(index - first))
                    || row.has_cell_revision() && row.has_recorded_content() && !row.has_text_content()
            }) || rows.clone().any(|index| self.normal_row(index).has_recorded_content())
                && (rows.end..end).all(|index| !self.normal_row(index).has_recording_content())
        );
        // A removed scope stops at its inserted neighbour. Its trailing
        // erased cells cannot borrow content from the other scope.
        let erased_tail = (!boundary && rows.end < end).then(|| {
            let next = (rows.end..end).find(|&i| {
                let row = self.normal_row(i);
                row.is_inserted_recording_row() || row.has_text_content()
            });
            next.filter(|&i| self.normal_row(i).is_inserted_recording_row()).map(|_| {
                rows.clone().rev().find(|&i| self.normal_row(i).has_text_content()).unwrap_or(rows.start)
            })
        }).flatten();
        let mut replacement_empty_end = 0;
        let mut replacement_wrap = RecordingWrap::default();
        // A replacement with no surviving saved cells belongs only to the
        // independently edited fragment. Its output leaves the original
        // comparison available to the other fragments. Wrapped blank columns
        // instead belong to the shared revision even without a visible glyph.
        let replaces_split_body = retires_revision
            && rows.clone().all(|index| {
                let row = self.normal_row(index);
                row.is_inserted_recording_row() || row.wholly_replaces_split_body()
                    && (row.has_text_content() || self.recording_output_end(index, line_rows.clone(), line,
                        scoped_continuations.as_deref(), erased_tail, &mut replacement_empty_end, &mut replacement_wrap) == 0)
            })
            && ((first..rows.start).chain(rows.end..end).any(|index| self.normal_row(index).has_pending_split_edit())
                || rows.clone().any(|index| {
                    self.normal_row(index).split_recording.as_ref().map_or(false, |split| split.split_after_scroll)
                }));
        let mut keeps_replacement_link = replaces_split_body;
        // Finalizing a fully replaced fragment records its own new body.
        // The original comparison on its siblings remains available for undo.
        // Retirement below additionally resolves the removed layout links.
        let retains_original_revision = replaces_split_body && rows.clone().any(|i| self.normal_row(i).has_text_content())
            && (first..rows.start).chain(rows.end..end).any(|index| {
            let row = self.normal_row(index);
            row.split_edits().iter().any(|edit| !edit.empty_baseline && !row.split_edit_restored(edit))
        }) && rows.clone().all(|submitted| self.normal_row(submitted).split_edits().iter().all(|edit|
            self.normal_row(submitted).split_edit_restored(edit)
                || (first..rows.start).chain(rows.end..end).any(|owner| self.normal_row(owner).split_edits().iter().any(|other|
                    (edit.first_row, edit.last_row) == (other.first_row, other.last_row)
                        && !self.normal_row(owner).split_edit_restored(other)))));
        let independent_replacement = retains_original_revision
            && (rows.start == 0 || !self.normal_row(rows.start - 1).soft) && !self.normal_row(rows.end - 1).soft;
        if replaces_split_body && (!boundary || rows.clone().any(|index| !self.normal_row(index).split_edits().is_empty())) {
            // A replacement can shorten its own fragment without committing
            // the original revision. Keep the surviving body due, with its
            // provenance intact in case a later retirement submits it.
            let left = (first..rows.start).rev().find(|&index| {
                self.normal_row(index).state & ROW_RECORDING_BREAK != 0
            }).map_or(first, |index| index + 1);
            let left = (first..left).rev().find(|&index| !self.normal_row(index).is_inserted_recording_row())
                .filter(|&index| self.normal_row(index).split_recording.as_ref().map_or(false, |split| split.split_after_scroll))
                .map_or(left, |index| {
                    (first..index).rev().find(|&prior| !self.normal_row(prior).soft)
                        .map_or(first, |prior| prior + 1)
                });
            let right = (rows.end - 1..end).find(|&index| {
                self.normal_row(index).state & ROW_RECORDING_BREAK != 0
            }).map_or(end, |index| index + 1);
            let original_ends = rows.clone().flat_map(|index| self.normal_row(index).split_edits())
                .map(|edit| edit.last_row).collect::<Vec<_>>();
            let right = (right..end).rev().find(|&index| original_ends.contains(&self.normal_row(index).id))
                .map_or(right, |index| index + 1);
            // If the replacement removes the entire prefix between a gap
            // and the surviving edit, that shortened fragment is independent.
            let last_body = rows.clone().rev().find(|&index| !self.normal_row(index).is_inserted_recording_row())
                .map(|index| self.normal_row(index));
            let prefix = (first..rows.start).rev().find(|&index| !self.normal_row(index).is_inserted_recording_row());
            let shortened_prefix = prefix.filter(|&index| {
                let row = self.normal_row(index);
                let removes_gap = rows.clone().any(|i| self.normal_row(i).is_inserted_recording_row());
                (row.soft || row.split_recording.as_ref().map_or(false, |split| split.split_after_scroll)
                    || index < self.history.len() && rows.clone().any(|i| {
                        let owner = self.normal_row(i);
                        owner.split_edits().iter().any(|edit|
                            edit.first_row == row.id && !owner.split_edit_restored(edit))
                    }))
                    && (removes_gap || rows.end < end && self.normal_row(rows.end).is_inserted_recording_row()
                        || index + 1 < rows.start && last_body.map_or(false, Row::has_pending_recording_split)
                        || row.soft && last_body.map_or(false, |last| last.soft)
                            && RecordingLine::through_end(rows.end..end, |i| self.normal_row(*i).soft)
                                .all(|i| self.normal_row(i).wholly_replaces_split_body()))
            }).map(|index| (first..index).rev().find(|&prior| !self.normal_row(prior).soft)
                .map_or(first, |prior| prior + 1));
            let shortens_successor = last_body.map_or(false, |row| {
                row.soft || row.split_recording.as_ref().map_or(false, |split| split.split_after_scroll)
                    || row.split_edits().iter().any(|edit| edit.last_row != row.id)
            });
            let has_scrolled_end = last_body.and_then(|row| row.split_recording.as_ref())
                .map_or(false, |split| split.split_after_scroll);
            let removed_continuation = last_body.map_or(false, |row| row.soft) || has_scrolled_end;
            let retires_insert_at_archived_boundary = first < self.history.len() && cuts[0] == Some(self.history.len())
                && self.normal_row(rows.end - 1).is_inserted_recording_row()
                && last_body.is_some() && !removed_continuation;
            let next_body = (rows.end..end).find(|&index| !self.normal_row(index).is_inserted_recording_row());
            let inherits_scroll_revision = prefix.zip(next_body).and_then(|(prefix, tail)| {
                if cuts[0] != Some(prefix + 1) || !self.normal_row(prefix).has_pending_recording_split()
                    || !(prefix + 1..rows.start).all(|i| self.normal_row(i).is_inserted_recording_row())
                    || !(self.normal_row(tail).soft || prefix > first && self.normal_row(prefix - 1).soft
                        || self.normal_row(prefix).has_pending_split_edit()
                        || rows.clone().filter(|&i| !self.normal_row(i).is_inserted_recording_row()).count() > 1)
                    || !removed_continuation
                    || !self.normal_row(tail).split_body().map_or(false, |body| body.end() != 0)
                { return None; }
                let first_prefix = (first..prefix).rev().find(|&i| !self.normal_row(i).soft).map_or(first, |i| i + 1);
                let owners: Vec<_> = (tail..end).filter_map(|i| {
                    let owner = self.normal_row(i);
                    owner.split_edits().iter().any(|edit| edit.first_row == self.normal_row(first_prefix).id
                        && !owner.split_edit_restored(edit)).then_some(owner.id)
                }).collect();
                (!owners.is_empty()).then_some((first_prefix, owners))
            });
            let inherits_scroll_revision = inherits_scroll_revision.or_else(|| {
                // A counted scroll can retire the gap and only part of its
                // replacement. Keep the original prefix tied to an active
                // edit beyond the remaining replacement until it is removed.
                let prefix = prefix?;
                let next = next_body.filter(|&next| self.normal_row(next).wholly_replaces_split_body())?;
                let retires_gap = cuts[0] == Some(prefix + 1)
                    && rows.clone().any(|index| self.normal_row(index).is_inserted_recording_row());
                let moves_gap = prefix + 1 == rows.start && self.normal_row(prefix).has_pending_recording_split()
                    && (next + 1..end).any(|index| self.normal_row(index).is_inserted_recording_row());
                if !removed_continuation || !(retires_gap || moves_gap) { return None; }
                let first_prefix = (first..prefix).rev().find(|&i| !self.normal_row(i).soft).map_or(first, |i| i + 1);
                let original = self.normal_row(first_prefix).id;
                let owners: Vec<_> = (next + 1..end).filter_map(|index| {
                    let row = self.normal_row(index);
                    row.split_edits().iter().any(|edit| edit.first_row == original && !row.split_edit_restored(edit))
                        .then_some(row.id)
                }).collect();
                (!owners.is_empty()).then_some((first_prefix, owners))
            });
            let shortens_following_line = next_body.filter(|&index| {
                index == rows.end && last_body.map_or(false, |row| row.soft)
                    && (rows.clone().any(|i| self.normal_row(i).is_inserted_recording_row())
                        || rows.start > first && self.normal_row(rows.start - 1).is_inserted_recording_row())
            });
            let inherited_from = cuts[0].filter(|&cut| {
                has_scrolled_end && cut > first && cut <= rows.start
                    && self.normal_row(cut - 1).has_pending_split_edit()
            }).map(|cut| self.normal_row(cut - 1).id);
            if let Some(next) = shortens_following_line {
                // The retired replacement shortened this fragment even
                // if its surviving cells later match the old snapshot.
                self.edit_recording_row(next, Row::mark_shortened_submission);
            } else if let (Some(next), Some(owner)) = (next_body, inherited_from) {
                self.edit_recording_row(next, |row| row.inherit_scroll_revision(owner));
            }
            if let (Some(prefix), Some(next)) = (shortened_prefix, next_body) {
                let lower = self.normal_row(next);
                let owners: Vec<_> = (prefix..rows.start).filter_map(|index| {
                    let source = self.normal_row(index);
                    source.split_edits().iter().any(|edit| !source.split_edit_restored(edit)
                        && lower.split_edits().iter().any(|lower| (lower.first_row, lower.last_row) == (edit.first_row, edit.last_row)))
                        .then_some(source.id)
                }).collect();
                if !owners.is_empty() {
                    self.edit_recording_row(next, |row| {
                        for owner in owners { row.inherit_scroll_revision(owner); }
                    });
                }
            }
            // Keep the opposite edit linked for comparison. The surviving
            // tail itself was shortened even if that edit is later undone.
            let serial_replacement = has_scrolled_end && shortened_prefix.is_some();
            let linked_extent = next_body.map(|next| {
                if serial_replacement {
                    next + RecordingLine::through_end(next..end, |i| self.normal_row(*i).soft).count()
                } else { next + 1 }
            });
            let linked_tail = next_body.zip(linked_extent).filter(|&(next, stop)| shortens_successor && prefix.map_or(false, |index| {
                let row = self.normal_row(index);
                let tail = self.normal_row(stop - 1);
                !row.soft && row.has_pending_recording_split()
                    && rows.clone().filter(|&i| !self.normal_row(i).is_inserted_recording_row()).count() == 1
                    && (next..stop).any(|i| self.normal_row(i).split_edits().iter()
                        .any(|edit| edit.first_row == row.id && edit.last_row == tail.id))
            })).map(|(next, stop)| next..stop);
            if let Some(tail) = &linked_tail {
                if serial_replacement {
                    // A previously displaced replacement does not commit
                    // the revision still owned by this surviving end.
                    let owners: Vec<_> = tail.clone().filter_map(|i| {
                        let row = self.normal_row(i);
                        row.split_edits().iter().any(|edit| !row.split_edit_restored(edit)).then_some(row.id)
                    }).collect();
                    self.edit_recording_row(tail.start, |row| {
                        for owner in owners { row.inherit_scroll_revision(owner); }
                    });
                } else {
                    self.edit_recording_row(tail.start, Row::mark_shortened_submission);
                }
            }
            let isolated = next_body.filter(|_| linked_tail.is_none()).and_then(|next| {
                // The downward shift discarded the last replacement on the
                // upper side. The intervening gap still separates its neighbor.
                if cuts == [Some(first), Some(rows.start)] && (next > rows.end || has_scrolled_end)
                    && (first..rows.start).all(|index| self.normal_row(index).is_inserted_recording_row())
                {
                    return None;
                }
                let keeps_original_prefix = cuts[0].filter(|&cut| cut < rows.start)
                    .map_or(false, |cut| (cut..rows.start).any(|index| self.normal_row(index).has_recording_content()));
                if !shortens_successor || keeps_original_prefix
                    || (first..rows.start).any(|index| self.normal_row(index).has_pending_split_edit()) {
                    return None;
                }
                let stop = next + RecordingLine::through_end(next..end, |index| self.normal_row(*index).soft).count();
                // Retiring a restored owner does not sever another outstanding
                // edit that still spans the prefix and this surviving suffix.
                if (next..stop).any(|i| {
                    let owner = self.normal_row(i);
                    owner.split_edits().iter().any(|edit| edit.first_row == self.normal_row(first).id
                        && !owner.split_edit_restored(edit) && rows.clone().any(|j| {
                            self.normal_row(j).split_edits().iter().any(|other|
                                other.last_row == edit.last_row && (other.first_row == edit.first_row || self.normal_row(j).split_edit_restored(other)))
                        }))
                }) { return None; }
                (next..stop).any(|index| {
                    let row = self.normal_row(index);
                    row.has_pending_split_edit() && !row.has_pending_recording_split()
                }).then_some(next..stop)
            });
            let right = right.max(isolated.as_ref().map_or(right, |retained| retained.end));
            // A hard replacement and the inserted row retire independently
            // of an already submitted successor outside the scroll region.
            let right = if retires_insert_at_archived_boundary && next_body.map_or(false, |next| {
                (next..end).all(|i| self.normal_row(i).fully_submitted())
            }) { rows.end } else { right };
            if let Some(retained) = &isolated {
                keeps_replacement_link = false;
                // End the comparison on both edges of the gap. The retained
                // fragment still occupies its own display rows after shifting.
                for index in (first..rows.start).rev() {
                    let row = self.normal_row(index);
                    let inserted = row.is_inserted_recording_row();
                    if !row.soft && row.has_pending_recording_split() {
                        // Text on an independent inserted row settles only that row.
                        // Neither that output nor retiring blanks submits the archived prefix.
                        if index < self.history.len()
                            && rows.clone().all(|i| {
                                let retiring = self.normal_row(i);
                                retiring.is_inserted_recording_row() || !retiring.has_retirement_text(false)
                            })
                        { break; }
                        self.edit_recording_row(index, Row::finish_recording_split_link);
                    }
                    if !inserted { break; }
                }
                for index in rows.end..retained.start {
                    self.edit_recording_row(index, Row::finish_recording_split_link);
                }
            }
            let keeps_isolated_comparison = serial_replacement && isolated.as_ref().map_or(false, |tail| {
                shortened_prefix.map_or(false, |prefix| {
                    let id = self.normal_row(prefix).id;
                    tail.clone().any(|index| self.normal_row(index).split_edits().iter().any(|edit| edit.first_row == id))
                })
            });
            for index in (left..rows.start).chain(rows.end..right) {
                if independent_replacement { continue; }
                if serial_replacement && linked_tail.as_ref().map_or(false, |tail| tail.contains(&index))
                    || keeps_isolated_comparison && isolated.as_ref().map_or(false, |tail| tail.contains(&index))
                { continue; }
                let inherited_by_preceding_scope = has_scrolled_end && cuts[0]
                    .and_then(|cut| cut.checked_sub(1)).filter(|&preceding| preceding < first)
                    .map_or(false, |preceding| {
                        let source = self.normal_row(index).id;
                        let start = RecordingLine::start(preceding, |row| self.normal_row(row).recording_continues());
                        (start..=preceding).any(|row| self.normal_row(row).inherited_scroll_revisions().contains(&source))
                    });
                self.edit_recording_row(index, |row| {
                    if !row.is_inserted_recording_row()
                        && (isolated.as_ref().map_or(false, |retained| retained.contains(&index)) || !row.has_pending_split_edit())
                    {
                        if inherited_by_preceding_scope
                            || inherits_scroll_revision.as_ref().map_or(false, |(_, owners)| owners.contains(&row.id))
                            || !row.split_edits().is_empty() && row.split_edits().iter().all(|edit| row.split_edit_restored(edit))
                        {
                            row.mark_shortened_submission();
                        } else if !row.has_current_independent_end() {
                            row.reopen_split_body();
                        }
                    }
                });
            }
            if let Some(index) = shortened_prefix.filter(|_| !independent_replacement) {
                self.edit_recording_row(index, Row::mark_shortened_submission);
            }
            if let Some((prefix, owners)) = inherits_scroll_revision {
                self.edit_recording_row(prefix, |row| {
                    for owner in owners { row.inherit_scroll_revision(owner); }
                });
            }
            if let Some(prefix) = shortened_prefix.filter(|_| has_scrolled_end && !boundary
                && !(first..rows.start).any(|i| self.normal_row(i).has_pending_split_edit())) {
                if let Some(next) = next_body.filter(|_| {
                    (rows.end..end).all(|i| {
                        let row = self.normal_row(i);
                        row.is_inserted_recording_row() || row.fully_submitted()
                    })
                })
                {
                    self.finish_pending_recording_splits(prefix..next);
                    keeps_replacement_link = false;
                }
            }
        }
        let archived = self.history.len();
        let whole_line = rows == line_rows;
        let mut joins = Vec::new();
        let mut changed = false;
        let mut tabs = TextTabs::default();
        let settles_survivors = retires_revision && !replaces_split_body;
        let retires_changed_body = settles_survivors && rows.clone().any(|index| {
            let row = self.normal_row(index);
            !row.is_inserted_recording_row() && row.may_revise_submitted_text()
                && !(row.has_text_content() && row.wholly_replaces_split_body())
        });
        let mut commits_revision = false;
        let submitted_end = rows.end;
        let mut empty_wrap_end = 0;
        let mut recording_wrap = RecordingWrap::default();
        for index in rows.clone() {
            let row = self.normal_row(index);
            if whole_line && replay_line && (row.joins_submitted_line()
                || row.submitted.as_ref().map_or(false, |prior| prior.submission_joins().next().is_some()))
            {
                joins.push(index);
            }
            let row_end = self.recording_output_end(index, line_rows.clone(), line,
                scoped_continuations.as_deref(), erased_tail, &mut empty_wrap_end, &mut recording_wrap);
            tabs.joined = row.split_tab_to_join(
                row_end,
                (index + 1..submitted_end).map(|next| self.normal_row(next)),
                replay_line,
            );
            let independent_submission = !row.soft && row.submitted.as_ref().map_or(false, |prior| prior.fragment_end == FragmentEnd::Independent) || replay_line && index > first
                && row.finalized_recording() && row.fully_submitted() && row.split_body().is_none()
                && self.normal_row(index - 1).is_inserted_recording_row();
            let mut submit_row = |row: &mut Row| {
                let output_start = self.text_log.bytes.len();
                let owns_revision = settles_survivors && !row.is_inserted_recording_row() && !(row.has_text_content() && row.wholly_replaces_split_body());
                let detached = row.submitted.as_ref().map_or(false, |prior| prior.end_kind.detached());
                let padding = row.detached_padding(0..row_end).pop();
                if replay_line && !row.is_inserted_recording_row() && !independent_submission {
                    row.reset_submission();
                }
                let changed = submit(row, row_end, boundary, scoped_continuations.is_some(), &mut self.text_log, &mut self.position,
                    &self.unicode, self.ambiguous, &mut tabs);
                commits_revision |= owns_revision && self.text_log.bytes.len() != output_start;
                if let Some(gap) = padding.filter(|_| changed) {
                    // The replacement snapshot can consume the join that excluded this padding.
                    row.recorded_wrap_padding = gap.start as u16..gap.end as u16;
                }
                if detached {
                    // An edited or first-time submission keeps its outgoing
                    // separation at the end of the replacement snapshot.
                    row.submitted.get_or_insert_with(RecordedRow::default).detach_tail();
                }
                if boundary && index + 1 == end {
                    if let Some(prior) = &mut row.submitted {
                        prior.finalized = true;
                    }
                }
                changed
            };
            changed |= if index < archived {
                self.history.edit(index, submit_row)
            } else {
                submit_row(&mut self.screen[index - archived])
            };
        }
        if retires_revision && !replaces_split_body {
            // Only bytes emitted by this revision commit it. Inserted independent
            // rows have separate receipts, even when they retire in the same range.
            // A projected blank can emit nothing before a zero-width mark.
            // The surviving fragments keep their own newline boundaries.
            for surviving in [first..rows.start, rows.end..end] {
                let mut start = surviving.start;
                while start < surviving.end {
                    // Scroll has yet to move the rows. Assign the surviving
                    // revision at the boundaries that the move will cut.
                    let edge = cuts.into_iter().flatten().find(|&edge| start < edge && edge < surviving.end)
                        .unwrap_or(surviving.end);
                    let stop = (start..edge).find(|&index| self.normal_row(index).has_pending_recording_split())
                        .map_or(edge, |index| index + 1);
                    // Once part of the revision is written, every surviving
                    // fragment is owed. A fragment which still owns an edit
                    // can continue comparing against its original snapshot.
                    let owns_edit = !commits_revision && !boundary && (start..stop).any(|index| {
                        self.normal_row(index).may_revise_submitted_text()
                    });
                    let retains_mark_receipt = !commits_revision && !boundary && !retires_changed_body
                        && (start..stop).all(|index| !self.normal_row(index).has_recording_column_anchor())
                        && (start..stop).any(|index| !self.normal_row(index).format_views().is_empty());
                    // A separately finalized sibling already owns its body
                    // and end receipt. Submitting this part cannot reopen it.
                    let retains_independent_receipt = (start..stop).all(|index| self.normal_row(index).fully_submitted())
                        && self.normal_row(stop - 1).has_current_independent_end();
                    if retains_mark_receipt || retains_independent_receipt { start = stop; continue; }
                    if !owns_edit {
                        self.prepare_text_fragments(start..stop, first, line, &mut None);
                    }
                    if self.normal_row(stop - 1).has_pending_recording_split() {
                        self.edit_recording_row(stop - 1, Row::finish_pending_recording_split);
                    }
                    start = stop;
                }
            }
        }
        if changed {
            for index in joins {
                self.edit_recording_row(index, Row::clear_submission_joins);
            }
        }
        TextSubmission { changed, keeps_replacement_link }
    }
    fn text_line_bounds(&self, cursor: usize) -> (usize, usize) {
        let first = RecordingLine::start(cursor, |row| self.normal_row(row).recording_continues());
        let total = self.history.len() + self.screen.len();
        let end = cursor + RecordingLine::through_end(cursor..total, |index| self.normal_row(*index).recording_continues()).count();
        (first, end)
    }

    fn recording_context(&self) -> RecordingContext<'_> {
        RecordingContext { position: &self.position, unicode: &self.unicode, ambiguous: self.ambiguous }
    }

    fn recording_tail_finalized(&self, rows: Range<usize>) -> bool {
        let tail = rows.end - 1;
        let mut continuation_has_text = false;
        for index in rows.rev() {
            let row = self.normal_row(index);
            if index != tail && row.joins_submitted_line() { break; }
            if let Some(join) = row.last_interior_submission_join() {
                let has_suffix = continuation_has_text || row.recording_end(false) > join
                    || row.format_views().iter().enumerate().rev()
                        .take_while(|(_, mark)| mark.column as usize >= join)
                        .any(|(index, mark)| recording_item_key(mark.column as usize, false,
                            row.format_on_preceding_fragment(index), false) >= submission_join_key(join));
                return if has_suffix {
                    row.submitted.as_ref().unwrap().finalized_after_join(join)
                } else {
                    row.finalized_recording()
                };
            }
            if row.finalized_recording() {
                // An empty replacement for a separately received line has
                // its own ending, even when no body bytes will be emitted.
                let erased_body = !row.submission_is_current() && row.has_recorded_content() && !row.has_text_content();
                return !erased_body;
            }
            continuation_has_text = continuation_has_text || row.has_text_content();
        }
        false
    }

    fn record_line_feed(&mut self, crlf: bool) -> RecordingSplit {
        self.accept_equivalent_tab_edits();
        self.ensure_cursor();
        let cursor = self.history.len() + self.cursor_row;
        let (first, end) = self.text_line_bounds(cursor);
        let mut submitted = first..end;
        if (first..end).any(|index| {
            let row = self.normal_row(index);
            if row.state & ROW_RECORDING_BREAK != 0 {
                if index < cursor {
                    submitted.start = index + 1;
                } else {
                    submitted.end = submitted.end.min(index + 1);
                }
            }
            row.excluded
        }) {
            self.exclude_text_rows(first..end);
            return RecordingSplit::Inspect;
        }
        let position = (cursor, self.column + usize::from(self.wrap_pending));
        if submitted != (first..end) {
            if submitted.clone().all(|i| self.normal_row(i).is_inserted_recording_row()) {
                let last = submitted.end - 1;
                let finalized = self.recording_tail_finalized(submitted.clone());
                if self.submit_text_line(submitted.start, submitted.end, true) || !finalized {
                    self.edit_recording_row(last, |row| row.finalize_fragment(submitted.len() == 1));
                    self.append_recording_newline(crlf);
                }
                return RecordingSplit::PendingContinuation;
            }
            // Keep the comparison across the moved rows, but a received LF
            // belongs to the fragment between the surrounding scroll breaks.
            let line = self.inspect_recording_line(first..end);
            if !line.has_detached_join {
                let last = submitted.end - 1;
                let finalized = self.recording_tail_finalized(submitted.clone());
                // Once this fragment has received its own newline, its
                // snapshot travels with it. A later edit replaces that
                // snapshot even if the inserted neighbour has moved away.
                let independent = submitted.len() == 1 && (self.normal_row(last).submitted.as_ref()
                    .map_or(false, |prior| prior.fragment_end == FragmentEnd::Independent)
                    || submitted.start > first && self.normal_row(submitted.start - 1).is_inserted_recording_row());
                if independent && self.normal_row(last).has_current_independent_end()
                    || finalized && submitted.start > first && self.normal_row(submitted.start - 1).is_inserted_recording_row()
                    && submitted.clone().all(|i| self.normal_row(i).fully_submitted() && self.normal_row(i).split_body().is_none())
                { return RecordingSplit::KeepSnapshots; }
                let changed = if line.revised {
                    self.submit_text_range(first..end, submitted.clone(), &line, true, [None, None]).changed
                } else {
                    self.submit_text_line(submitted.start, submitted.end, true)
                };
                if !changed && finalized {
                    return RecordingSplit::KeepSnapshots;
                }
                if submitted.start > first && (!line.revised || self.normal_row(submitted.start - 1).is_inserted_recording_row()) {
                    // The local snapshot now owns this body and its newline.
                    // A later flush of the prefix must not compare them again.
                    self.edit_recording_row(submitted.start - 1, Row::finish_recording_split_link);
                }
                let single_fragment = submitted.len() == 1;
                let submitted_start = submitted.start;
                self.finish_pending_recording_splits(submitted);
                self.edit_recording_row(last, |row| row.finalize_fragment(single_fragment));
                if cursor != last {
                    if !self.normal_row(cursor).has_text_content() {
                        self.trim_preceding_recorded_gap(submitted_start..cursor);
                    }
                    self.edit_recording_row(cursor, |row| {
                        row.submitted.get_or_insert_with(RecordedRow::default).finalize_tail();
                    });
                }
                self.append_recording_newline(crlf);
                return RecordingSplit::KeepSnapshots;
            }
        }
        if let Some(mut scope) = self.recording_scope_at(first..end, position) {
            self.restore_matching_shifted_scope(&mut scope);
            resolve_scope_tab_spelling(&mut scope, |index| self.normal_row(index), self.recording_context());
            let submitted = self.finalize_recording_scope(cursor, &scope);
            if submitted {
                self.reopen_body_before_split_padding(first, cursor);
                self.append_recording_newline(crlf);
            }
            // If the wrap carries a pending revision in another record,
            // keep its saved comparison until that revision is submitted.
            if scope.columns.end.0 == cursor && scope.columns.end.1 != 0
                && self.has_pending_recording_continuation(first..end, cursor)
            {
                return RecordingSplit::PendingContinuation;
            }
            if cursor + 1 < end {
                if !self.normal_row(cursor).has_text_content() {
                    self.trim_preceding_recorded_gap(scope.columns.start.0..cursor);
                }
                let finalized_fragment = cursor + 1 < scope_rows(&scope.columns).end;
                let start = scope_columns(&scope.columns, cursor).start;
                // The next row now starts independently. Remove only padding
                // that was part of the old recording wrap.
                self.edit_recording_row(cursor, |row| {
                    let end = row.recording_end(false).max(row.format_views().last()
                        .map_or(0, |mark| mark.column as usize));
                    if let Some(prior) = &mut row.submitted {
                        if end >= start && prior.column_end() > end && usize::from(row.wrapped_columns) > end {
                            // This gap was included in the original submitted
                            // wrap. A later explicit space is new output.
                            row.recorded_wrap_padding = end as u16..row.wrapped_columns;
                            let mut trimmed = prior.without_scopes(&[end..usize::MAX], true);
                            if finalized_fragment { trimmed.finalize_tail(); }
                            *prior = trimmed;
                        }
                        if finalized_fragment && end == start {
                            prior.remember_submission_end(start, SubmissionEnd::FinalizedAfterFormat);
                        }
                    }
                });
            }
            return RecordingSplit::KeepSnapshots;
        }
        let finalized = self.recording_tail_finalized(first..end);
        let changed = self.submit_text_line(first, end, true);
        let closes_continuation = cursor + 1 < end;
        if closes_continuation {
            // Submission covers the logical body before LF changes its links.
            // Normalize its receipts for that split, including zero-width items.
            self.trim_preceding_recorded_gap(first..cursor + 1);
            // The cursor's LF will split this row from the continuation we just recorded.
            if let Some(prior) = &mut self.screen[self.cursor_row].submitted {
                prior.finalize_tail();
            }
        }
        if changed || !finalized {
            self.edit_recording_row(end - 1, |row| {
                row.submitted.get_or_insert_with(RecordedRow::default).finalize_tail();
            });
            self.append_recording_newline(crlf);
        }
        if closes_continuation { RecordingSplit::KeepSnapshots } else { RecordingSplit::Inspect }
    }

    fn trim_preceding_recorded_gap(&mut self, rows: Range<usize>) {
        // The split removes trailing blanks from the submitted comparison.
        // Keep their screen columns available to the next actual edit.
        for index in rows.rev() {
            self.edit_recording_row(index, |row| {
                let end = row.recording_end(false);
                let wrapped = usize::from(row.wrapped_columns);
                if end < wrapped && (row.fully_submitted() || row.submitted.as_ref().map_or(false, |prior| {
                    let comparison = prior.compare(row.items(wrapped));
                    !comparison.pending && !comparison.revised && !comparison.tab_shapes_changed
                })) {
                    row.trim_submitted_wrap_padding(end);
                }
            });
            if self.normal_row(index).has_recording_column_anchor() { break; }
        }
    }

    fn reopen_body_before_split_padding(&mut self, first: usize, cursor: usize) {
        // Closing the later fragment removes the old padding from the
        // earlier body's snapshot. Reflow can place the padding on the
        // body's last row or on a continuation of its own.
        let preceding = (first..cursor).rev().find(|&index| {
            let row = self.normal_row(index);
            !row.is_inserted_recording_row() || row.has_recording_content()
        });
        if let Some(padding) = preceding {
            let row = self.normal_row(padding);
            let live_end = row.recording_end(false);
            let prefix = if row.last_interior_submission_join().is_some() {
                Some(padding)
            } else if !row.has_text_content() && padding > first
                && self.normal_row(padding - 1).last_interior_submission_join().is_some()
            {
                Some(padding - 1)
            } else { None };
            if let Some(prefix) = prefix.filter(|_| row.has_pending_recording_split()
                && live_end < usize::from(row.wrapped_columns) && row.submitted.as_ref().map_or(false, |prior| {
                    prior.column_end() > live_end && prior.items_from(live_end).all(|item| item.text == [u16::from(b' ')])
                }))
            {
                self.edit_recording_row(prefix, |row| row.reopen_recording_columns(&[0..usize::MAX]));
                self.edit_recording_row(padding, Row::finish_pending_recording_split);
            }
        }
    }

    fn split_with_saved_records(&self, rows: Range<usize>, cursor: usize) -> RecordingSplit {
        if self.has_pending_recording_continuation(rows, cursor) {
            RecordingSplit::PendingContinuation
        } else {
            RecordingSplit::KeepSnapshots
        }
    }

    fn has_pending_recording_continuation(&self, rows: Range<usize>, cursor: usize) -> bool {
        self.normal_row(cursor).recording_continues()
            && self.recording_scope_at(rows, (cursor, self.columns))
                .map_or(false, |neighbor| neighbor.pending || neighbor.revised || neighbor.tab_shapes_changed)
    }

    fn recording_scope_at(&self, rows: Range<usize>, (cursor, column): RecordingPoint) -> Option<ScopeState> {
        let joins = |index| self.normal_row(index).submitted.as_ref().filter(|prior| prior.has_detached_join);
        let first = (rows.start..=cursor).rev().find_map(|index| {
            let limit = if index == cursor { column + 1 } else { usize::MAX };
            joins(index).and_then(|prior| {
                let boundaries = prior.boundaries_from(0);
                let past = boundaries.partition_point(|boundary| (boundary.column as usize) < limit);
                boundaries[..past].iter().rfind(|boundary| boundary.width & DETACHED_SUBMISSION_JOIN != 0)
                    .map(|boundary| (index, boundary.column as usize))
            })
        });
        let past = (cursor..rows.end).find_map(|index| {
            let start = if index == cursor { column + 1 } else { 0 };
            joins(index).and_then(|prior| prior.recording_joins_from(start)
                .find_map(|(column, detached)| detached.then_some((index, column))))
        });
        if first.is_none() && past.is_none() { return None; }
        let columns = first.unwrap_or((rows.start, 0))..past.unwrap_or((rows.end, 0));
        Some(inspect_recording_scope(columns, |index| self.normal_row(index)))
    }

    fn finalize_recording_scope(&mut self, cursor: usize, scope: &ScopeState) -> bool {
        let last = scope_rows(&scope.columns).end - 1;
        if scope.finalized && !scope.revised && !scope.pending {
            if scope.tab_shapes_changed { self.accept_scope_tab_spelling(scope); }
            if cursor < last {
                self.edit_recording_row(cursor, |row| {
                    row.submitted.get_or_insert_with(RecordedRow::default).finalize_tail();
                });
            }
            return false;
        }
        self.invalidate_retiring_prefix_at(scope.columns.start.0);
        let joins_original_row = scope_rows(&scope.columns).any(|index| !self.normal_row(index).is_inserted_recording_row());
        let mut changed = false;
        let mut tabs = TextTabs::default();
        for index in scope.columns.start.0..=last {
            let columns = scope_columns(&scope.columns, index);
            let row = self.normal_row(index);
            let row_end = row.recording_end(scope.continues_at(index));
            tabs.joined = row.split_tab_to_join(row_end,
                (index + 1..=last).map(|next| self.normal_row(next)), scope.revised);
            let mut encoder = TextEncoder { position: &mut self.position, unicode: &self.unicode,
                ambiguous: self.ambiguous, output: Some(&mut self.text_log) };
            let mut submit = |row: &mut Row| {
                if joins_original_row && row.has_text_content() { row.state &= !ROW_INSERTED_RECORDING_ROW; }
                if scope.revised && scope.finalized && !scope.shortened
                    && row.can_replace_recording_columns(row_end, columns.clone())
                {
                    return row.revise_recording_columns_in_place(row_end, columns.clone(), &mut tabs, &mut encoder);
                }
                if scope.revised { row.reopen_recording_columns(std::slice::from_ref(&columns)); }
                row.submit_recording_columns(row_end, columns.clone(), &mut tabs, &mut encoder)
            };
            changed |= if index < self.history.len() {
                self.history.edit(index, submit)
            } else {
                submit(&mut self.screen[index - self.history.len()])
            };
        }
        if cursor < last {
            self.edit_recording_row(cursor, |row| {
                row.submitted.get_or_insert_with(RecordedRow::default).finalize_tail();
            });
        }
        if changed || scope.revised || !scope.finalized {
            self.edit_recording_row(last, |row| {
                let prior = row.submitted.get_or_insert_with(RecordedRow::default);
                if scope.columns.end.1 != 0 {
                    prior.remember_submission_end(scope.columns.end.1, SubmissionEnd::Finalized);
                } else if scope.last_content != Some(last) {
                    let start = scope_columns(&scope.columns, last).start;
                    // A finalized empty fragment has its own boundary at
                    // column zero or on the right side of an interior join.
                    prior.remember_submission_end(start, SubmissionEnd::FinalizedAfterFormat);
                } else {
                    prior.finalize_tail();
                }
            });
            return true;
        }
        false
    }

    fn accept_scope_tab_spelling(&mut self, scope: &ScopeState) {
        for index in scope_rows(&scope.columns) {
            let columns = scope_columns(&scope.columns, index);
            self.edit_recording_row(index, |row| row.accept_recording_tab_spelling(columns));
        }
    }

    fn restore_matching_shifted_scope(&mut self, scope: &mut ScopeState) {
        let rows = scope_rows(&scope.columns);
        if !scope.revised || !scope.finalized || scope.shortened || rows.len() != 1 { return; }
        let index = rows.start;
        let columns = scope_columns(&scope.columns, index);
        self.edit_recording_row(index, |row| {
            if row.restore_matching_recording_columns(row.recording_end(false), columns) {
                scope.revised = false;
                scope.pending = false;
            }
        });
    }

    fn append_recording_newline(&mut self, crlf: bool) {
        if self.retiring_prefix.tab_spelling {
            self.retiring_prefix = RetiringPrefix::default();
        }
        if crlf {
            self.text_log.append(&[13]);
            self.position.append(13, &self.unicode, self.ambiguous);
        }
        self.text_log.append(&[10]);
        self.position.append(10, &self.unicode, self.ambiguous);
    }
    fn next_tab(&self, column: usize) -> usize {
        next_tab_stop(column, self.columns, &self.tab_stops)
    }

    fn capture_position(&self, save_wrap: bool) -> SavedPosition {
        let normal_screen = self.parked.is_none();
        let saved = SavedPosition {
            row: self.cursor_row,
            column: self.column,
            wrap_pending: save_wrap && self.wrap_pending,
            archived: None,
            archive_lost: false,
            normal_screen,
        };
        if normal_screen {
            let mut anchor = self.reflow_cursor();
            anchor.wrap_pending &= save_wrap;
            self.position_after_reflow(saved, Some(anchor))
        } else {
            saved
        }
    }

    fn restore_position(&mut self, saved: SavedPosition) {
        self.settle_interrupted_cluster_redraw();
        self.clear_archived_anchors();
        self.cluster_row = 0;
        if self.parked.is_none() && saved.normal_screen {
            let resolved = self.resolve_saved_position(saved);
            let cursor = resolved.unwrap_or_else(|| saved.screen_anchor(self.history.len()));
            self.place_reflow_cursor(cursor, resolved.is_some());
        } else {
            self.cursor_row = saved.row.min(self.screen_rows - 1);
            self.column = saved.column.min(self.columns - 1);
            self.wrap_pending = saved.wrap_pending && self.column == self.columns - 1;
        }
        if self.origin {
            self.cursor_row = self.cursor_row.clamp(self.margin_top, self.margin_bottom);
        }
    }

    fn save_cursor(&mut self, charset: Charset) {
        self.saved_cursor = self.capture_cursor(charset);
        self.keep_redraw_prefix_current();
    }

    fn capture_cursor(&self, charset: Charset) -> SavedCursor {
        SavedCursor {
            position: Some(self.capture_position(true)),
            style: self.style,
            origin: self.origin,
            auto_wrap: self.auto_wrap,
            charset,
        }
    }

    fn restore_cursor(&mut self, source: &mut Source, saved: SavedCursor) {
        self.style = saved.style;
        self.origin = saved.origin;
        self.auto_wrap = saved.auto_wrap;
        source.charset = saved.charset;
        self.restore_position(saved.position.unwrap_or_default());
    }

    fn reset(&mut self, charset: &mut Charset, hard: bool) {
        self.settle_interrupted_cluster_redraw();
        self.clear_archived_anchors();
        self.inserted_gaps = Default::default();
        self.erased_prefix = None;
        self.erased_tab_suffix = None;
        self.visible_continuation = None;
        self.positioned_space = None;
        self.layout_epoch = self.layout_epoch.wrapping_add(1);
        self.cluster_row = 0;
        self.style = Style::default();
        self.insert = false;
        self.origin = false;
        self.line_feed_returns = false;
        self.application_cursor = false;
        self.application_keypad = false;
        self.auto_wrap = true;
        self.wrap_pending = false;
        self.margin_top = 0;
        self.margin_bottom = self.screen_rows - 1;
        self.saved_cursor = SavedCursor::default();
        self.saved_position = None;
        self.cursor_visible = true;
        if hard {
            self.retiring_prefix = RetiringPrefix::default();
            if self.parked.is_some() && self.logging.unwrap_or(0) & 1 != 0 {
                self.capture_terminal(true);
            }
            self.flush_alternate_cr();
            self.parked = None;
            self.alternate = None;
            self.normal_return = None;
            self.screen.clear();
            let row = self.new_row();
            self.screen.push_back(row);
            self.history.clear(None);
            self.cursor_row = 0;
            self.column = 0;
            self.cursor_shape = 0;
            self.cursor_blink = true;
            self.bracketed_paste = false;
            self.mouse_tracking = 0;
            self.mouse_sgr = false;
            self.mouse_generation = self.mouse_generation.wrapping_add(1);
            self.tab_stops = DEFAULT_TABS;
            self.sources
                .iter_mut()
                .for_each(|source| source.charset = Charset::default());
            *charset = Charset::default();
        }
    }

    fn take_page(&mut self) -> Page {
        Page {
            screen: std::mem::take(&mut self.screen),
            row: self.cursor_row,
            column: self.column,
            wrap: self.wrap_pending,
            columns: self.columns,
            rows: self.screen_rows,
            offscreen_cursor: self.offscreen_cursor.take(),
        }
    }

    fn use_page(&mut self, page: Page) {
        self.screen = page.screen;
        self.cursor_row = page.row;
        self.column = page.column;
        self.wrap_pending = page.wrap;
        self.offscreen_cursor = page.offscreen_cursor;
    }

    fn select_screen(&mut self, source: &mut Source, mode: u32, enable: bool) -> Result<(), i32> {
        if enable && self.observe && self.active_source < 2 {
            self.observations.push(ReceiveObservation {
                scalar: 0,
                flags: 4,
            });
        }
        if self.parked.is_some() == enable {
            self.keep_redraw_prefix_current();
            return Ok(());
        }
        if self.logging.unwrap_or(0) & 1 != 0 {
            self.capture_terminal(true);
        }
        self.settle_interrupted_cluster_redraw();
        self.cluster_row = 0;
        self.archived_cluster = None;
        if enable {
            if self.logging.unwrap_or(0) & 2 != 0 {
                self.flush_normal_text();
            }
            if mode == 1049 {
                self.normal_return = Some(self.capture_cursor(source.charset));
                self.alternate = None;
            }
            self.parked = Some(self.take_page());
            if let Some(alternate) = self.alternate.take() {
                let old_columns = alternate.columns;
                let changed =
                    alternate.columns != self.columns || alternate.rows != self.screen_rows;
                self.use_page(alternate);
                if changed {
                    self.clip_alternate(old_columns, self.columns, self.screen_rows);
                }
            } else {
                let row = self.new_row();
                self.screen.push_back(row);
                self.cursor_row = 0;
                self.column = 0;
                self.wrap_pending = false;
            }
        } else {
            let parked = self.parked.as_ref().unwrap();
            let return_state = if mode == 1049 { self.normal_return } else { None };
            let auto_wrap = return_state.map_or(self.auto_wrap, |saved| saved.auto_wrap);
            let height_changed = parked.rows != self.screen_rows;
            let planned = if parked.columns != self.columns {
                let active = parked.offscreen_cursor.unwrap_or(CursorAnchor {
                    row: self.history.len() + parked.row,
                    column: parked.column,
                    wrap_pending: parked.wrap,
                });
                Some(reflow::normal(
                    self,
                    &parked.screen,
                    self.reflow_cursors(active, auto_wrap),
                    None,
                    self.columns,
                )?)
            } else {
                None
            };
            self.flush_alternate_cr();
            let normal = self.parked.take().unwrap();
            self.alternate = if mode == 1047 {
                None
            } else {
                Some(self.take_page())
            };
            self.use_page(normal);
            if let Some(saved) = return_state {
                self.normal_return = None;
                self.style = saved.style;
                self.origin = saved.origin;
                self.auto_wrap = saved.auto_wrap;
                source.charset = saved.charset;
            }
            if let Some(planned) = planned {
                self.apply_reflow(planned, self.columns, self.screen_rows);
            } else if height_changed {
                self.resize_normal_height(self.screen_rows);
            }
        }
        self.inserted_gaps = Default::default();
        self.erased_prefix = None;
        self.erased_tab_suffix = None;
        self.visible_continuation = None;
        self.positioned_space = None;
        self.layout_epoch = self.layout_epoch.wrapping_add(1);
        Ok(())
    }

    fn escape(&mut self, source: &mut Source, command: Escape) -> Result<(), i32> {
        match command {
            Escape::Index(left) => self.move_down(left, self.non_submitting_recording_split()),
            Escape::ReverseIndex => {
                self.settle_interrupted_cluster_redraw();
                self.clear_archived_anchors();
                self.cluster_row = 0;
                self.wrap_pending = false;
                match reverse_index_row(self.cursor_row, self.margin_top) {
                    Some(row) => self.cursor_row = row,
                    None => self.scroll_region(self.margin_top, self.margin_bottom, 1, true, RowShift::Scroll),
                }
            }
            Escape::Save => self.save_cursor(source.charset),
            Escape::Restore => self.restore_cursor(source, self.saved_cursor),
            Escape::Tab => {
                self.tab_stops[self.column / 64] |= 1 << (self.column % 64);
                self.keep_redraw_prefix_current();
            }
            Escape::Keypad(application) => {
                self.application_keypad = application;
                self.keep_redraw_prefix_current();
            }
            Escape::Reset => self.reset(&mut source.charset, true),
            Escape::Designate(slot, graphics) => {
                source.charset.designate(slot, graphics);
                self.keep_redraw_prefix_current();
                return Ok(());
            }
        }
        Ok(())
    }

    fn csi(&mut self, source: &mut Source, command: Csi) -> Result<(), i32> {
        if command.preserves_recorded_cells() {
            self.keep_redraw_prefix_current();
        }
        if let Csi::Reply(reply) = command {
            if self.receive_only { return Ok(()); }
            use std::io::Write;
            let length_at = self.replies.len();
            self.replies.push(0);
            match reply {
                Reply::Status => self.replies.extend_from_slice(b"\x1b[0n"),
                Reply::Attributes => self.replies.extend_from_slice(b"\x1b[?1;2c"),
                Reply::Position(private) => {
                    let prefix = if private { "?" } else { "" };
                    write!(
                        self.replies,
                        "\x1b[{}{};{}R",
                        prefix,
                        self.cursor_row as isize
                            - if self.origin {
                                self.margin_top as isize
                            } else {
                                0
                            }
                            + 1,
                        self.column + 1
                    )
                    .map_err(|_| 3)?;
                }
            }
            self.replies[length_at] = (self.replies.len() - length_at - 1) as u8;
            return Ok(());
        }
        if let Csi::CursorStyle(style) = command {
            self.cursor_shape = match style {
                3 | 4 => 1,
                5 | 6 => 2,
                _ => 0,
            };
            self.cursor_blink = matches!(style, 0 | 1 | 3 | 5);
        } else if matches!(command, Csi::Rendition) {
            if !apply_sgr(&source.parameters, &mut self.style) {
                return Ok(());
            }
        } else if let Csi::Modes(modes, set, _) = command {
            for mode in modes.into_iter().flatten() {
                match mode {
                    Mode::Wrap => {
                        self.auto_wrap = set;
                        if !set {
                            self.wrap_pending = false;
                            if let Some(cursor) = &mut self.offscreen_cursor {
                                cursor.wrap_pending = false;
                            }
                        }
                        self.keep_redraw_prefix_current();
                    }
                    Mode::Cursor => {
                        self.cursor_visible = set;
                        self.keep_redraw_prefix_current();
                    }
                    Mode::Paste => {
                        self.bracketed_paste = set;
                        self.keep_redraw_prefix_current();
                    }
                    Mode::Newline => {
                        self.line_feed_returns = set;
                        self.keep_redraw_prefix_current();
                    }
                    Mode::Insert => {
                        self.insert = set;
                        self.keep_redraw_prefix_current();
                    }
                    Mode::ApplicationCursor => {
                        self.application_cursor = set;
                        self.keep_redraw_prefix_current();
                    }
                    Mode::Mouse(tracking) => {
                        self.mouse_tracking = if set { tracking } else { 0 };
                        self.mouse_generation = self.mouse_generation.wrapping_add(1);
                        self.keep_redraw_prefix_current();
                    }
                    Mode::MouseCoordinates => {
                        self.mouse_sgr = set;
                        self.mouse_generation = self.mouse_generation.wrapping_add(1);
                        self.keep_redraw_prefix_current();
                    }
                    Mode::Screen(mode) => self.select_screen(source, mode, set)?,
                    Mode::Origin => {
                        self.settle_interrupted_cluster_redraw();
                        self.clear_archived_anchors();
                        self.origin = set;
                        self.cursor_row = if set { self.margin_top } else { 0 };
                        self.column = 0;
                        self.cluster_row = 0;
                        self.wrap_pending = false;
                    }
                    Mode::SaveCursor => {
                        if set {
                            self.save_cursor(source.charset);
                        } else {
                            self.restore_cursor(source, self.saved_cursor);
                        }
                    }
                }
            }
            return Ok(());
        } else if matches!(command, Csi::Reset) {
            self.reset(&mut source.charset, false);
        } else if let Csi::Edit(edit) = command {
            if !self.apply_edit(edit) {
                return Ok(());
            }
        }
        Ok(())
    }
    fn apply_edit(&mut self, edit: Edit) -> bool {
        let (top, bottom) = if self.origin {
            (self.margin_top, self.margin_bottom)
        } else {
            (0, self.screen_rows - 1)
        };
        match edit {
            Edit::Position { row, column } => {
                if let Some(row) = row { self.cursor_row = (top + row).min(bottom); }
                if let Some(column) = column { self.column = column.min(self.columns - 1); }
            }
            Edit::Move { rows, columns, line_start } => {
                self.cursor_row = relative_cursor_coordinate(self.cursor_row, rows, (top, bottom));
                self.column = if line_start { 0 }
                    else { relative_cursor_coordinate(self.column, columns, (0, self.columns - 1)) };
            }
            Edit::EraseRow(range) => {
                self.settle_interrupted_cluster_redraw();
                self.invalidate_retiring_prefix_at(self.history.len() + self.cursor_row);
                self.clear_archived_anchors();
                self.cluster_row = 0;
                self.ensure_cursor();
                let (start, end) = range.columns(self.column, self.columns);
                self.erase_recording_cells(start, end);
                self.settle_restored_recording_splits(self.history.len() + self.cursor_row);
                return true;
            }
            Edit::EraseScreen(EraseRange::All) => {
                self.settle_interrupted_cluster_redraw();
                self.invalidate_retiring_prefix_at(self.history.len());
                self.clear_archived_anchors();
                self.cluster_row = 0;
                while self.screen.len() < self.screen_rows {
                    let row = self.new_row();
                    self.screen.push_back(row);
                }
                for row in &mut self.screen {
                    row.erase(0, self.columns, self.style.erase(), self.content_stamp);
                }
                for row in 0..self.screen.len() {
                    self.settle_restored_recording_splits(self.history.len() + row);
                }
                return true;
            }
            Edit::EraseScreen(range) => {
                self.settle_interrupted_cluster_redraw();
                let first = if range == EraseRange::After { self.cursor_row } else { 0 };
                self.invalidate_retiring_prefix_at(self.history.len() + first);
                self.ensure_cursor();
                let last = if range == EraseRange::Before { self.cursor_row + 1 } else { self.screen.len() };
                for (offset, row) in self.screen.range_mut(first..last).enumerate() {
                    let (start, end) = if first + offset == self.cursor_row {
                        range.columns(self.column, self.columns)
                    } else {
                        (0, self.columns)
                    };
                    row.erase(start, end, self.style.erase(), self.content_stamp);
                }
                for row in first..last {
                    self.settle_restored_recording_splits(self.history.len() + row);
                }
            }
            Edit::ClearScrollback => {
                if self.parked.is_none() {
                    self.retiring_prefix = RetiringPrefix::default();
                    let removed = self.history.len();
                    self.offscreen_cursor = self.offscreen_cursor.and_then(|mut cursor| {
                        cursor.row = cursor.row.checked_sub(removed)?;
                        Some(cursor)
                    });
                    if let Some(saved) = &mut self.saved_position { saved.discard_archive(); }
                    if let Some(saved) = &mut self.saved_cursor.position { saved.discard_archive(); }
                    self.archived_cluster = None;
                    self.history.clear(self.screen.front_mut());
                }
                return true;
            }
            Edit::EraseCells(count) => {
                self.settle_interrupted_cluster_redraw();
                self.invalidate_retiring_prefix_at(self.history.len() + self.cursor_row);
                self.ensure_cursor();
                let end = self.column + count.min(self.columns - self.column);
                self.erase_recording_cells(self.column, end);
                self.settle_restored_recording_splits(self.history.len() + self.cursor_row);
            }
            Edit::ShiftCells { count, insert } => {
                self.settle_interrupted_cluster_redraw();
                let index = self.history.len() + self.cursor_row;
                self.invalidate_retiring_prefix_at(index);
                self.ensure_cursor();
                let row = &mut self.screen[self.cursor_row];
                if self.column < row.tab_extent() && row.has_submission() && row.tab_comparison_column().is_none()
                    && self.position.known {
                    row.set_tab_comparison_column(Some((self.position.column % 8) as u8));
                }
                let row = &self.screen[self.cursor_row];
                let wrap_extent = row.wrapped_columns.max(row.recorded_wrap_padding.end);
                let keeps_wrap = row.soft && row.trimmed_wrap_padding()
                    && self.columns < usize::from(row.reflow_padding_width)
                    && (self.column < row.text_end() || !insert && row.text_end() == 0 && row.has_submission()
                        && row.recorded_wrap_padding.contains(&(self.column as u16)))
                    && self.screen.get(self.cursor_row + 1).map_or(false, |next| {
                        next.trimmed_wrap_padding() && next.recorded_wrap_padding.start == 0
                            && !next.recorded_wrap_padding.is_empty()
                    }) || !insert && row.soft && self.columns < usize::from(row.reflow_padding_width)
                        && row.cells.get(self.column).map_or(false, |cell| cell.width == 0)
                        && row.cells.get(self.column + count).map_or(false, |cell| cell.width == 2)
                        && self.screen.get(self.cursor_row + 1).and_then(|next| next.cells.first())
                            .map_or(false, |cell| cell.width == 1 && cell.length == 1);
                let shifts_promoted_gap = row.soft && row.promoted_wrap_padding() && self.column < row.text_end()
                    && (row.recorded_wrap_padding.contains(&(self.column as u16))
                        || self.column < usize::from(row.recorded_wrap_padding.start)
                            && self.columns >= usize::from(row.reflow_padding_width));
                let moves_content = self.column < row.text_end() || row.has_items_in(self.column..self.columns);
                let shifts_tab = row.soft && row.promoted_wrap_padding() && (self.columns >= usize::from(row.reflow_padding_width)
                    || !insert && self.column + count < self.columns && row.tabs.iter().any(|tab| usize::from(tab.start) < self.column && self.column < usize::from(tab.end)))
                    && self.column < row.tab_extent() && wrap_extent as usize == self.columns;
                let tab_before_anchor = shifts_tab && !insert && self.columns < usize::from(row.reflow_padding_width)
                    && self.screen.get(self.cursor_row + 1).map_or(false, |next| {
                        next.cells.iter().any(|cell| cell.anchors_wrap_padding)
                    });
                let deletes_wide_prefix = !insert && row.soft && self.columns < usize::from(row.reflow_padding_width)
                    && row.text_end() > self.column
                    && (row.text_end() <= self.column + count + 1
                        || row.text_end() == self.column + count + 2
                            && row.cells.get(row.text_end() - 1).map_or(false, |cell| {
                                cell.width == 1 && row.text(*cell) == [32]
                            }))
                    && (row.cells.get(self.column + count).map_or(false, |cell| cell.width == -1)
                        || count >= 2 && row.cells.get(self.column).map_or(false, |cell| cell.width == 2))
                    && self.screen.get(self.cursor_row + 1).map_or(false, |next| {
                        next.cells.first().map_or(false, |cell| cell.width == 1 && next.text(*cell) == [32])
                    });
                let preserves_anchored_columns = (!insert || self.column + 1 == self.columns) && row.soft && row.trimmed_wrap_padding()
                    && self.screen.get(self.cursor_row + 1).and_then(|next| next.cells.first())
                        .map_or(false, |cell| cell.anchors_wrap_padding)
                    && ((self.column + 1 == self.columns || self.column + count >= self.columns
                            && self.screen[self.cursor_row + 1].cells[0].width == 1) && row.cells.get(self.column).map_or(false, |c| c.width == 1 && row.text(*c) == [32])
                        || self.column == 0 && row.cells.first().map_or(false, |c| c.width == 2 && c.width as usize == self.columns));
                let continues_previous = !insert && index != 0 && self.normal_row(index - 1).recording_continues();
                let shortened = self.shift_cursor_cells(count.min(self.columns - self.column), insert, continues_previous);
                if keeps_wrap || shifts_promoted_gap || shifts_tab {
                    let row = &mut self.screen[self.cursor_row];
                    row.wrapped_columns = wrap_extent;
                    let live = row.recording_end(false) as u16;
                    // The mark precedes the cell at its column. Preserve that
                    // slot when moving the omitted suffix behind the live body.
                    let edge_mark = row.format_views().last().map_or(false, |mark| mark.column == u32::from(live));
                    let omitted = live + u16::from(shifts_promoted_gap && edge_mark && live < wrap_extent);
                    row.recorded_wrap_padding = if tab_before_anchor {
                        wrap_extent..wrap_extent
                    } else {
                        omitted..wrap_extent
                    };
                    row.set_promoted_wrap_padding(false);
                    if !shifts_promoted_gap || row.has_recording_content() || row.has_submission() {
                        row.mark_shortened_submission();
                    }
                }
                if deletes_wide_prefix {
                    let row = &mut self.screen[self.cursor_row];
                    row.wrapped_columns = wrap_extent;
                    row.recorded_wrap_padding = wrap_extent.saturating_sub(count as u16)..wrap_extent;
                    row.mark_shortened_submission();
                }
                if preserves_anchored_columns {
                    let row = &mut self.screen[self.cursor_row];
                    row.wrapped_columns = wrap_extent;
                    row.recorded_wrap_padding = wrap_extent..wrap_extent;
                }
                if shortened { self.edit_recording_row(index - 1, Row::mark_shortened_submission); }
                if !insert && moves_content { self.restore_promoted_wrap_padding(); }
                self.settle_restored_recording_splits(index);
                if self.parked.is_none() {
                    self.pending_tab_rows.set(self.cursor_row, self.screen[self.cursor_row].has_pending_tab_context());
                }
            }
            Edit::ShiftRows { count, shift, down } => {
                let top = if shift == RowShift::LineEdit { self.cursor_row } else { self.margin_top };
                if !(self.margin_top..=self.margin_bottom).contains(&top) {
                    self.keep_redraw_prefix_current();
                    return true;
                }
                self.scroll_region(top, self.margin_bottom, count, down, shift);
            }
            Edit::Margins { top, bottom } => {
                let bottom = match scroll_margin_bottom(top, bottom, self.screen_rows) {
                    Some(bottom) => bottom,
                    None => {
                        self.keep_redraw_prefix_current();
                        return false;
                    }
                };
                self.margin_top = top;
                self.margin_bottom = bottom;
                self.cursor_row = if self.origin { top } else { 0 };
                self.column = 0;
            }
            Edit::MoveTabs { count, forward } => {
                self.column = move_tab_stops(self.column, count, forward, self.columns, &self.tab_stops);
            }
            Edit::ClearTab => {
                self.tab_stops[self.column / 64] &= !(1 << (self.column % 64));
                self.keep_redraw_prefix_current();
                return true;
            }
            Edit::ClearTabs => {
                self.tab_stops = [0; 16];
                self.keep_redraw_prefix_current();
                return true;
            }
            Edit::SavePosition => {
                self.saved_position = Some(self.capture_position(false));
                self.keep_redraw_prefix_current();
                return true;
            }
            Edit::RestorePosition => {
                if let Some(saved) = self.saved_position {
                    self.restore_position(saved);
                } else {
                    self.keep_redraw_prefix_current();
                }
                return true;
            }
        }
        self.settle_interrupted_cluster_redraw();
        self.clear_archived_anchors();
        self.cluster_row = 0;
        self.wrap_pending = false;
        true
    }

    fn accept_equivalent_tab_edits(&mut self) {
        if self.logging != Some(2) || self.parked.is_some() { return; }
        let mut cursor = 0;
        let history = self.history.len();
        loop {
            let archived = if cursor < history && self.history.has_pending_tabs() {
                self.history.next_revision_row(cursor)
            } else { None };
            let index = match archived.or_else(|| self.pending_tab_rows.next(cursor.saturating_sub(history)).map(|row| history + row)) {
                Some(index) if index < history + self.screen.len() => index,
                _ => break,
            };
            cursor = index + 1;
            if !self.normal_row(index).has_pending_tab_context() {
                if index >= history { self.pending_tab_rows.set(index - history, false); }
                continue;
            }
            let (first, end) = self.text_line_bounds(index);
            let line = self.inspect_recording_line(first..end);
            if !line.has_detached_join && !line.revised && line.tab_shapes_changed {
                self.restore_text_prefix(first, end, &line);
                // The accepted revision and the original comparison basis
                // survive output from unrelated bodies and inverse edits.
                for index in first..end {
                    self.edit_recording_row(index, |row| {
                        row.accept_recording_tab_spelling(0..usize::MAX);
                        row.wrap_padding_flags &= !UNSUBMITTED_TAB_LAYOUT;
                    });
                    if index >= history { self.pending_tab_rows.set(index - history, false); }
                }
            }
            // A genuinely different body stays unresolved. Visiting an
            // already-covered independent ending must not discard its receipt.
            cursor = end.max(cursor);
        }
    }
    pub fn screen_state(&self) -> ScreenState {
        let flags = (self.cursor_visible as u32)
            | ((self.parked.is_some() as u32) << 1)
            | ((self.application_cursor as u32) << 2)
            | ((self.application_keypad as u32) << 3)
            | ((self.bracketed_paste as u32) << 4);
        let mouse_tracking = self.mouse_tracking | ((self.mouse_sgr as u32) << 31);
        let mut hash = DefaultHasher::new();
        (
            self.layout_epoch,
            self.cursor_row,
            self.column,
            flags,
            self.cursor_shape,
            mouse_tracking,
            self.mouse_generation,
        )
            .hash(&mut hash);
        for row in &self.screen {
            (row.id, row.revision).hash(&mut hash);
        }
        ScreenState {
            layout_epoch: self.layout_epoch,
            revision: hash.finish() as i32,
            columns: self.columns as i32,
            rows: self.screen_rows as i32,
            cursor_row: self.cursor_row as i32,
            cursor_column: self.column as i32,
            flags,
            cursor_shape: self.cursor_shape,
            mouse_tracking,
            mouse_generation: self.mouse_generation,
        }
    }

    pub fn screen_row(&self, row: u32, first: u32, end: u32) -> Result<Option<ScreenRowView>, i32> {
        if row as usize >= self.screen_rows || first >= end || end as usize > self.columns {
            return Err(1);
        }
        let row = match self.screen.get(row as usize) {
            Some(row) => row,
            None => return Ok(None),
        };
        let first = if row
            .cells
            .get(first as usize)
            .map_or(false, |cell| cell.width < 0)
        {
            first - 1
        } else {
            first
        };
        let begin_format = row.format_views().partition_point(|mark| mark.column < first);
        let end_format = row.format_views().partition_point(|mark| {
            mark.column < end || (end as usize == self.columns && mark.column == end)
        });
        let cells =
            &row.cells[(first as usize).min(row.cells.len())..(end as usize).min(row.cells.len())];
        let formats = &row.format_views()[begin_format..end_format];
        Ok(Some(ScreenRowView {
            id: row.id,
            revision: row.revision,
            cells: cells.as_ptr(),
            arena: row.arena.as_ptr(),
            formats: formats.as_ptr(),
            cell_count: cells.len() as u32,
            format_count: formats.len() as u32,
            first,
            end,
        }))
    }

    pub fn snapshot_copy_required(&self) -> u64 {
        // Per row: snapshot slot and string headers, compact and expanded cell
        // slots, and UTF-16 units in the arena, row text and expanded strings.
        let history = self.parked.is_none().then(|| self.history.iter());
        256 + history
            .into_iter()
            .flatten()
            .chain(self.screen.iter())
            .map(|row| {
                let columns = row.cells.len().max(row.display_blank_extent()) as u64;
                384 + columns * 158
                    + row.arena.len() as u64 * 6
                    + row.format_units() as u64 * 6
                    + if row.dirty() || !row.positions.is_empty() {
                        (columns + row.format_units() as u64) * size_of::<TextPosition>() as u64
                    } else { 0 }
            })
            .sum::<u64>()
    }

    pub fn snapshot(&mut self) -> Result<SnapshotView, i32> {
        self.invalidate_prepared();
        self.snapshots += 1;
        self.view_rows.clear();
        let mut previous = None;
        let history_size = if self.parked.is_none() {
            self.history.edit_rows(false, |row| {
                row.refresh_plain();
                normalize_row(row, &mut previous);
                self.view_rows.push(view(row));
            });
            self.history.len()
        } else {
            0
        };
        if let Some(first) = self.screen.front_mut() {
            if self.parked.is_some() {
                first.logical = LogicalPosition::start(first.id);
            }
        }
        for row in &mut self.screen {
            row.refresh_plain();
            normalize_row(row, &mut previous);
            self.view_rows.push(view(row));
        }
        let empty = history_size == 0
            && self.screen.len() == 1
            && self.screen[0].cells.is_empty()
            && !self.screen[0].contains_recordable_text();
        self.update_accounting();
        Ok(SnapshotView {
            rows: self.view_rows.as_ptr(),
            row_count: if empty {
                0
            } else {
                self.view_rows.len() as u32
            },
            cursor_row: (history_size + self.cursor_row) as i32,
            cursor_column: self.column as i32,
            columns: self.columns as i32,
            screen_rows: self.screen_rows as i32,
            screen_start: history_size as i32,
            flags: (if self.cursor_visible { 1 } else { 0 })
                | (if self.cursor_blink { 2 } else { 0 })
                | (if self.parked.is_some() { 4 } else { 0 }),
            cursor_shape: self.cursor_shape,
            mouse_tracking: self.mouse_tracking | ((self.mouse_sgr as u32) << 31),
            mouse_generation: self.mouse_generation,
        })
    }
    pub fn creation_required(columns: usize, rows: usize, retained: usize) -> u64 {
        // VecDeque may round to a power-of-two allocation on older Rust toolchains.
        let row_capacity = (retained + 1).next_power_of_two() + (rows + 1).next_power_of_two() + 4;
        (size_of::<Self>() + row_capacity * size_of::<Row>() + columns * 80 + 128 * 1024
            + history::Scrollback::recording_index_required(retained)) as u64
    }
    pub fn set_limit(&mut self, limit: u64) -> Result<(), i32> {
        if limit < self.quota {
            return Err(1);
        }
        self.limit = limit;
        Ok(())
    }
    fn invalidate_prepared(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.prepared.valid = false;
    }

    fn restore_promoted_wrap_padding(&mut self) -> bool {
        let index = self.history.len() + self.cursor_row;
        if self.screen[self.cursor_row].positioned_wrap_anchors.retains_following()
            && self.screen[self.cursor_row].recording_continues()
            && self.screen.get(self.cursor_row + 1).map_or(false, Row::preserves_preceding_columns) {
            return false;
        }
        if self.screen[self.cursor_row].recording_continues()
            && !self.screen[self.cursor_row].promoted_wrap_padding()
            && self.screen[self.cursor_row].tabs.is_empty()
            && self.screen[self.cursor_row].has_positioned_graphic(0..usize::from(self.screen[self.cursor_row].recorded_wrap_padding.start))
            && !self.screen[self.cursor_row].recorded_wrap_padding.is_empty()
            && self.screen[self.cursor_row].submitted.as_ref().map_or(false, |prior| prior.check_restoration)
            && self.screen.get(self.cursor_row + 1).map_or(false, |next| next.cells.first()
                .map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding && next.text(*cell) != [32])) {
            self.screen[self.cursor_row].set_promoted_wrap_padding(true);
            return false;
        }
        let preceding = index > 0 && (self.cursor_row > 0 || self.history.has_trimmed_wraps())
            && self.normal_row(index - 1).promoted_wrap_padding();
        let current = &self.screen[self.cursor_row];
        // Reflow can include a positioned survivor inside the saved interval.
        // It still owns those columns after the neighbouring edit is erased.
        if current.trimmed_wrap_padding() && current.tabs.is_empty() && current.has_positioned_graphic(
            usize::from(current.recorded_wrap_padding.start)..usize::from(current.recorded_wrap_padding.end)) {
            self.screen[self.cursor_row].set_promoted_wrap_padding(true);
            return false;
        }
        let last = current.graphics.extent().saturating_sub(1);
        let last = last.saturating_sub(usize::from(current.cells.get(last).map_or(false, |cell| cell.width == -1)));
        if (preceding || current.promoted_wrap_padding()) && current.cells.get(last).map_or(false, |cell| cell.width > 0 && current.text(*cell) == [32]
            && current.submitted.as_ref().map_or(false, |prior| prior.matches_cell(last, current.text(*cell), cell.width as usize))) {
            return false;
        }
        // A positioned prefix owns the columns before it, not the temporary
        // gap before an unpositioned suffix sharing its reflowed display row.
        // Release only that row's interval; retain the preceding projection.
        if current.promoted_wrap_padding() && current.recorded_wrap_padding.start > 0
            && current.recorded_wrap_padding.start < current.recorded_wrap_padding.end
            && usize::from(current.recorded_wrap_padding.end) <= self.columns
            && current.tabs.first()
                .map_or(true, |tab| tab.start >= current.recorded_wrap_padding.end)
            && current.format_views().get(current.format_views().partition_point(|mark|
                mark.column <= u32::from(current.recorded_wrap_padding.start)))
                .map_or(true, |mark| mark.column >= u32::from(current.recorded_wrap_padding.end))
            && !(current.recording_continues() && self.screen.get(self.cursor_row + 1).map_or(false, Row::preserves_preceding_columns))
            && current.has_positioned_graphic(0..usize::from(current.recorded_wrap_padding.start))
            && !current.has_positioned_graphic(usize::from(current.recorded_wrap_padding.start)..current.cells.len())
        {
            self.screen[self.cursor_row].set_promoted_wrap_padding(false);
            return true;
        }
        // A surviving received item retains the preceding logical columns.
        // A glyph replacing a tab slot retains that tab's projection instead;
        // erasing the final such anchor must still release the obsolete gap.
        if preceding && (current.preserves_preceding_columns() || last > 0
            && !current.recorded_wrap_padding.contains(&(last as u16))
            && !(current.recorded_wrap_padding.start == 0 && usize::from(current.recorded_wrap_padding.end) == last)
            && self.normal_row(index - 1).submitted.as_ref().map_or(false, |prior|
                prior.column_end() >= usize::from(self.normal_row(index - 1).recorded_wrap_padding.end))
            && current.submitted.as_ref().map_or(false, |prior|
                prior.matches_cell(last, current.text(current.cells[last]), current.cells[last].width.max(0) as usize)))
            && current.cells.get(last).map_or(false, |cell| cell.width > 0
                && !cell.blank.replaced_tab_slot()) {
            return false;
        }
        if self.screen[self.cursor_row].promoted_wrap_padding() && self.screen[self.cursor_row].recording_continues()
            && self.screen.get(self.cursor_row + 1).map_or(false, |next| {
                let comparison = next.compare_submission(next.recording_end(next.soft));
                comparison.pending || comparison.revised
            })
        { return false; }
        // Removing the last continuation item invalidates its temporary
        // projection even when that item was submitted before the erase.
        // Submission coverage is handled separately below.
        if preceding && !current.has_text_content() && current.tabs.is_empty() {
            self.edit_retained_row(index - 1, |prior| {
                prior.wrap_padding_flags &= !STABLE_WRAP_PROJECTION;
            });
        }
        let anchored_prefix = preceding && {
            let prior = self.normal_row(index - 1);
            let last = prior.graphics.extent().saturating_sub(1);
            let last = last.saturating_sub(usize::from(prior.cells.get(last).map_or(false, |cell| cell.width == -1)));
            prior.preserves_preceding_columns()
                && prior.cells.get(last).map_or(false, |cell| cell.width > 0 && prior.text(*cell) != [32])
        };
        let interval_end = if preceding {
            let prior = self.normal_row(index - 1);
            let padding = &prior.recorded_wrap_padding;
            let interior = prior.cells.iter().take(usize::from(padding.end))
                .enumerate().skip(usize::from(padding.start)).rev()
                .find(|(_, cell)| cell.width > 0)
                .map(|(column, cell)| column + cell.width as usize);
            // Only a positioned survivor beyond the interval owns its gap.
            // An unchanged continuation glyph can share the same display row
            // without acquiring the temporary input's logical columns.
            let positioned = prior.cells.iter().take(prior.graphics.extent()).enumerate().skip(usize::from(padding.end)).rev()
                .find(|(_, cell)| cell.width > 0 && cell.anchors_wrap_padding)
                .map(|(column, cell)| column + cell.width as usize);
            interior.max(positioned)
        } else { None };
        let row = &mut self.screen[self.cursor_row];
        let promoted = row.promoted_wrap_padding();
        if !(preceding || promoted) { return false; }
        row.set_promoted_wrap_padding(false);
        // Geometry is independent of whether the removed continuation was
        // already submitted. An empty continuation or an unpositioned leading
        // glyph no longer needs the temporary projection of the previous gap.
        let head = if row.recorded_wrap_padding.start == 0 {
            let last = row.graphics.extent().saturating_sub(1);
            let unchanged = row.cells.get(last).map_or(false, |cell| cell.width > 0
                && row.submitted.as_ref().map_or(false, |prior| prior.matches_cell(last, row.text(*cell), cell.width as usize)));
            usize::from(row.recorded_wrap_padding.end).min(if unchanged { last } else { usize::MAX })
        } else { 0 };
        let unpositioned_head = (interval_end.is_some() || anchored_prefix) && !row.preserves_preceding_columns()
            && (row.graphics.extent() == 0 || row.graphics.count() == 1
                && row.graphics.extent() == head + 1 && row.cells[head].width == 1
                && !row.cells[head].blank.replaced_tab_slot());
        if !unpositioned_head && row.compare_submission(row.recording_end(row.soft)) != RecordingComparison::default() {
            row.set_promoted_wrap_padding(promoted);
            return false;
        }
        if preceding {
            let columns = self.columns as u16;
            // A glyph beyond the interval does not own the gap inside it.
            if let Some(end) = interval_end {
                self.edit_retained_row(index - 1, |prior| {
                    // Restoring the continuation ends its temporary promotion.
                    // A width round trip may have stabilized that projection;
                    // let the surviving anchors determine the interval again.
                    prior.wrap_padding_flags &= !STABLE_WRAP_PROJECTION;
                    if end > usize::from(prior.recorded_wrap_padding.end) {
                        prior.recorded_wrap_padding.end = columns;
                    }
                    prior.recorded_wrap_padding.start = end as u16;
                    prior.set_promoted_wrap_padding(false);
                });
                return true;
            }
            self.edit_retained_row(index - 1, |prior| {
                prior.set_promoted_wrap_padding(false);
                if prior.text_end() > usize::from(prior.recorded_wrap_padding.end) {
                    let comparison = prior.compare_submission(prior.recording_end(true));
                    prior.set_promoted_wrap_padding((comparison.pending || comparison.revised)
                        && prior.has_positioned_graphic(usize::from(prior.recorded_wrap_padding.start)..prior.cells.len()));
                }
            });
        }
        true
    }

    fn erase_recording_cells(&mut self, requested_start: usize, requested_end: usize) {
        let row = &self.screen[self.cursor_row];
        let Range { start, end } = row.glyph_columns(requested_start, requested_end);
        let shortened_before = row.shortened_submission();
        let starts_line = self.cursor_row.checked_sub(1).and_then(|i| self.screen.get(i))
            .or_else(|| self.history.back()).map_or(true, |previous| !previous.soft);
        // Erased cells retain their display addresses. Once every column of a
        // projected leading fragment has been cleared, none of its former
        // display padding contributes to the surviving continuation.
        let tracks_erases = starts_line && row.soft && row.trimmed_wrap_padding();
        let cache = self.erased_prefix.filter(|p| p.row == row.id && p.revision == row.revision);
        if let Some(mut erased) = cache.filter(|p| p.end == self.columns && p.live == 0
            && !row.has_text_content() && row.tabs.is_empty()) {
            // An unchanged, fully cleared fragment already has resolved logical
            // columns. Reapplying its display erase must retain that resolution.
            let row = &mut self.screen[self.cursor_row];
            row.erase_glyphs(start..end, self.style.erase(), self.content_stamp, None);
            erased.revision = row.revision;
            self.erased_prefix = Some(erased);
            return;
        }
        let unchanged_projection = row.trimmed_wrap_padding() && !row.has_items_in(start..end)
            && (row.cells.get(start..end).map_or(false, |cells| cells.iter().all(|cell| cell.blank.erased()))
            || (row.promoted_wrap_padding() || end <= usize::from(row.recorded_wrap_padding.start)
                || start >= row.graphics.extent() && row.tabs.is_empty() && row.format_views().is_empty())
                && row.has_live_graphic());
        let mut prefix = cache.map_or(0, |p| p.end);
        let live = cache.map_or(0, |p| {
            let closed = (start..end.min(p.end)).filter(|&column|
                !row.cells.get(column).map_or(false, |cell| cell.blank.erased())).count();
            p.live.saturating_sub(closed)
        });
        if tracks_erases {
            while prefix < self.columns {
                if (start..end).contains(&prefix) { prefix = end; continue; }
                #[cfg(test)]
                ERASED_COLUMN_VISITS.with(|visits| visits.set(visits.get() + 1));
                if !row.cells.get(prefix).map_or(false, |cell| cell.blank.erased()) { break; }
                prefix += 1;
            }
        }
        let completes_clear = tracks_erases && live == 0 && prefix == self.columns && (start != 0 || end < self.columns);
        let extent = row.wrapped_columns.max(row.recorded_wrap_padding.end);
        let complete = completes_clear || start == 0 && end == self.columns;
        let continuation = self.screen.get(self.cursor_row + 1);
        let (first_graphic, first_character) = continuation.filter(|_| complete && tracks_erases).map_or((usize::MAX, usize::MAX), |next| {
            if let Some((id, revision, first, character)) = self.visible_continuation {
                if (id, revision) == (next.id, next.content_revision) { return (first, character); }
            }
            let first = next.cells.iter().position(|cell| cell.width > 0).unwrap_or(usize::MAX);
            let character = (first < next.cells.len()).then_some(first)
                .and_then(|i| next.cells[i..].iter().position(|cell| cell.width > 0 && next.text(*cell) != [32]).map(|offset| i + offset))
                .unwrap_or(usize::MAX);
            self.visible_continuation = Some((next.id, next.content_revision, first, character));
            (first, character)
        });
        let continuation_text = self.columns < usize::from(row.reflow_padding_width) && first_graphic != usize::MAX;
        let leads_tab = complete && tracks_erases && continuation.and_then(|next| next.tabs.first())
            .map_or(false, |tab| usize::from(tab.start) <= first_graphic);
        // A tab in the next fragment retains its file column when the cleared
        // display row used to wrap short. Reflow carries the physical-only
        // suffix with its cells even while a mark occupies the margin.
        let restored_width = if leads_tab && row.cells.last().map_or(false, |cell| cell.blank.beyond_wrap()) {
            Some(row.cells.iter().rposition(|cell| !cell.blank.beyond_wrap()).map_or(0, |i| i + 1) as u16)
        } else { None }.filter(|&width| first_graphic != usize::MAX
            || continuation.and_then(|next| next.tabs.first()).map_or(false, |tab| tab.start <= width));
        let projected_mark = cache.map_or(false, |p| p.projected_mark)
            || tracks_erases && row.promoted_wrap_padding() && !row.format_views().is_empty();
        if unchanged_projection {
            // Empty erasure changes no recording positions, but contributes
            // to a later complete erase of this physical fragment.
            let row = &mut self.screen[self.cursor_row];
            row.erase_glyphs(start..end, self.style.erase(), self.content_stamp, None);
            if tracks_erases {
                self.remember_erased_prefix(start..end, prefix, live, projected_mark);
            }
            return;
        }
        let wide_after_continuation = complete && continuation.map_or(false, |next| {
            next.soft && usize::from(next.display_wrap_columns) + 1 == self.columns
                && self.screen.get(self.cursor_row + 2).and_then(|row| row.cells.first())
                    .map_or(false, |cell| cell.width == 2)
        });
        let continuation_reaches_margin = wide_after_continuation
            || continuation.and_then(|next| next.cells.get(self.columns - 1)).map_or(false, |cell| cell.width != 0);
        let last_graphic_at_margin = completes_clear && projected_mark && continuation_reaches_margin;
        // A received leading space remains recordable on its own. Keep the
        // preceding display span only when the continuation also has a margin anchor.
        let addressed_continuation = continuation.filter(|_| first_character < self.columns && continuation_reaches_margin)
            .and_then(|next| next.cells.get(first_graphic))
            .map_or(false, |cell| cell.anchors_wrap_padding && first_graphic < first_character);
        let following_tab_part = leads_tab && continuation.map_or(false, |next| next.soft && next.recording_continues());
        let tab_tail_anchor = following_tab_part && !continuation_reaches_margin && RecordingLine::through_end(
            self.screen.iter().skip(self.cursor_row + 2), |next| next.soft && next.recording_continues())
            .take_while(|next| !next.is_inserted_recording_row())
            .any(|next| if first_graphic == usize::MAX {
                !next.positioned_wrap_anchors.is_empty() || next.cells.first()
                    .map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding)
            } else { next.has_recording_column_anchor() });
        let tab_before_wrapped_graphic = leads_tab && (continuation_reaches_margin || tab_tail_anchor) && first_graphic < self.columns;
        let addressed_after_tab = tab_tail_anchor && first_graphic == usize::MAX;
        let anchored_margin = continuation_text
            && (addressed_continuation || continuation.map_or(false, |next| leads_tab || !next.recorded_wrap_padding.is_empty()))
            && (addressed_continuation || tab_before_wrapped_graphic || projected_mark && first_character == usize::MAX
                || row.format_views().iter().any(|mark| mark.column as usize + 2 >= self.columns
                || leads_tab || first_character == first_graphic || row.promoted_wrap_padding()
                || first_character < self.columns && first_graphic > 0));
        let last_tab_before_mark = !starts_line && !row.tabs.is_empty() && row.trimmed_wrap_padding()
            && row.submitted.is_some() && continuation.map_or(false, |next| next.format_views().first().map_or(false, |m| m.column == 0));
        let anchored_next_mark = !starts_line && row.soft && row.trimmed_wrap_padding()
            && self.columns < usize::from(row.reflow_padding_width) && continuation.map_or(false, |next|
                next.format_views().first().map_or(false, |mark| mark.column == 0)
                    && next.cells.first().map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding));
        let revision = (row.content_revision, row.tab_revision);
        let retained_leading_positions = self.visible_continuation.filter(|&(id, rev, first, character)| {
            row.id == id && row.content_revision == rev && (end <= first || start > character
                || start > first && end <= character)
        });
        let promoted_position = row.promoted_wrap_padding() && row.has_positioned_space_before(end, &mut self.positioned_space);
        let following_position = continuation.map_or(false, |next| next.preserves_preceding_columns()
            || promoted_position && next.has_live_graphic()
                && (next.cells.first().map_or(true, |cell| cell.width == 0)
                    || self.columns < usize::from(row.reflow_padding_width)
                        && next.format_views().first().map_or(true, |mark| mark.column != 0)));
        let inherited_position = following_position && (promoted_position || row.positioned_wrap_anchors.retains_following());
        // At the restored width, retain a gap only when erasing within its
        // projected interval. An earlier prefix edit can release that projection.
        let retained_following_position = row.soft && (self.columns < usize::from(row.reflow_padding_width)
            || self.columns == usize::from(row.reflow_padding_width) && end > usize::from(row.recorded_wrap_padding.start))
            && row.graphics.extent() > end
            && row.graphics.extent() < usize::from(extent)
            && row.cells.get(row.graphics.extent() - 1).map_or(false, |cell| cell.width != 0)
            && (row.submitted.as_ref().map_or(false, |prior| prior.column_end() >= usize::from(extent))
                || row.promoted_wrap_padding() && following_position)
            && continuation.map_or(false, Row::has_live_graphic) || inherited_position || following_position
            && row.text_end() < usize::from(extent) && !row.positioned_wrap_anchors.is_empty();
        let retained_space = retained_following_position && row.has_positioned_space_before(start, &mut self.positioned_space);
        let interior_graphic = !retained_space && retained_following_position && row.promoted_wrap_padding()
            && row.graphics.extent() > usize::from(row.recorded_wrap_padding.start)
            && row.cells.iter().take(start.min(row.graphics.extent()))
                .skip(usize::from(row.recorded_wrap_padding.start)).rev().any(|cell| cell.width > 0);
        let explicit_position_before_mark = (promoted_position || !starts_line) && row.soft && row.trimmed_wrap_padding()
            && row.has_positioned_space_before(end, &mut self.positioned_space);
        self.screen[self.cursor_row].positioned_wrap_anchors.set_retains_following(inherited_position);
        self.apply_recording_erase(requested_start, requested_end, start..end, starts_line);
        self.update_positioned_space_after_edit(revision.0, start..end);
        if let Some(follower) = &mut self.tab_follower {
            let row = &self.screen[self.cursor_row];
            if follower.row_id == row.id && follower.revision == revision.0 && (end <= follower.first || start >= follower.end) {
                follower.revision = row.content_revision;
            }
        }
        if explicit_position_before_mark {
            // Resolve the anchor after the edit, including the erase that
            // removes it. Intermediate erase order is not a position anchor.
            let survives = self.screen[self.cursor_row].has_positioned_space_before(end, &mut self.positioned_space);
            let previous = self.history.len() + self.cursor_row;
            let owned = self.screen[self.cursor_row].positioned_wrap_anchors.promotes_previous();
            if promoted_position && !survives && !following_position {
                let row = &mut self.screen[self.cursor_row];
                if row.text_end() <= usize::from(row.recorded_wrap_padding.start) {
                    row.set_promoted_wrap_padding(false);
                    row.positioned_wrap_anchors.set_promotes_previous(false);
                }
            } else if survives && !starts_line {
                if !self.normal_row(previous - 1).promoted_wrap_padding() {
                    self.screen[self.cursor_row].positioned_wrap_anchors.set_promotes_previous(true);
                    self.edit_retained_row(previous - 1, |row| row.set_promoted_wrap_padding(true));
                }
            } else if owned && previous != 0 && !following_position {
                self.screen[self.cursor_row].positioned_wrap_anchors.set_promotes_previous(false);
                self.edit_retained_row(previous - 1, |row| row.set_promoted_wrap_padding(false));
            }
        }
        if let Some((id, _, first, character)) = retained_leading_positions {
            self.visible_continuation = Some((id, self.screen[self.cursor_row].content_revision, first, character));
        }
        let row = &mut self.screen[self.cursor_row];
        let lost_last_item = (row.content_revision, row.tab_revision) != revision && row.tabs.is_empty()
            && (anchored_next_mark || last_tab_before_mark)
            && row.format_views().is_empty() && !row.has_live_graphic();
        if anchored_next_mark && lost_last_item {
            // The received glyph at the mark still anchors the entire preceding
            // physical wrap even after the last tab or wide glyph is erased.
            let row = &mut self.screen[self.cursor_row];
            row.wrapped_columns = self.columns as u16;
            row.recorded_wrap_padding = row.wrapped_columns..row.wrapped_columns;
            let previous = self.history.len() + self.cursor_row - 1;
            if self.normal_row(previous).soft && self.normal_row(previous).trimmed_wrap_padding() {
                self.edit_retained_row(previous, |row| row.set_promoted_wrap_padding(true));
            }
        } else if last_tab_before_mark && lost_last_item {
            let index = self.history.len() + self.cursor_row - 1;
            let previous = self.normal_row(index);
            if previous.soft && previous.promoted_wrap_padding()
                && previous.text_end() <= usize::from(previous.recorded_wrap_padding.start)
            { self.edit_retained_row(index, |row| row.set_promoted_wrap_padding(false)); }
        }
        if addressed_after_tab {
            // The erased row contributes no text. The tab-only continuation
            // still reaches the graphic addressed on a later fragment.
            let keeps_leading_width = self.screen.get(self.cursor_row + 2).and_then(|row| row.cells.first())
                .map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding);
            let row = &mut self.screen[self.cursor_row];
            row.wrapped_columns = extent;
            row.recorded_wrap_padding = if keeps_leading_width { extent } else { 0 }..extent;
            row.set_promoted_wrap_padding(false);
            let tab = &mut self.screen[self.cursor_row + 1];
            tab.wrapped_columns = tab.display_wrap_columns;
            tab.recorded_wrap_padding = tab.wrapped_columns..tab.wrapped_columns;
            tab.set_promoted_wrap_padding(false);
        } else if anchored_margin {
            // The mark anchored the preceding display columns before erasure.
            // Text in the next fragment still occupies its addressed column.
            let row = &mut self.screen[self.cursor_row];
            row.wrapped_columns = self.columns as u16;
            row.recorded_wrap_padding = row.wrapped_columns..row.wrapped_columns;
            row.set_promoted_wrap_padding(false);
        } else if completes_clear {
            let row = &mut self.screen[self.cursor_row];
            let leading_padding_erased = !continuation_text
                || last_graphic_at_margin;
            if (!leads_tab || wide_after_continuation) && leading_padding_erased
                && row.format_views().is_empty() && row.tabs.is_empty()
            {
                row.wrapped_columns = extent;
                row.recorded_wrap_padding = 0..extent;
                row.set_promoted_wrap_padding(false);
            }
        }
        if let Some(width) = restored_width.filter(|_| !addressed_after_tab && !anchored_margin && !wide_after_continuation) {
            let row = &mut self.screen[self.cursor_row];
            row.wrapped_columns = width;
            row.recorded_wrap_padding = width..width;
            row.set_promoted_wrap_padding(false);
        }
        if retained_following_position && self.screen[self.cursor_row].soft {
            let row = &mut self.screen[self.cursor_row];
            row.wrapped_columns = row.wrapped_columns.max(extent);
            if inherited_position { row.set_promoted_wrap_padding(true); }
            if retained_space || interior_graphic {
                row.recorded_wrap_padding = extent..extent;
                if !shortened_before && row.shortened_submission()
                    && row.compare_submission(row.recording_end(true)) == RecordingComparison::default() {
                    row.state &= !ROW_SHORTENED_SUBMISSION;
                }
            }
            // Keep the established padding projection: the surviving item
            // retains its position, not every display cell before it.
        }
        if tracks_erases {
            self.remember_erased_prefix(start..end, prefix, live, projected_mark);
        }
    }

    fn remember_erased_prefix(&mut self, columns: Range<usize>, end: usize, live: usize, projected_mark: bool) {
        let row = &mut self.screen[self.cursor_row];
        row.cells.resize_with(row.cells.len().max(columns.end), || CellView::blank(Style::default()));
        for cell in &mut row.cells[columns] { cell.blank.mark_erased(); }
        self.erased_prefix = Some(ErasedPrefix { row: row.id, revision: row.revision, end, live, projected_mark });
    }

    fn shift_cursor_cells(&mut self, width: usize, insert: bool, continues_previous: bool) -> bool {
        let row = &self.screen[self.cursor_row];
        let cleared = self.erased_prefix.filter(|p| p.row == row.id && p.revision == row.revision
            && self.column < p.end);
        let lost = cleared.map_or(0, |p| {
            let lost = if insert { (self.columns - width).max(self.column)..p.end }
                else { self.column..(self.column + width).min(p.end) };
            lost.filter(|&i| !row.cells.get(i).map_or(false, |c| c.blank.erased())).count()
        });
        let content_end = row.recording_end(false);
        let unpositioned_tail = if row.soft && row.recording_continues() && row.shift_reaches_body(self.column, content_end) {
            let mut mark = false;
            let mut positioned = false;
            for next in RecordingLine::through_end(self.screen.iter().skip(self.cursor_row + 1),
                |next| next.soft && next.recording_continues()).take_while(|next| !next.is_inserted_recording_row()) {
                mark |= !next.format_views().is_empty();
                positioned |= next.has_recording_cells()
                    || next.formats.as_ref().map_or(false, |formats| formats.positioned != 0);
                if positioned { break; }
            }
            mark && !positioned
        } else { false };
        let shortened = self.screen[self.cursor_row].shift_cells(
            self.column,
            width,
            self.columns,
            content_end,
            insert,
            self.style.erase(),
            self.content_stamp,
            continues_previous,
            unpositioned_tail,
        );
        if let Some(mut prefix) = cleared {
            let row = &self.screen[self.cursor_row];
            // The covered cells move with the edit. Inspect only slots
            // that entered or left the known prefix.
            prefix.live = prefix.live.saturating_sub(lost);
            if insert {
                prefix.end = (prefix.end + width).min(self.columns);
                prefix.live += (self.column..self.column + width)
                    .filter(|&i| !row.cells.get(i).map_or(false, |c| c.blank.erased())).count();
            } else {
                prefix.end = self.column.max(prefix.end.saturating_sub(width));
            }
            prefix.revision = row.revision;
            self.erased_prefix = Some(prefix);
        }
        shortened
    }

    fn update_positioned_space_after_edit(&mut self, revision: i64, changed: Range<usize>) {
        let row = &self.screen[self.cursor_row];
        if let Some((id, old, witness, checked)) = self.positioned_space {
            if id == row.id && old == revision {
                // Unchanged prefix cells retain their negative search result.
                // A changed witness is rediscovered only if it is still a space.
                let witness = if changed.contains(&witness) { usize::MAX } else { witness };
                self.positioned_space = Some((id, row.content_revision, witness, checked.min(changed.start)));
            }
        }
    }

    fn apply_recording_erase(&mut self, start: usize, end: usize, glyph: Range<usize>, starts_line: bool) {
        let row = &mut self.screen[self.cursor_row];
        let empty = !row.has_items_in(start..end);
        let preserves_submitted_gap = row.promoted_wrap_padding() && empty
            && row.submitted.as_ref().map_or(false, |prior| prior.complete)
            && row.recorded_wrap_padding.contains(&(start as u16)) && end <= usize::from(row.recorded_wrap_padding.end);
        let beyond_body = empty && row.promoted_wrap_padding() && row.fully_submitted() && start >= row.recording_end(false);
        let empty_before_margin_glyph = empty && row.soft && row.trimmed_wrap_padding() && !starts_line
            && end <= self.columns.saturating_sub(2)
            && row.cells.get(self.columns.saturating_sub(2)).map_or(false, |cell| cell.width == 2 && (cell.blank.beyond_wrap() || cell.anchors_wrap_padding))
            && {
                let margin = self.columns - 2;
                let graphic = row.margin_graphic_end(margin);
                let tab = row.tabs.partition_point(|t| usize::from(t.start) < margin);
                let mark = row.format_views().partition_point(|m| (m.column as usize) < margin);
                let first_empty = graphic.max(tab.checked_sub(1).map_or(0, |i| usize::from(row.tabs[i].end).min(margin)))
                    .max(mark.checked_sub(1).map_or(0, |i| row.format_views()[i].column as usize + 1));
                end >= first_empty
            };
        let emptied_margin = empty && row.soft && row.trimmed_wrap_padding() && row.wrapped_columns == 0
            && row.recorded_wrap_padding == (self.columns as u16..self.columns as u16);
        let blank_wrap = empty && row.soft && row.trimmed_wrap_padding() && row.fully_submitted()
            && row.text_end() == 0 && row.recorded_wrap_padding.is_empty();
        if empty_before_margin_glyph || emptied_margin || blank_wrap || preserves_submitted_gap || beyond_body || !row.soft && empty && start >= row.text_end()
            && row.submitted.as_ref().map_or(false, |prior| prior.complete) {
            row.erase_glyphs(glyph.clone(), self.style.erase(), self.content_stamp, None);
            return;
        }
        let row = &self.screen[self.cursor_row];
        let effective_end = glyph.end;
        let mut wrap_extent = row.wrapped_columns.max(row.recorded_wrap_padding.end);
        if row.cells.get(end - 1).map_or(false, |c| c.width > 0 && c.blank.after_tab()) {
            wrap_extent = wrap_extent.max(row.display_wrap_columns);
        }
        let next = self.screen.get(self.cursor_row + 1);
        let preserves_wrap_padding = row.soft && row.trimmed_wrap_padding()
            && self.columns < usize::from(row.reflow_padding_width)
            && row.text_end() <= effective_end && row.text_end() > start
            && next.map_or(false, |next| {
                next.trimmed_wrap_padding() && next.recorded_wrap_padding.start == 0
                    && !next.recorded_wrap_padding.is_empty()
            });
        let covered_tab_prefix = row.soft && row.trimmed_wrap_padding()
            && end == self.columns && row.text_end() <= start
            && row.tabs.iter().any(|tab| usize::from(tab.end) > start)
            && next.map_or(false, |next| {
                (self.columns < usize::from(row.reflow_padding_width) && row.fully_submitted()
                    && next.cells.first().map_or(false, |cell| cell.width > 0))
                    || (self.columns == usize::from(row.reflow_padding_width)
                        && next.fully_submitted() && row.text_end() == 0
                        && row.submitted.as_ref().map_or(false, |prior| {
                            prior.column_end() == start && prior.text.iter().all(|&unit| unit == 32)
                        }))
            });
        // A shifted tab can overlap the old explicit space or character at
        // the margin. Keep any remaining tab columns, but omit a tail whose
        // entire tab and saved character have been erased.
        let edited_tab_tail = row.soft && row.trimmed_wrap_padding()
            && self.columns == usize::from(row.reflow_padding_width) && end == self.columns
            && row.text_end() <= start && next.map_or(false, Row::fully_submitted)
            && row.submitted.as_ref().map_or(false, |prior| !prior.complete && prior.column_end() == end);
        let split_tab_tail = row.text_end() == 0 && row.soft && row.trimmed_wrap_padding()
            && self.columns == usize::from(row.reflow_padding_width) && end == self.columns
            && row.tabs.last().map_or(false, |tail| usize::from(tail.end) == end
                && (end - start > 1 && usize::from(tail.start) < start
                    || row.tabs.iter().any(|tab| tab.origin == tail.origin && tab.start < tail.start
                        && usize::from(tab.start) < start && usize::from(tail.start) >= start)));
        let tab_padding_start = row.tabs.last().filter(|tab| (edited_tab_tail || split_tab_tail) && usize::from(tab.end) == end)
            .map(|tab| if usize::from(tab.start) < start { start as u16 } else { 0 });
        let erases_shifted_tab = row.soft && row.trimmed_wrap_padding()
            && self.columns == usize::from(row.reflow_padding_width) && end == self.columns
            && row.text_end() == 0 && row.tabs.last().map_or(false, |tab| usize::from(tab.end) == end)
            && row.tabs.first().map_or(false, |tab| usize::from(tab.start) >= start)
            && next.map_or(false, Row::fully_submitted)
            && row.submitted.as_ref().map_or(false, |prior| !prior.complete && prior.text.iter().all(|&unit| unit == 32));
        let trims_tab_tail = row.soft && row.trimmed_wrap_padding() && row.text_end() != 0
            && end == self.columns && row.tabs.last().map_or(false, |tab| usize::from(tab.end) == end && usize::from(tab.start) < end);
        let unused_before_wide_wrap = row.soft && start + 1 == self.columns
            && row.cells.get(start).map_or(true, |cell| cell.width == 0)
            && next.and_then(|next| next.cells.first()).map_or(false, |cell| cell.width == 2);
        let before_wide_wrap = row.soft && usize::from(row.display_wrap_columns) + 1 == self.columns
            && next.and_then(|next| next.cells.first()).map_or(false, |cell| cell.width == 2);
        let next_revised = next.map_or(false, |r| r.has_cell_revision() && r.format_views().is_empty() && !r.fully_submitted());
        let continuation_at_margin = next.and_then(|r| r.cells.first())
            .map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding);
        let continuation_mark = next.map_or(false, |r| !r.format_views().is_empty());
        let edited_continuation = !unused_before_wide_wrap && row.promoted_wrap_padding()
            && row.recording_continues() && next.map_or(false, |next| {
            let comparison = next.compare_submission(next.recording_end(next.soft));
            comparison.pending || comparison.revised
        });
        let continuation_restored = next.map_or(false, Row::fully_submitted) && row.submitted.is_none()
            && self.cursor_row.checked_sub(1).and_then(|index| self.screen.get(index)).map_or(false, |previous|
                previous.soft && previous.promoted_wrap_padding() && previous.recorded_wrap_padding.end == previous.display_wrap_columns);
        let preserves_addressed_tail = !empty && row.soft && row.trimmed_wrap_padding() && !starts_line
            && self.columns < usize::from(row.reflow_padding_width)
            && next.map_or(false, |next| !next.positioned_wrap_anchors.is_empty());
        let row = &mut self.screen[self.cursor_row];
        let promoted = row.promoted_wrap_padding();
        // Erasing a submitted explicit space can shorten the current body
        // without extending the intrinsic wrap where that space was received.
        let space_before_margin_glyph = row.soft && end <= self.columns.saturating_sub(2)
            && row.cells.get(self.columns.saturating_sub(2)).map_or(false, |c| c.width == 2)
            && row.cells.get(start).map_or(false, |c| c.width == 1 && row.text(*c) == [32]);
        let wide_at_tab_end = row.cells.get(glyph.start).map_or(false, |c| c.width == 2)
            && row.tabs.last().map_or(false, |tab| usize::from(tab.end) == glyph.start);
        let short_recorded_wrap = space_before_margin_glyph || row.wrapped_columns < wrap_extent
            && (row.submitted.as_ref().map_or(false, |p| p.complete && p.column_end() == usize::from(row.wrapped_columns))
                || wide_at_tab_end)
            && row.cells.get(glyph.start).map_or(false, |cell| cell.width > 0 && (row.text(*cell) == [32]
                || cell.width == 2 && !row.tabs.is_empty() || effective_end > glyph.start + cell.width as usize
                || cell.width == 1 && row.text_end() == glyph.start + 1 && !cell.blank.replaced_tab_slot()
                || !row.tabs.last().map_or(false, |tab| usize::from(tab.end) == glyph.start)));
        // The glyph which clipped the tab determines the newly exposed span.
        // Empty cells included in the same ECH do not move its endpoint.
        // The displaced slot and the following glyph belong to the same
        // erase whether the following glyph is live or already erased.
        let clips_tab_slot = wide_at_tab_end && row.cells[glyph.start].blank.replaced_tab_slot();
        let submitted_slot = clips_tab_slot && row.submitted.as_ref().map_or(false, |prior|
            prior.complete && (glyph.start + 1..=glyph.start + 2).contains(&prior.column_end()));
        let follower = glyph.start + 2;
        let next_glyph = row.cells.get(follower).copied().filter(|_| follower < effective_end);
        let erased_follower = row.cells.get(follower).copied().filter(|cell| cell.blank.erased());
        let clipped_wide = row.tabs.last().map(|tab| usize::from(tab.end)).filter(|&column| {
            row.cells.get(column).map_or(false, |cell| cell.width == 2 && cell.blank.replaced_tab_slot())
        });
        let separated_follower = clipped_wide.filter(|column| glyph.contains(column)).map_or(false, |column| {
            let tab_changed = glyph.start < column;
            let was_submitted = row.submitted.as_ref().map_or(false, |prior| prior.complete
                && (column + 1..=column + 2).contains(&prior.column_end()));
            let follower = row.cells[column].blank;
            row.trimmed_wrap_padding() && (follower.separated_tab_follower_erased()
                || (tab_changed || was_submitted) && (follower.erased_tab_follower()
                    || row.display_wrap_columns > row.wrapped_columns
                        && row.cells.get(column + 2).map_or(true, |cell| cell.width == 0)
                        && row.cells.get(column + 3..effective_end.min(row.cells.len())).map_or(false, |cells| {
                            cells.iter().any(|cell| cell.width > 0)
                        })))
        });
        let clipped_prefix = clipped_wide.filter(|&column| !empty && column + 2 <= glyph.start
            && !row.cells[column].blank.erased_tab_follower());
        let cleared_tab_suffix = separated_follower || clips_tab_slot && (next_glyph.map_or(false, |cell| cell.width == 2)
            || erased_follower.map_or(false, |cell| cell.blank.wide_tab_tail())
            || submitted_slot && (next_glyph.map_or(false, |cell| cell.width > 0)
                || erased_follower.map_or(false, |cell| cell.blank.after_tab())));
        let exposes_display_suffix = clips_tab_slot && !submitted_slot && !cleared_tab_suffix
            && next_glyph.map_or(false, |cell| cell.width == 1 && cell.blank.after_tab())
            && row.trimmed_wrap_padding() && row.display_wrap_columns > row.wrapped_columns;
        let format_before_tab_follower = !empty && row.soft && row.trimmed_wrap_padding()
            && row.tabs.last().zip(row.format_views().last()).map_or(false, |(tab, mark)| {
                u32::from(tab.end) <= mark.column && (mark.column as usize) < glyph.start
            })
            && row.cells.get(glyph.start..effective_end.min(row.cells.len())).map_or(false, |cells| {
                cells.iter().enumerate().find(|(_, cell)| cell.width > 0).map_or(false, |(leading, cell)| {
                    let after = glyph.start + leading + cell.width as usize;
                    cell.blank.after_tab() && (cell.width == 2 || leading != 0 || after < effective_end
                        || after + 1 < usize::from(row.display_wrap_columns)
                        || row.cells.get(after).map_or(false, |next| next.blank.erased()))
                })
            });
        let exposed_tail = (!separated_follower && row.soft && row.display_wrap_columns > row.wrapped_columns && !continuation_mark).then(|| {
            let i = (glyph.start..effective_end.min(row.cells.len())).rev().find(|&i| row.cells[i].width > 0)?;
            let tail = i + row.cells[i].width as usize;
            let clipped_tab = (row.cells[i].width == 2
                || row.tabs.last().map_or(false, |tab| glyph.start >= usize::from(tab.end)
                    && i + 1 == tab.original_columns().end))
                && row.replaced_tab_cell_retains_projection(i)
                && row.tabs.last().map_or(false, |tab| usize::from(tab.start) < start && usize::from(tab.end) <= i);
            let outside_tab = row.cells[i].width == 2 && !row.cells[i].blank.replaced_tab_slot() && row.tabs.last().map_or(false, |tab|
                usize::from(tab.end) <= i && row.wrapped_columns >= tab.end);
            // A wide glyph beyond an untouched tab gap temporarily anchors
            // the display tail. Its erasure exposes that tail across reflow.
            let beyond_tab_gap = outside_tab && row.tabs.last().map_or(false, |tab|
                tab.end == row.wrapped_columns && usize::from(tab.end) < i && start >= usize::from(tab.end)
                    && row.format_views().last().map_or(true, |mark| mark.column < u32::from(tab.end)))
                && row.submitted.as_ref().map_or(true, |prior| !prior.complete);
            let restores_display_tail = !row.cells[i].inherited_tab_slot() && (!outside_tab || beyond_tab_gap) && row.cells[i].blank.after_tab()
                && row.cells.get(tail).map_or(false, |cell| cell.blank.after_tab() && cell.blank.display_only())
                && row.submitted.as_ref().map_or(true, |s| !s.complete || !s.finalized && s.column_end() >= tail);
            ((restores_display_tail || clipped_tab && row.cells.get(tail).map_or(false, |cell| cell.blank.display_only() || cell.blank.beyond_wrap()))
                && !row.format_views().iter().any(|mark| mark.column as usize >= tail)).then_some((tail, beyond_tab_gap))
        }).flatten();
        let marks = row.format_views();
        let mark_end = marks.partition_point(|mark| (mark.column as usize) < effective_end);
        let erased_format = mark_end.checked_sub(1).map(|i| marks[i].column as usize)
            .filter(|&column| column >= glyph.start);
        let erased_mark = erased_format.is_some();
        let tab_end = row.tabs.last().map(|tab| usize::from(tab.end));
        // Select from every erased mark. A later mark in the same erase
        // cannot hide the mark that describes the surviving tab boundary.
        let eligible_tab_end = tab_end.filter(|_| row.trimmed_wrap_padding());
        let erased_tab_mark = eligible_tab_end.and_then(|tab| {
            let first = marks.partition_point(|mark| (mark.column as usize) < tab.max(glyph.start));
            marks.get(first).map(|mark| mark.column as usize)
                .filter(|&column| column <= tab + 1 && column < effective_end)
        });
        let tab_end_mark = erased_tab_mark
            .or_else(|| eligible_tab_end.and_then(|tab| {
                let first = marks.partition_point(|mark| (mark.column as usize) < tab);
                marks.get(first).map(|mark| mark.column as usize)
            }))
            .zip(tab_end).filter(|&(mark, tab)| row.trimmed_wrap_padding() && (tab..=tab+1).contains(&mark))
            .map(|(mark, _)| mark);
        let mut erased_marked_wide = false;
        let marked_wide = tab_end_mark.and_then(|mark| {
            let wide = (mark..=mark + 1).find(|&column| row.cells.get(column).map_or(false, |cell| cell.width == 2));
            if glyph.contains(&mark) {
                erased_marked_wide = row.cells.get(mark..(mark + 2).min(row.cells.len())).map_or(false, |cells| {
                    cells.iter().any(|cell| cell.width == 0 && cell.blank.wide_tab_tail() && cell.blank.before_mark())
                });
                wide.map(|column| if glyph.contains(&column) { column } else { mark })
            } else {
                wide.filter(|column| glyph.contains(column))
            }
        });
        let replaced_tab_endpoint = tab_end.filter(|&column| row.cells.get(column).map_or(false, |cell| {
            cell.width == 0 && cell.blank.replaced_tab_slot() && !cell.blank.erased()
        }));
        let former_mark_anchor = erased_format.zip(tab_end).filter(|_| row.soft && row.trimmed_wrap_padding()).and_then(|(mark, tab)| {
            row.cells.get(tab..mark).and_then(|cells| cells.iter().rposition(|cell| cell.width > 0))
                .map(|offset| tab + offset).filter(|&column| {
                    column < glyph.start && column + 1 < mark
                        && row.cells[column].width == 1 && row.cells[column].blank.after_tab()
                        && row.text(row.cells[column]) != [32]
                })
        });
        let erase_revision = row.revision;
        let revision = (row.content_revision, row.tab_revision);
        let promoted_suffix = promoted && start > usize::from(row.recorded_wrap_padding.start)
            && (start < usize::from(row.recorded_wrap_padding.end)
                || row.soft && end == self.columns && start == usize::from(row.recorded_wrap_padding.end) + 1)
            && !edited_continuation
            && !(row.format_views().iter().any(|mark| mark.column as usize == effective_end)
                && row.cells.get(start - 1).map_or(false, |cell| row.text(*cell) != [32])
                && row.cells.get(start..end).map_or(false, |cells| cells.iter().any(|cell| cell.width == 2)))
            && row.cells.get(start - 1).map_or(false, |cell| cell.width > 0 && (row.text(*cell) == [32] || row.text_end() <= end))
            && !row.cells.get(start).map_or(false, |cell| cell.width == -1)
            && (end == self.columns || row.cells.get(start).map_or(true, |cell| cell.width == 0));
        let removes_projection_anchor = row.trimmed_wrap_padding() && !promoted
            && !row.recorded_wrap_padding.is_empty() && usize::from(row.recorded_wrap_padding.start) == end
            && row.cells.get(start).map_or(false, |cell| cell.blank.replaced_tab_slot() && cell.width == 1 && row.text(*cell) == [32])
            && row.format_views().iter().any(|mark| mark.column as usize > end)
            && row.tabs.is_empty();
        let projected_end = row.recorded_wrap_padding.end;
        let erases_wide_after_cut_tab = row.soft && row.cells.get(glyph.start).map_or(false, |cell| cell.width == 2)
            && row.tabs.last().map_or(false, |tab| {
                let end = usize::from(tab.end);
                end < glyph.start && end + 1 == usize::from(row.wrapped_columns)
                    && row.cells.get(end).map_or(false, |cell| cell.width == 0 && cell.blank.erased())
            });
        let erased_tab_tail = promoted && row.tabs.last().map_or(false, |tab|
            start < usize::from(tab.end) && end >= usize::from(tab.end))
            && effective_end >= row.recording_end(false) && effective_end < self.columns;
        let clears_after_erased_tab = (promoted || row.soft && row.display_wrap_columns > row.wrapped_columns
            && row.cells.get(start).map_or(false, |cell| cell.blank.beyond_wrap()))
            && row.tabs.last().map_or(true, |tab| usize::from(tab.end) <= start)
            && start > 0 && row.text_end() <= end
            && row.cells.get(start - 1).map_or(false, |c| c.width == 0 && c.blank.erased() && c.blank.beyond_wrap())
            && (erased_mark || row.cells.get(start).map_or(false, |c| c.width > 0));
        let erases_tab_anchor = !promoted && row.soft && row.trimmed_wrap_padding()
            && row.recorded_wrap_padding.start as usize == end
            && row.cells.get(start).map_or(false, |c| c.width == 1 && row.text(*c) == [32])
            && row.cells.iter().skip(end).any(|c| c.width > 0);
        let margin_glyph = self.columns.saturating_sub(2);
        let clears_projected_wide = !starts_line && row.soft && row.trimmed_wrap_padding() && effective_end == self.columns && start < self.columns && !next_revised
            && row.cells.get(margin_glyph).map_or(false, |cell| cell.width == 2 && (cell.blank.beyond_wrap() || continuation_restored));
        let submitted_interior = promoted && row.soft && row.fully_submitted() && row.has_items_in(start..end)
            && row.cells.get(glyph.start).map_or(false, |cell| cell.anchors_wrap_padding)
            && row.format_views().iter().any(|mark| mark.column < glyph.start as u32
                && !row.tabs.iter().any(|tab| u32::from(tab.start) >= mark.column && usize::from(tab.end) <= glyph.start));
        // An erased endpoint can shorten the tab and change the padding range.
        // Preserve omitted display slots before the tab independently of it.
        if erased_mark && !promoted && row.trimmed_wrap_padding() {
            if let Some(tab) = row.tabs.first() {
                let gap = usize::from(row.recorded_wrap_padding.start)..usize::from(row.recorded_wrap_padding.end.min(tab.start));
                if !gap.is_empty() {
                    row.cells.resize_with(row.cells.len().max(gap.end), || CellView::blank(Style::default()));
                    for cell in &mut row.cells[gap] {
                        if cell.width == 0 { cell.blank.set_display_only(true); }
                    }
                }
            }
        }
        // Keep the tab-to-mark relation when the boundary mark is erased
        // first. Each covered slot can then be removed in either order.
        let anchor = row.format_views().last().map(|mark| mark.column as usize);
        if row.trimmed_wrap_padding() && (row.submitted.is_some() || anchor == Some(effective_end)) {
            for tab in &row.tabs {
                if tab.intact() { continue; }
                let tab_start = usize::from(tab.start);
                let tab_end = usize::from(tab.end);
                if erased_mark && anchor.map_or(false, |mark| (start..end).contains(&mark) && tab_end <= mark) {
                    row.cells.resize_with(row.cells.len().max(tab_end), || CellView::blank(Style::default()));
                    for cell in &mut row.cells[tab_start..tab_end] {
                        if cell.width == 0 {
                            cell.blank.remember_mark();
                            if cell.blank.wide_tab_tail() { row.graphics.remember_erase_at_mark(); }
                        }
                    }
                }
                let cut = start.max(tab_start)..end.min(tab_end);
                if cut.is_empty() { continue; }

                row.cells.resize_with(row.cells.len().max(cut.end), || CellView::blank(Style::default()));
                for column in cut {
                    let cell = &mut row.cells[column];
                    if cell.width == 0 && (anchor.map_or(false, |mark| column < mark) || cell.blank.before_mark()) {
                        cell.blank.set_display_only(true);
                    }
                }
            }
        }
        let tab_anchor_at_margin = continuation_at_margin && self.columns.checked_sub(2)
            .and_then(|column| row.cells.get(column))
            .map_or(false, |cell| cell.width == 2 && cell.blank.replaced_tab_slot());
        let clipped_slot = row.cells.get(glyph.start).map_or(false, |c| c.width == 1 && c.blank.replaced_tab_slot())
            && row.tabs.last().map_or(false, |tab| usize::from(tab.end) == glyph.start);
        let row_glyph_erased = row.cells.get(glyph.start).map_or(false, |cell| cell.width > 0);
        let cuts_interior_tab = !continuation_at_margin && row.trimmed_wrap_padding() && self.columns >= usize::from(row.reflow_padding_width)
            && row.tabs.last().map_or(false, |tab| {
                let Range { start: origin, end } = tab.original_columns();
                // A direct wide glyph occupies two original slots. A later
                // replacement also retains the slot consumed by its predecessor.
                row.cells.get(glyph.clone()).map_or(false, |cells| cells.iter().enumerate().any(|(offset, cell)|
                    cell.width > 0 && glyph.start + offset >= origin && glyph.start + offset < end
                        && (cell.inherited_tab_slot() || cell.width == 2 && glyph.start + offset + 1 < end)))
                    && row.format_views().last().map_or(true, |mark| (mark.column as usize) < end)
            });
        let erased_tab_prefix = !continuation_at_margin && row.trimmed_wrap_padding() && self.columns >= usize::from(row.reflow_padding_width)
            && row.tabs.last().map_or(false, |tab| usize::from(tab.end) >= glyph.end)
            && (cuts_interior_tab || row.tabs.len() > 1 && row.tabs.first().map_or(false, |tab| usize::from(tab.start) == glyph.start)
                    && row.tabs.last().map_or(false, |tab| glyph.end < usize::from(tab.end))
                || row.cells.get(glyph.start).map_or(false, |c| c.width == 2)
                || glyph.start > 0 && row.cells.get(glyph.start - 1).map_or(false, |c| {
                    c.blank.display_only() || c.blank.replaced_tab_slot()
                        || c.width == -1 && glyph.start >= 2 && row.cells[glyph.start - 2].blank.replaced_tab_slot()
                }))
            && (row.tabs.last().map_or(false, |tab| glyph.end < usize::from(tab.end))
                    && row.tabs.iter().any(|tab| (tab.start as usize) < glyph.end && glyph.start < tab.end as usize)
                || row.cells.get(glyph.clone()).map_or(false, |cells| cells.iter().any(|c| c.blank.replaced_tab_slot())));
        let marked_tab_cut = row.tabs.last().filter(|tab| row.trimmed_wrap_padding()
            && self.columns >= usize::from(row.reflow_padding_width)
            && row.format_views().last().map_or(false, |mark| mark.column >= tab.original_columns().end as u32)
            && row.cells.get(glyph.clone()).map_or(false, |cells| cells.iter().any(|cell|
                cell.width > 0 && cell.blank.replaced_tab_slot() && row.text(*cell) != [32])))
            .map(|tab| glyph.start.max(tab.original_columns().start)..glyph.end.min(tab.original_columns().end));
        // Retain the original slot membership across glyph replacement. The
        // two neighbouring fragments also cover overwritten gaps; UTF-16
        // length and the number of received tabs do not change slot ownership.
        // The public terminal width is bounded at 1,024 cells. Keep the
        // per-erase ownership set on the stack rather than allocating ranges.
        let mut consumed_tab_slots = [0u64; 1024 / 64];
        let mut evaluated_tab_slots = [0u64; 1024 / 64];
        if !continuation_at_margin && row.trimmed_wrap_padding()
            && self.columns >= usize::from(row.reflow_padding_width) {
            let first = row.tabs.partition_point(|tab| usize::from(tab.end) <= glyph.start);
            let after = row.tabs.partition_point(|tab| (tab.start as usize) < glyph.end);
            let survives = first > 0 || after < row.tabs.len()
                || row.tabs.first().map_or(false, |tab| usize::from(tab.start) < glyph.start)
                || row.tabs.last().map_or(false, |tab| usize::from(tab.end) > glyph.end);
            // A mark beyond a completely removed tab still owns its received
            // column. Its required padding is not a surviving tab fragment.
            let retains_mark_column = !survives && !row.tabs.is_empty()
                && row.format_views().last().map_or(false, |mark| mark.column as usize >= glyph.end);
            let retains_following_columns = !retains_mark_column && !survives && !row.tabs.is_empty()
                && glyph.end < row.graphics.extent()
                && row.cells[glyph.end..row.graphics.extent()].iter()
                    .any(|cell| cell.width > 0 && !cell.blank.replaced_tab_slot());
            let mut previous_origin = None;
            let mut recorded_wrap_extent = None;
            let mut live_tab = first;
            for tab in row.tabs[first.saturating_sub(1)..(after + 1).min(row.tabs.len())].iter()
                .filter(|_| !(retains_mark_column || retains_following_columns)) {
                let original = tab.original_columns();
                if previous_origin.as_ref() == Some(&original) { continue; }
                previous_origin = Some(original.clone());
                for column in glyph.start.max(original.start)..glyph.end.min(original.end) {
                    evaluated_tab_slots[column / 64] |= 1 << (column % 64);
                }
                if glyph.end <= original.start || glyph.start >= original.end { continue; }
                // Only a directly received endpoint retains its projection.
                // Replacements inherit consumed slots, not that display gap.
                let next = row.tabs.partition_point(|other| usize::from(other.start) < original.end);
                let adjacent = row.tabs.get(next).map_or(false, |other| other.original_columns().start == original.end);
                if !adjacent && glyph.end >= original.end && row.cells.get(original.end - 1).map_or(false, |cell|
                    cell.width == 2 && !cell.inherited_tab_slot()
                        || cell.width == 0 && cell.blank.wide_tab_tail() && !cell.blank.display_only()) {
                    continue;
                }

                let previous = row.tabs.partition_point(|other| usize::from(other.start) < original.start);
                let adjoining_origin = previous.checked_sub(1).and_then(|index| row.tabs.get(index))
                    .map_or(false, |other| other.original_columns().end == original.start);
                // A leading projected glyph can anchor the following position.
                // At an adjacent tab boundary it instead consumed an original slot.
                let preserves_origin = !adjoining_origin && row.cells.get(original.start).map_or(false, |cell|
                    cell.width == 1 && cell.blank.replaced_tab_slot());
                let cut = glyph.start.max(original.start + usize::from(preserves_origin))..glyph.end.min(original.end);
                if cut.is_empty() { continue; }
                let cut = if !adjacent && cut.len() == 1 && cut.end == original.end
                    && row.replaced_tab_cell_retains_projection(original.end - 1) {
                    cut.start..cut.end - 1
                } else { cut };
                for column in cut {
                    evaluated_tab_slots[column / 64] |= 1 << (column % 64);
                    let cell = row.cells.get(column);
                    let replaced = cell.map_or(false, |cell| cell.blank.replaced_tab_slot()
                        || cell.width == -1 && column > 0 && row.cells[column - 1].blank.replaced_tab_slot());
                    let base = column.saturating_sub(usize::from(cell.map_or(false, |cell| cell.width == -1)));
                    // A receipt that already reached the wrap boundary owns
                    // that spacing independently of the replaced tab cell.
                    // Otherwise erasing a submitted narrow replacement still
                    // consumes its original slot. Resolve the extent once.
                    let recorded_projection = row.cells.get(base).map_or(false, |cell| cell.width > 0
                        && row.submitted.as_ref().map_or(false, |prior| prior.tab_at(base).is_none()
                            && prior.matches_cell(base, row.text(*cell), cell.width as usize)
                            && row.soft && *recorded_wrap_extent.get_or_insert_with(||
                                prior.column_end() >= usize::from(row.display_wrap_columns))));
                    while row.tabs.get(live_tab).map_or(false, |span| usize::from(span.end) <= column) { live_tab += 1; }
                    let live_slot = row.tabs.get(live_tab).map_or(false, |span| usize::from(span.start) <= column);
                    if live_slot || replaced && !recorded_projection {
                        consumed_tab_slots[column / 64] |= 1 << (column % 64);
                    }
                }
            }
        }
        // Covering the final live tab span does not erase the origin of its
        // replacement cells. A later erase still consumes those original slots.
        if !continuation_at_margin && !preserves_addressed_tail && row.trimmed_wrap_padding()
            && self.columns >= usize::from(row.reflow_padding_width) {
            for column in glyph.start..glyph.end.min(row.cells.len()) {
                let base = column.saturating_sub(usize::from(row.cells[column].width == -1));
                let next = row.tabs.partition_point(|tab| usize::from(tab.start) <= base);
                let outside_origin = [next.checked_sub(1).and_then(|i| row.tabs.get(i)), row.tabs.get(next)]
                    .into_iter().flatten().any(|tab| { let origin = tab.original_columns();
                        origin.contains(&base) && !origin.contains(&column) });
                if !outside_origin && row.cells[base].width != 0 && row.cells[base].blank.replaced_tab_slot()
                    && evaluated_tab_slots[column / 64] & (1 << (column % 64)) == 0
                    && !(row.cells[base].glyph_flags & CellView::PROJECTED_TAB_HEAD != 0 && row.cells[base].width == 1) {
                    consumed_tab_slots[column / 64] |= 1 << (column % 64);
                }
            }
        }
        row.erase_glyphs(glyph.clone(), self.style.erase(), self.content_stamp, clipped_prefix);
        for (word, mut bits) in consumed_tab_slots.into_iter().enumerate() {
            while bits != 0 {
                let column = word * 64 + bits.trailing_zeros() as usize;
                row.cells.resize_with(row.cells.len().max(column + 1), || CellView::blank(Style::default()));
                row.cells[column].blank.set_display_only(true);
                row.cells[column].glyph_flags |= CellView::CONSUMED_TAB_SLOT;
                bits &= bits - 1;
            }
        }
        if let Some(columns) = marked_tab_cut {
            for cell in row.cells.iter_mut().take(columns.end).skip(columns.start) {
                if cell.width == 0 { cell.blank.set_display_only(true); }
            }
        }
        if erased_tab_prefix {
            row.cells.resize_with(row.cells.len().max(glyph.end), || CellView::blank(Style::default()));
            for cell in row.cells.iter_mut().skip(glyph.end)
                .take_while(|cell| cell.width == 0 && cell.blank.replaced_tab_slot()) {
                cell.blank.set_display_only(true);
            }
        }
        if let Some(cell) = marked_wide.and_then(|column| row.cells.get_mut(column)) {
            cell.blank.remember_wide_tab_tail();
            cell.blank.remember_mark();
            row.wrap_padding_flags |= HAS_ERASED_WIDE_TAB_TAIL;
            row.graphics.remember_erase_at_mark();
        }
        if let Some(cell) = former_mark_anchor.and_then(|column| row.cells.get_mut(column)) {
            cell.blank.remember_mark();
        }
        let content_changed = revision != (row.content_revision, row.tab_revision);
        let body_end = row.recording_end(false);
        let tab_ends_body = row.soft && row.tabs.last().map_or(false, |tab| usize::from(tab.end) == body_end);
        let removed_tab_suffix = content_changed && !continuation_at_margin && tab_ends_body
            && row.trimmed_wrap_padding() && row.tabs.last().map_or(false, |tab| {
                let end = tab.original_columns().end;
                if row.tab_endpoint_retains_projection(tab) || body_end + 1 >= end || glyph.end > end { return false; }
                // Only the newly exposed part needs checking after an adjacent
                // erase. Row identity and revision reject stale proofs after writes.
                let checked = self.erased_tab_suffix.filter(|proof|
                    proof.row == row.id && proof.revision == erase_revision && proof.end == end)
                    .map_or(end, |proof| proof.start.max(body_end));
                let erased = row.cells.get(body_end..checked).map_or(false, |cells|
                    cells.iter().enumerate().all(|(offset, cell)| cell.width == 0
                        && (cell.blank.erased() || glyph.contains(&(body_end + offset)))));
                if erased { self.erased_tab_suffix = Some(ErasedTabSuffix { row: row.id, revision: row.revision, start: body_end, end }); }
                erased
            });
        // A surviving item may determine the end of the body only after a
        // later erase. Use the same endpoint as a counted erase of those cells.
        let resolves_mark_tail = content_changed && row.soft && row.trimmed_wrap_padding() && {
            let ends_in_mark = row.format_views().last().map_or(false, |mark| mark.column as usize == body_end);
            let follows_tab = row.tabs.last().map_or(false, |tab| usize::from(tab.end) <= body_end);
            let last_cell = body_end.checked_sub(1).and_then(|column| row.cells.get(column));
            last_cell.map_or(false, |cell| cell.width > 0 && cell.blank.after_tab() && cell.blank.before_mark())
                || format_before_tab_follower
                || erased_marked_wide && erased_format == Some(body_end)
                || (ends_in_mark && row.wrap_padding_flags & HAS_ERASED_WIDE_TAB_TAIL != 0
                    || follows_tab && row.graphics.has_erase_at_mark())
                    && row.cells.get(body_end..effective_end.min(row.cells.len())).map_or(false, |cells| {
                    cells.iter().any(|cell| cell.width == 0 && cell.blank.wide_tab_tail() && (ends_in_mark || cell.blank.before_mark()))
                })
        };
        let received_tab_end_space = row.soft && tab_end == body_end.checked_sub(1)
            && body_end.checked_sub(1).and_then(|column| row.cells.get(column)).map_or(false, |cell| {
                cell.width == 1 && cell.blank.replaced_tab_slot() && row.text(*cell) == [32]
            });
        let shortened_recorded_tab = (tab_ends_body || received_tab_end_space) && content_changed && row.trimmed_wrap_padding()
            && row.cells.get(body_end).map_or(false, |cell| {
                // An overlap can remove the tab slot before the erase reaches it.
                cell.width == 0 && (cell.blank.erased() && !cell.blank.replaced_tab_slot()
                    || cell.blank.replaced_tab_slot() && row.submitted.as_ref().map_or(false, |prior| {
                        // An erased interior slot is evidence of a shortened
                        // tab even when separate glyph erases reached its end.
                        // Replacing only the endpoint can instead retain the
                        // original projected gap beyond the tab.
                        body_end + 1 < prior.column_end() && (cell.blank.erased()
                            || glyph.start <= body_end && glyph.end >= prior.column_end())
                            || row.cells.get(glyph.end..prior.column_end()).map_or(false, |cells| cells.iter()
                            .any(|cell| cell.width == 0 && cell.blank.replaced_tab_slot() && cell.blank.erased()))
                    })
                    || replaced_tab_endpoint == Some(body_end))
            })
            && row.submitted.as_ref().map_or(false, |prior| {
                // Require a recorded tab at the end of the fragment. A tab
                // followed by an older glyph still participates in that wrap.
                prior.complete && prior.recorded_positions().last().map_or(false, |last| {
                    last.tab.map_or(false, |tail| {
                        prior.items_from(body_end).next().map_or(false, |item| {
                            item.column == body_end && item.tab.map_or(false, |tab| {
                                tab.width == tail.width && item.column + usize::from(tail.offset)
                                    == last.column as usize + usize::from(tab.offset)
                            })
                        })
                    })
                })
            });
        if resolves_mark_tail || shortened_recorded_tab || removed_tab_suffix || cuts_interior_tab && content_changed {
            row.wrapped_columns = wrap_extent;
            row.recorded_wrap_padding = body_end as u16..wrap_extent;
            row.set_promoted_wrap_padding(false);
            return;
        }
        if clears_projected_wide && !row.tabs.is_empty() {
            if let Some(cell) = row.cells.get_mut(margin_glyph) {
                // Removing the final tab slot later must see the same cleared
                // wrap as an erase that removed the tab and glyph together.
                cell.blank.remember_wide_tab_tail();
                row.wrap_padding_flags |= HAS_ERASED_WIDE_TAB_TAIL;
            }
        }
        if removes_projection_anchor {
            row.recorded_wrap_padding = row.recording_end(false) as u16..wrap_extent;
            row.wrapped_columns = wrap_extent;
            return;
        }
        if let Some((tail, anchored_gap)) = exposed_tail.or_else(|| exposes_display_suffix.then_some((effective_end, false))) {
            // Removing a glyph that clipped a tab exposes the remainder of
            // its display span up to the next received continuation.
            for cell in row.cells.iter_mut().skip(tail).take_while(|c| c.width == 0 && c.blank.after_tab()) {
                cell.blank.set_display_only(false);
            }
            let intrinsic_end = row.wrapped_columns;
            row.wrapped_columns = row.display_wrap_columns;
            row.recorded_wrap_padding = if anchored_gap { intrinsic_end } else { row.wrapped_columns }..row.wrapped_columns;
            row.set_promoted_wrap_padding(anchored_gap);
            return;
        }
        if erases_tab_anchor {
            row.recorded_wrap_padding = row.recording_end(false) as u16..wrap_extent;
        }
        let clears_projected_tab = row.soft && row.trimmed_wrap_padding() && revision.1 != row.tab_revision
            && !next_revised && !continuation_at_margin && !preserves_addressed_tail
            && row.cells.get(margin_glyph).map_or(false, |cell| cell.width == 0 && cell.blank.wide_tab_tail());
        if clears_projected_wide || clears_projected_tab {
            let remaining = row.cells.iter().rposition(|c| c.width > 0).map_or(0, |i| i + 1) as u16;
            if remaining == 0 || continuation_mark {
                row.wrapped_columns = remaining;
                let end = self.columns as u16;
                row.recorded_wrap_padding = if remaining == 0 { end..end } else { remaining..end };
                row.set_promoted_wrap_padding(false);
            }
        }
        let pending_projected_tab = row.submitted.is_none() && row.wrap_padding_flags & HAS_ERASED_WIDE_TAB_TAIL != 0;
        if content_changed && !starts_line && row.soft && row.trimmed_wrap_padding()
            && body_end == 0 && row.format_views().is_empty() && continuation_mark
            && !continuation_at_margin && !preserves_addressed_tail && row.wrapped_columns < wrap_extent
            && row.submitted.as_ref().map_or(pending_projected_tab, |prior| prior.complete
                && prior.items_from(margin_glyph).next().map_or(false, |item| item.column == margin_glyph && item.width == 2))
        {
            // The last received item of the projected wrap was removed.
            // The following fragment still has its own body columns.
            row.recorded_wrap_padding = 0..wrap_extent;
            row.set_promoted_wrap_padding(false);
            if pending_projected_tab {
                row.wrapped_columns = 0;
                let previous = self.history.len() + self.cursor_row - 1;
                let prefix = self.normal_row(previous);
                if prefix.promoted_wrap_padding() && prefix.text_end() <= usize::from(prefix.recorded_wrap_padding.start) {
                    self.edit_retained_row(previous, |row| row.set_promoted_wrap_padding(false));
                }
            }
            return;
        }
        // Compare the last surviving recorded column once. The same mark
        // may be erased alone or with blank cells beyond it.
        let mark_after_tab_follower = erased_format.map_or(false, |column| column > body_end)
            && row.format_views().last().map_or(true, |mark| (mark.column as usize) <= body_end)
            && row.trimmed_wrap_padding() && row.tabs.last().map_or(false, |tab| usize::from(tab.end) < body_end)
            && tab_end.map_or(false, |first| {
                let key = (row.id, row.content_revision, row.tab_revision, first, body_end);
                if let Some(mut follower) = self.tab_follower {
                    let unchanged = follower.revision == row.content_revision || follower.revision == revision.0
                        && (glyph.end <= first || glyph.start >= body_end);
                    if (follower.row_id, follower.tab_revision, follower.first, follower.end) == (key.0, key.2, first, body_end) && unchanged {
                        follower.revision = row.content_revision;
                        self.tab_follower = Some(follower);
                        return follower.contiguous;
                    }
                }
                let contiguous = row.cells.get(first..body_end).map_or(false, |cells|
                    !cells.is_empty() && cells.iter().all(|cell| cell.width == -1 || cell.width > 0));
                self.tab_follower = Some(TabFollower { row_id: row.id, revision: row.content_revision,
                    tab_revision: row.tab_revision, first, end: body_end, contiguous });
                contiguous
            });
        let cleared_mark_endpoint = erased_mark && body_end <= glyph.start && (mark_after_tab_follower || glyph.start > 0
            && row.cells.get(glyph.start - 1).map_or(false, |cell| {
                cell.blank.erased() || body_end == glyph.start
                    && (cell.width == -1 || cell.width > 0
                        && (cell.blank.replaced_tab_slot() || row_glyph_erased))
                    && row.tabs.last().map_or(false, |tab| usize::from(tab.end) < glyph.start)
            }));
        let erased_tab_edge = row.cells.get(body_end).filter(|cell| cell.width == 0 && cell.blank.erased());
        let wrap_end = usize::from(row.wrapped_columns);
        // Once the last graphic is gone, the surviving tab span sets the
        // body end. A cleared cell that clipped the tab can lie between its
        // endpoint and the last erased glyph.
        let erased_clipped_slot = tab_ends_body && (promoted || row.trimmed_wrap_padding())
            && (glyph.start <= wrap_end || glyph.start == wrap_end + 1 && wrap_end > body_end
                || wrap_end == body_end && erased_tab_edge.map_or(false, |cell| !cell.blank.replaced_tab_slot())
                || row.tabs.last().map_or(false, |tab| tab.end - tab.start + tab.offset + 1 < tab.width))
            && content_changed
            && row.cells.get(body_end..=glyph.start.min(row.cells.len().saturating_sub(1))).map_or(false, |cells|
                cells.iter().any(|c| c.width == 0 && c.blank.replaced_tab_slot() && c.blank.erased()));
        let exposed_tab_edge = tab_ends_body && erased_tab_edge.map_or(false, |cell| {
            wrap_end == body_end && glyph.start == body_end + 1
                && (cell.blank.replaced_tab_slot() || glyph.len() > 1 && content_changed
                    && row.tabs.last().map_or(false, |tab| tab.end - tab.start + tab.offset < tab.width))
                || body_end < wrap_end && (wrap_end == glyph.start || wrap_end == body_end + 1 && wrap_end < glyph.start)
                    && content_changed && (glyph.len() > 1 || row_glyph_erased)
        });
        let shortened_tab = tab_ends_body && (erases_wide_after_cut_tab || cleared_tab_suffix || erased_mark && body_end <= start && row.text_end() <= start) || erased_clipped_slot || exposed_tab_edge || body_end == glyph.start
            && (clipped_slot && row.text_end() <= glyph.start || promoted && tab_ends_body && content_changed
                && projected_end > row.wrapped_columns
                && body_end.checked_sub(1).and_then(|i| row.cells.get(i)).map_or(false, |c| c.blank.before_mark()));
        // The next graphic was addressed at the start of the following
        // display row. An erase inside this projected row leaves its column
        // unchanged, including when only part of a split tab survives.
        if preserves_addressed_tail && content_changed && (tab_ends_body || revision.1 != row.tab_revision) {
            row.wrapped_columns = row.display_wrap_columns.max(self.columns as u16);
            row.recorded_wrap_padding = row.wrapped_columns..row.wrapped_columns;
            row.set_promoted_wrap_padding(false);
            return;
        }
        let removes_margin_anchor = tab_anchor_at_margin && effective_end == self.columns;
        if continuation_at_margin && row.soft && (projected_end == row.display_wrap_columns || removes_margin_anchor)
            && (erased_tab_tail || clears_after_erased_tab || tab_ends_body || removes_margin_anchor
                || revision.1 != row.tab_revision && (row.tabs.is_empty() || tab_anchor_at_margin))
            && content_changed
        {
            row.wrapped_columns = row.display_wrap_columns;
            row.recorded_wrap_padding = row.wrapped_columns..row.wrapped_columns;
            row.set_promoted_wrap_padding(false);
            return;
        }
        let trimmed_to_format = format_before_tab_follower && row.format_views().last()
            .map_or(false, |mark| mark.column as usize <= body_end);
        if shortened_tab || cleared_mark_endpoint || trimmed_to_format || (erased_tab_tail || clears_after_erased_tab)
            && (row.tabs.is_empty() || !continuation_at_margin)
            && !row.format_views().iter().any(|mark| mark.column as usize == effective_end) {
            row.wrapped_columns = wrap_extent;
            row.recorded_wrap_padding = row.recording_end(false) as u16..wrap_extent;
            row.set_promoted_wrap_padding(false);
            return;
        }
        let projected = promoted || before_wide_wrap || row.wrap_padding_flags & STABLE_WRAP_PROJECTION != 0 || erased_mark && row.trimmed_wrap_padding();
        if starts_line && (projected || row.trimmed_wrap_padding() && start == 0 && end == self.columns) && (before_wide_wrap || erased_mark || self.columns >= usize::from(row.reflow_padding_width))
            && row.soft && start == 0 && end >= usize::from(wrap_extent)
            && (content_changed || start == 0 && end == self.columns) && !row.has_text_content() && row.tabs.is_empty()
        {
            row.wrapped_columns = wrap_extent;
            row.recorded_wrap_padding = 0..wrap_extent;
            row.set_promoted_wrap_padding(false);
            return;
        }
        if submitted_interior {
            row.wrapped_columns = wrap_extent;
            row.recorded_wrap_padding = wrap_extent..wrap_extent;
            row.set_promoted_wrap_padding(false);
            return;
        }
        if promoted_suffix && content_changed {
            row.recorded_wrap_padding = start as u16..projected_end.max(wrap_extent);
            row.wrapped_columns = wrap_extent;
            row.set_promoted_wrap_padding(false);
            return;
        }
        if promoted && !short_recorded_wrap && content_changed {
            let restored = self.restore_promoted_wrap_padding();
            let row = &mut self.screen[self.cursor_row];
            if row.recording_end(false) <= start && row.recording_end(false) <= usize::from(wrap_extent) {
                // Preserve the display slots at the wrap boundary. The gap
                // stays interior while the following row still has an edit.
                row.wrapped_columns = wrap_extent;
                row.recorded_wrap_padding = row.recording_end(false) as u16..wrap_extent;
            }
            if restored { return; }
        }
        let row = &mut self.screen[self.cursor_row];
        if let Some(first_blank) = tab_padding_start.or_else(|| erases_shifted_tab.then_some(0)) {
            row.wrapped_columns = wrap_extent;
            row.recorded_wrap_padding = first_blank.max(row.recording_end(false) as u16)..wrap_extent;
            row.mark_shortened_submission();
        } else if covered_tab_prefix {
            row.recorded_wrap_padding = 0..0;
            row.state &= !ROW_SHORTENED_SUBMISSION;
            row.trim_submitted_wrap_padding(usize::from(row.wrapped_columns));
        } else if preserves_wrap_padding || trims_tab_tail {
            row.wrapped_columns = wrap_extent;
            row.recorded_wrap_padding = row.recording_end(false) as u16..wrap_extent;
            let comparison = row.compare_submission(row.recording_end(true));
            if preserves_wrap_padding || comparison.revised || comparison.pending {
                row.mark_shortened_submission();
            }
        }
        if !row.cells.get(self.columns.saturating_sub(2)).map_or(false, |cell| cell.width == 2)
            || effective_end >= self.columns - 1
        {
            self.restore_promoted_wrap_padding();
        }
    }
    pub fn preflight(
        &mut self,
        operation: u32,
        source: usize,
        payload: &[u8],
        flags: u32,
    ) -> Result<u64, i32> {
        let prepared = &self.prepared;
        if prepared.valid
            && prepared.generation == self.generation
            && prepared.operation == operation
            && prepared.source == source
            && prepared.flags == flags
            && prepared.length == payload.len()
            && prepared.payload[..prepared.length] == *payload
        {
            return Ok(prepared.required);
        }
        self.prepared.valid = false;
        let required = self.estimate_operation(operation, source, payload, flags)?;
        if payload.len() <= self.prepared.payload.len() {
            self.prepared.payload[..payload.len()].copy_from_slice(payload);
            self.prepared.generation = self.generation;
            self.prepared.operation = operation;
            self.prepared.source = source;
            self.prepared.flags = flags;
            self.prepared.length = payload.len();
            self.prepared.required = required;
            self.prepared.valid = true;
        }
        Ok(required)
    }
    fn estimate_operation(
        &self,
        operation: u32,
        source: usize,
        payload: &[u8],
        flags: u32,
    ) -> Result<u64, i32> {
        if self.failed && operation <= 2 {
            return Err(UNSUPPORTED);
        }
        let pending_replies = (flags >> 8) as usize;
        let last_operation = 3;
        if operation > last_operation
            || source > 2
            || flags & 0xf8 != 0
            || pending_replies > MAX_REPLIES
        {
            return Err(1);
        }
        let observe = flags & 4 != 0;
        let flags = flags & 3;
        if operation <= 2 {
            if self.logging.map_or(false, |prior| prior != flags) {
                return Err(UNSUPPORTED);
            }
        }
        let mut revisits_rows = false;
        let mut row_moves = 0;
        let mut repeated_bytes = 0;
        let mut screen_changes = 0;
        let mut processes_initial_normal_text = operation == 2 && self.parked.is_none();
        let mut screen_revisions = None;
        let mut screen_local_submissions = false;
        let mut projected_archive_growth = None;
        let mut scrollback_text = if processes_initial_normal_text { ScrollbackText::Revise } else { ScrollbackText::None };
        let mut restores_initial_parked_page = false;
        let mut may_emit_outside_line_feeds = true;
        if operation == 0 {
            if (self.finished && source != 2) || payload.len() > 1024 * 1024 {
                return Err(UNSUPPORTED);
            }
            let mut probe = Probe::from_source(&self.sources[source], self);
            probe.decode_source(&self.sources[source], payload, false)?;
            if !self.receive_only && probe.reply_count + pending_replies > MAX_REPLIES {
                return Err(4);
            }
            revisits_rows = probe.revisits_rows;
            row_moves = probe.row_moves.min(self.retained) as u64;
            repeated_bytes = probe.repeated_bytes as u64;
            screen_changes = probe.screen_changes as u64;
            processes_initial_normal_text = probe.processes_initial_normal_text;
            screen_revisions = probe.screen_revisions;
            scrollback_text = probe.scrollback_text;
            restores_initial_parked_page = probe.restores_initial_parked_page;
            may_emit_outside_line_feeds = self.parked.is_some() || probe.may_emit_outside_line_feeds;
            let scoped_screen_text = (screen_revisions.is_some() || probe.wraps_submitted_screen_line)
                && probe.visible_rows.is_some() && !processes_initial_normal_text && screen_changes == 0;
            if scoped_screen_text {
                projected_archive_growth = Some(probe.archive_growth.maximum.min(self.retained) as u64);
                screen_local_submissions = probe.archive_growth.maximum == 0 && !may_emit_outside_line_feeds && row_moves == 0;
            }
        } else if operation == 1 {
            let mut probe = Probe::from_source(&self.sources[0], self);
            #[cfg(all(test, windows))]
            check_eof_converter(&self.sources[0], EofConverterWalk::Estimate(0))?;
            probe.decode_source(&self.sources[0], &[], true)?;
            probe.replace_source(&self.sources[1]);
            #[cfg(all(test, windows))]
            check_eof_converter(&self.sources[1], EofConverterWalk::Estimate(1))?;
            probe.decode_source(&self.sources[1], &[], true)?;
            // Receive completion may flush the normal page after decoding.
            probe.note_normal_text_work();
            processes_initial_normal_text = probe.processes_initial_normal_text;
            screen_revisions = probe.screen_revisions;
            scrollback_text = probe.scrollback_text;
            restores_initial_parked_page = probe.restores_initial_parked_page;
            screen_changes = probe.screen_changes as u64;
        }
        let owned = self.quota;
        if operation == 2 && flags & 2 == 0 {
            // An orderly Terminal cutoff can submit retained UTF-16 content.
            // The effect buffer refuses the entire batch at its fixed limit.
            return Ok(if flags & 1 == 0 { owned } else {
                owned + RECORDING_EFFECT_LIMIT.saturating_sub(self.terminal_log.bytes.capacity()) as u64
            });
        }
        // An edit to a submitted fragment can make its retained logical line pending.
        let can_revise = |row: &Row| {
            row.may_revise_submitted_text() || (operation <= 1 && row.has_submission())
        };
        let parked_resize = self.parked.as_ref().filter(|_| restores_initial_parked_page);
        let reflows_normal_text = parked_resize.map_or(false, |page| page.columns != self.columns);
        let revises_scrollback = flags & 2 != 0 && (scrollback_text == ScrollbackText::Revise || reflows_normal_text);
        let normal = self.parked.as_ref().map_or(&self.screen, |page| &page.screen);
        let archived_text = if revises_scrollback {
            let revisable_tail = RecordingLine::fragments(normal.iter()).any(can_revise)
                && self.history.back().map_or(false, |row| row.soft);
            self.history.pending_units() + self.history.revision_units(revisable_tail)
        } else if let (true, ScrollbackText::Retire { rows, edited_from, screen_revision }) = (flags & 2 != 0, scrollback_text) {
            self.retirement_text_units(normal, rows, edited_from, screen_revision)
        } else {
            0
        };
        let screen_revision = revises_scrollback && (self.history.may_revise_submitted_text()
            || normal.iter().any(Row::may_revise_submitted_text))
            || flags & 2 != 0 && (processes_initial_normal_text || reflows_normal_text) && normal.iter().any(can_revise);
        let pending = archived_text
            + self
                .screen
                .iter()
                .enumerate()
                .map(|(index, row)| {
                    let revises_row = screen_revisions.map_or(false, |(start, end)| (start..end).contains(&index));
                    if screen_revision || revises_row
                        || operation == 0 && !screen_local_submissions && (revisits_rows || index >= self.cursor_row)
                    {
                        row.potential_units()
                    } else {
                        row.pending_units()
                    }
                })
                .sum::<u64>()
            + self
                .parked
                .iter()
                .flat_map(|p| &p.screen)
                .map(Row::potential_units)
                .sum::<u64>();
        let required = if operation <= 2 {
            let bytes = if operation == 0 {
                payload.len() as u64 + repeated_bytes
            } else if operation == 1 && !self.finished {
                16
            } else {
                0
            };
            let line_feeds = if operation == 0 {
                payload.iter().filter(|&&byte| submits_text_on_advance(u32::from(byte))).count() as u64
            } else {
                0
            };
            let text_effect = if flags & 2 != 0 {
                let emissions = (line_feeds + screen_changes + u64::from(may_emit_outside_line_feeds)).max(1);
                (pending + bytes) * emissions * 3 + 2
            } else {
                0
            };
            let terminal_effect = if flags & 1 != 0 { bytes * 3 + 8192 } else { 0 };
            let recording = text_effect.min(RECORDING_EFFECT_LIMIT as u64)
                + terminal_effect.min(RECORDING_EFFECT_LIMIT as u64);
            let observations = if observe {
                (2 * payload.len() as u64 + 64) * 32
            } else {
                0
            };
            let row_growth = if operation <= 1 {
                // The viewport covers visible rows, including replacements
                // from partial scrolls. A projected scroll also counts each
                // row that can grow retained history.
                let extra_rows = projected_archive_growth.unwrap_or(bytes + row_moves + screen_changes + 1);
                (self.screen_rows as u64 + extra_rows) * (self.columns as u64 * 80 + size_of::<Row>() as u64 + 128) * 2
            } else {
                0
            };
            let resize_growth = parked_resize.map_or(0, |page| {
                if reflows_normal_text {
                    self.reflow_required(&page.screen, self.columns) - owned
                } else if page.rows != self.screen_rows {
                    self.normal_height_growth(&page.screen, self.screen_rows)
                } else {
                    0
                }
            });
            owned * 5
                + row_growth
                + resize_growth
                + bytes * 8192
                + recording * 4
                + observations
                + 128 * 1024
        } else {
            let row_list = self
                .history
                .iter()
                .chain(self.screen.iter())
                .chain(self.parked.iter().flat_map(|p| &p.screen))
                .chain(self.alternate.iter().flat_map(|p| &p.screen));
            let rows = row_list.clone().count() as u64;
            let text = row_list.filter(|row| row.dirty()).map(Row::plain_growth_bound).sum::<u64>();
            owned + text + rows * size_of::<RowView>() as u64 * 2 + 128 * 1024
        };
        Ok(required)
    }

    fn retirement_text_units(
        &self, normal: &VecDeque<Row>, mut count: usize, edited_from: Option<usize>, screen_revision: bool,
    ) -> u64 {
        let archived = self.history.len();
        let revised_tail = screen_revision.then(|| self.history.open_line_start()).flatten();
        if count <= archived && edited_from.map_or(true, |first| first >= archived) {
            // Revision positions identify the affected logical lines even
            // when their changed fragments survive this retirement.
            let mut revisions = self.history.revised_lines().peekable();
            if self.history.pending_units() == 0 && revised_tail.map_or(true, |first| first >= count)
                && revisions.peek().map_or(true, |&first| first >= count)
            {
                return 0;
            }
            let mut revised = false;
            let mut starts = true;
            return self.history.iter().take(count).enumerate().map(|(index, row)| {
                if starts {
                    while revisions.peek().map_or(false, |&first| first < index) { revisions.next(); }
                    revised = revisions.peek() == Some(&index) || revised_tail == Some(index);
                }
                starts = !row.soft;
                if revised && !row.excluded { row.potential_units() } else { row.pending_units() }
            }).sum();
        }
        let may_revise = screen_revision || edited_from.is_some() || self.history.may_revise_submitted_text()
            || normal.iter().any(Row::may_revise_submitted_text);
        let rows = self.history.iter().chain(normal);
        if !may_revise {
            return rows.take(count).map(Row::pending_units).sum();
        }

        // A surviving continuation can revise the retiring rows, but retirement
        // writes only the prefix that leaves retention.
        let mut rows = rows.enumerate();
        let mut total = 0;
        while count != 0 {
            let mut pending = 0;
            let mut potential = 0;
            let mut revised = false;
            let (mut index, mut row) = match rows.next() { Some(row) => row, None => break };
            loop {
                revised |= row.may_revise_submitted_text() || edited_from.map_or(false, |first| index >= first)
                    || index < archived && revised_tail.map_or(false, |first| index >= first);
                if count != 0 {
                    count -= 1;
                    if !row.excluded {
                        pending += row.pending_units();
                        potential += row.potential_units();
                    }
                }
                if !row.soft || count == 0 && (revised || pending == potential) { break; }
                (index, row) = match rows.next() { Some(row) => row, None => break };
            }
            total += if revised { potential } else { pending };
        }
        total
    }
    pub fn admit(
        &mut self,
        operation: u32,
        source: usize,
        payload: &[u8],
        flags: u32,
    ) -> Result<(), i32> {
        let required = self.preflight(operation, source, payload, flags)?;
        if required > self.limit {
            Err(UNSUPPORTED)
        } else {
            Ok(())
        }
    }

    pub fn owned_bytes(&self) -> u64 {
        self.accounted
    }
    pub fn quota_bytes(&self) -> u64 {
        self.quota
    }
}
impl Drop for Model {
    fn drop(&mut self) {
        account(self.accounted, 0);
        LIVE_MODELS.fetch_sub(1, Ordering::Relaxed);
    }
}
fn normalize_row(row: &mut Row, previous: &mut Option<RowContinuation>) {
    if let Some(prior) = *previous { row.start_after(prior); }
    *previous = Some(row.continuation());
}
fn view(r: &Row) -> RowView {
    RowView {
        id: r.id,
        logical_id: r.logical.id,
        logical_offset: r.logical.utf16,
        display_revision: r.revision,
        cells: r.cells.as_ptr(),
        text: r.plain.as_ptr(),
        cell_text: r.arena.as_ptr(),
        positions: r.positions.as_ptr(),
        position_count: r.positions.len() as u32,
        cell_count: r.cells.len() as u32,
        text_length: r.plain.len() as u32,
        cell_text_length: r.arena.len() as u32,
        soft_wrap: r.soft as u32,
    }
}
fn record_retirement(
    row: &mut Row,
    continues: bool,
    logging: Option<u32>,
    output: &mut RecordingBuffer,
    position: &mut RecordedPosition,
    unicode: &Unicode,
    ambiguous: usize,
    tabs: &mut TextTabs,
) {
    if logging.unwrap_or(0) & 2 != 0 {
        let end = row.recording_end(continues);
        submit(row, end, false, false, output, position, unicode, ambiguous, tabs);
    }
}

fn submit(
    row: &mut Row,
    end: usize,
    boundary: bool,
    compared_scopes: bool,
    output: &mut RecordingBuffer,
    pos: &mut RecordedPosition,
    u: &Unicode,
    ambiguous: usize,
    tabs: &mut TextTabs,
) -> bool {
    if row.excluded || output.refused {
        return false;
    }
    if row.fully_submitted() && end >= usize::from(row.wrapped_columns) {
        return false;
    }
    // A display-only fragment introduced by reflow has no new text or
    // boundary of its own. LF supplies the boundary of the logical line.
    if row.submitted.is_none() && end == 0 && row.format_views().is_empty() {
        return false;
    }
    let RecordingComparison { revised, pending, displaced_pending, tab_shapes_changed } = row.submitted.as_ref()
        .map_or(RecordingComparison { pending: true, ..RecordingComparison::default() }, |prior| prior.compare(row.items(end)));
    let joined = row.submitted.as_ref().filter(|prior| prior.submission_joins().next().is_some()).filter(|prior| {
        let mut comparison = RecordingLineComparison::default();
        if compared_scopes { comparison.layout |= RecordingLineComparison::COMPARED_SCOPES; }
        comparison.include_joined_row(row, prior, end, 0..usize::MAX, true, |_, _, _| {});
        !comparison.submission_revised()
    });
    let revised = revised && joined.is_none();
    if !revised && !pending {
        if row.recorded_columns_match(end, false) {
            if tab_shapes_changed { row.accept_recording_tab_spelling(0..usize::MAX); }
            row.submitted.as_mut().unwrap().complete = true;
            row.shifted_submission = None;
            row.accept_submission();
        }
        return false;
    }
    let partially_recorded = !revised && !displaced_pending
        && row.submitted.as_ref().map_or(false, |prior| !prior.text.is_empty() && (!prior.finalized || joined.is_some()));
    if let Some(prior) = row.submitted.as_ref().filter(|prior| revised
        && RecordingLine::match_recorded_prefix(row.items(end), prior.units(), false, false).is_some())
    {
        let mut revision = row.capture_submission(end, &[], true);
        revision.finalized = prior.finalized;
        row.submitted = Some(revision);
        row.shifted_submission = None;
        row.accept_submission();
        return false;
    }
    let mut encoder = TextEncoder { position: pos, unicode: u, ambiguous, output: Some(output) };
    let write_snapshot = row.tabs.is_empty() && !partially_recorded;
    if write_snapshot {
        tabs.emitted.clear();
    } else {
        row.write_columns(end, partially_recorded, tabs, &mut encoder);
    }
    let mut revision = row.capture_submission(end, &tabs.emitted, partially_recorded);
    if let Some(prior) = joined {
        revision.keep_joined_boundaries(prior);
    }
    row.set_tab_comparison_column(None);
    if write_snapshot {
        encoder.text(&revision.text);
    }
    if !revision.text.is_empty() || boundary {
        row.submitted = Some(revision);
        row.shifted_submission = None;
        row.accept_submission();
    }
    true
}

// Match the managed parser: ESC inside OSC ends the ignored string and the
// next scalar is interpreted as an ordinary ESC continuation, not only ST.
fn consume_control_string(
    escape: &mut u8,
    osc: bool,
    string_bytes: &mut usize,
    scalar: u32,
) -> Result<bool, i32> {
    if *escape == 4 {
        *escape = 1;
        return Ok(false);
    }
    if *escape != 3 {
        return Ok(false);
    }
    if matches!(scalar, 24 | 26) || (scalar == 7 && osc) {
        *escape = 0;
    } else if scalar == 27 {
        *escape = 4;
    } else {
        *string_bytes += char::from_u32(scalar)
            .unwrap_or(char::REPLACEMENT_CHARACTER)
            .len_utf8();
        if *string_bytes > 1024 * 1024 {
            return Err(RESOURCE);
        }
    }
    Ok(true)
}

fn is_control(scalar: u32) -> bool {
    scalar < 32 || (127..=159).contains(&scalar)
}

enum Unit {
    Ignored,
    Bell,
    Graphic,
    Control,
    Escape(Escape),
    Csi(Csi),
}

impl Unit {
    fn edits_row_columns(&self) -> bool {
        matches!(self, Self::Csi(Csi::Edit(Edit::EraseRow(_) | Edit::EraseCells(_) | Edit::ShiftCells { .. })))
    }

    fn may_edit_terminal_layout(&self, scalar: u32) -> bool {
        self.edits_row_columns() || matches!(self, Self::Escape(Escape::Index(_) | Escape::ReverseIndex | Escape::Reset)
            | Self::Csi(Csi::Edit(Edit::EraseScreen(_) | Edit::ClearScrollback | Edit::ShiftRows { .. })))
            || matches!(self, Self::Control) && matches!(scalar, 11 | 12)
    }

    fn preserves_recording_gap(&self, scalar: u32) -> bool {
        match self {
            Self::Control => matches!(scalar, 8 | 13..=15),
            Self::Escape(Escape::Save | Escape::Restore | Escape::Keypad(_) | Escape::Designate(..) | Escape::Tab)
                | Self::Csi(Csi::Edit(Edit::SavePosition | Edit::RestorePosition | Edit::ClearTab | Edit::ClearTabs)) => true,
            Self::Csi(Csi::Modes(modes, _, _)) => modes.iter().flatten().all(|mode|
                !matches!(mode, Mode::Screen(_) | Mode::Origin)),
            Self::Ignored | Self::Bell => true,
            Self::Csi(command) if command.preserves_recorded_cells() => true,
            Self::Csi(Csi::Edit(Edit::Margins { .. } | Edit::Position { .. } | Edit::Move { .. }
                | Edit::MoveTabs { .. } | Edit::ShiftRows { .. })) => true,
            _ => false,
        }
    }
}

enum Escape {
    Index(bool),
    ReverseIndex,
    Save,
    Restore,
    Tab,
    Keypad(bool),
    Reset,
    Designate(u8, bool),
}

enum Parameters<'a> {
    Live(&'a mut Vec<u8>),
    Preview(&'a mut [u8; 4096], &'a mut usize),
}

impl Parameters<'_> {
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Live(bytes) => bytes,
            Self::Preview(bytes, length) => &bytes[..**length],
        }
    }

    fn clear(&mut self) {
        match self {
            Self::Live(bytes) => bytes.clear(),
            Self::Preview(_, length) => **length = 0,
        }
    }

    fn push(&mut self, byte: u8) -> Result<(), i32> {
        if self.as_slice().len() == 4096 {
            return Err(RESOURCE);
        }
        match self {
            Self::Live(bytes) => bytes.push(byte),
            Self::Preview(bytes, length) => {
                bytes[**length] = byte;
                **length += 1;
            }
        }
        Ok(())
    }
}

fn interpret_scalar(
    scalar: u32,
    escape: &mut u8,
    osc: &mut bool,
    string_bytes: &mut usize,
    mut parameters: Parameters<'_>,
) -> Result<Unit, i32> {
    if *escape == 4 {
        parameters.clear();
    }
    if consume_control_string(escape, *osc, string_bytes, scalar)? {
        return Ok(Unit::Ignored);
    }
    match scalar {
        27 => {
            *escape = 1;
            parameters.clear();
            return Ok(Unit::Ignored);
        }
        24 | 26 => {
            *escape = 0;
            return Ok(Unit::Ignored);
        }
        7 => return Ok(Unit::Bell),
        8..=15 => return Ok(Unit::Control),
        _ if is_control(scalar) => return Ok(Unit::Ignored),
        _ => {}
    }
    match *escape {
        0 => return Ok(Unit::Graphic),
        1 => {
            *escape = 0;
            match scalar {
                91 => *escape = 2,
                93 | 80 | 88 | 94 | 95 => {
                    *escape = 3;
                    *osc = scalar == 93;
                    *string_bytes = 0;
                }
                92 => {}
                68 | 69 => return Ok(Unit::Escape(Escape::Index(scalar == 69))),
                77 => return Ok(Unit::Escape(Escape::ReverseIndex)),
                55 => return Ok(Unit::Escape(Escape::Save)),
                56 => return Ok(Unit::Escape(Escape::Restore)),
                72 => return Ok(Unit::Escape(Escape::Tab)),
                61 | 62 => return Ok(Unit::Escape(Escape::Keypad(scalar == 61))),
                99 => return Ok(Unit::Escape(Escape::Reset)),
                0x20..=0x2f => {
                    parameters.push(scalar as u8)?;
                    *escape = 5;
                }
                _ => {}
            }
        }
        5 if (0x20..=0x2f).contains(&scalar) => parameters.push(scalar as u8)?,
        5 => {
            *escape = 0;
            let slot = match parameters.as_slice() {
                b"(" => 0,
                b")" => 1,
                _ => return Ok(Unit::Ignored),
            };
            if matches!(scalar, 48 | 66) {
                return Ok(Unit::Escape(Escape::Designate(slot, scalar == 48)));
            }
        }
        _ if (0x40..=0x7e).contains(&scalar) => {
            *escape = 0;
            return parse_csi(parameters.as_slice(), scalar as u8);
        }
        _ if (0x20..=0x3f).contains(&scalar) => parameters.push(scalar as u8)?,
        _ => *escape = 0,
    }
    Ok(Unit::Ignored)
}

#[derive(Clone, Copy, Default)]
struct PreviewSavedPosition {
    row: Option<usize>,
    column: Option<usize>,
    wrap_pending: bool,
    archived: Option<CursorAnchor>,
    archive_lost: bool,
    normal_screen: bool,
}

#[derive(Clone, Copy)]
enum PreviewCursorLocation {
    Screen,
    // The anchor's row is relative to the screen and can be below it.
    ClippedScreen(CursorAnchor),
    Scrollback(CursorAnchor),
}

impl PreviewSavedPosition {
    fn from_position(position: SavedPosition) -> Self {
        // Keep the saved screen coordinates even when the archived anchor
        // takes precedence. Clearing history restores these coordinates.
        Self {
            row: Some(position.row),
            column: Some(position.column),
            wrap_pending: position.wrap_pending,
            archived: position.archived.map(|saved| saved.anchor),
            archive_lost: position.archive_lost,
            normal_screen: position.normal_screen,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScrollbackText {
    None,
    Retire { rows: usize, edited_from: Option<usize>, screen_revision: bool },
    Revise,
}

struct ArchiveGrowth {
    headroom: usize,
    minimum: usize,
    maximum: usize,
}

impl ArchiveGrowth {
    fn scroll(&mut self, rows: usize, certain: bool) -> usize {
        let prior = self.maximum.saturating_sub(self.headroom);
        if certain { self.minimum = self.minimum.saturating_add(rows); }
        self.maximum = self.maximum.saturating_add(rows);
        self.maximum.saturating_sub(self.headroom) - prior
    }

    fn contains_original_row(&self, row: usize) -> Option<bool> {
        if row < self.minimum.saturating_sub(self.headroom) { Some(false) }
        else if row >= self.maximum.saturating_sub(self.headroom) { Some(true) }
        else { None }
    }
}

#[derive(Clone, Copy)]
enum PreviewTextLine {
    Unknown,
    Initial(usize),
    Unsubmitted(usize),
    Screen { column: usize, first: usize, end: usize },
    Known(usize),
}

impl PreviewTextLine {
    fn column(self) -> Option<usize> {
        match self {
            Self::Initial(column) | Self::Unsubmitted(column) | Self::Known(column) | Self::Screen { column, .. } => Some(column),
            Self::Unknown => None,
        }
    }

    fn at_column(self, column: usize) -> Self {
        match self {
            Self::Initial(_) => Self::Initial(column),
            Self::Unsubmitted(_) => Self::Unsubmitted(column),
            Self::Screen { first, end, .. } => Self::Screen { column, first, end },
            Self::Known(_) => Self::Known(column),
            Self::Unknown => Self::Unknown,
        }
    }
}

enum PreviewGraphic {
    Cluster,
    AsciiRun(usize),
}

#[derive(Clone, Copy, Default)]
struct PreviewRow {
    original: Option<std::num::NonZeroU16>,
    soft: bool,
    recording_link: bool,
    revises: bool,
}

impl PreviewRow {
    fn may_continue_recording(&self) -> bool {
        self.soft || self.recording_link
    }

    fn split_wrap(&mut self) -> bool {
        self.recording_link |= self.soft;
        self.soft = false;
        self.recording_link
    }
}

// Project only the screen topology. Original rows retain their preflight
// text charges when they move, and new rows have no prior text to reserve.
struct VisibleRows {
    rows: [PreviewRow; 512],
}

impl VisibleRows {
    fn new(screen: &VecDeque<Row>) -> Self {
        let mut rows = [PreviewRow::default(); 512];
        for (index, row) in screen.iter().enumerate() {
            rows[index] = PreviewRow {
                original: std::num::NonZeroU16::new((index + 1) as u16),
                soft: row.soft,
                recording_link: !row.soft && row.recording_continues(),
                revises: row.may_revise_submitted_text(),
            };
        }
        Self { rows }
    }

    fn original(&self, row: usize) -> Option<usize> {
        Some(usize::from(self.rows[row].original?.get()) - 1)
    }

    fn line(&self, first: usize, height: usize) -> impl Iterator<Item = usize> + '_ {
        RecordingLine::through_end(first..height, |&row| self.rows[row].soft)
    }

    fn shift(&mut self, top: usize, bottom: usize, count: usize, down: bool) {
        let region = &mut self.rows[top..=bottom];
        let count = count.min(region.len());
        let keep = region.len() - count;
        if down {
            region.copy_within(..keep, count);
            region[..count].fill(PreviewRow::default());
        } else {
            region.copy_within(count.., 0);
            region[keep..].fill(PreviewRow::default());
        }
    }
}

#[cfg(windows)]
fn legacy_vt_byte(escape: u8, byte: Option<u8>, receive_only: bool) -> bool {
    escape != 0 && (!receive_only || escape != 3 && byte.map_or(false, |b| b.is_ascii()))
}

// This preflight copies only decoder/parser and cursor facts into fixed stack storage.
// It neither edits terminal rows nor emits/consumes log buffers.
struct Probe<'a> {
    #[cfg(windows)]
    receive_only: bool,
    unicode: &'a Unicode,
    columns: usize,
    screen_rows: usize,
    cursor_row: Option<usize>,
    margin_rows: Option<(usize, usize)>,
    origin: Option<bool>,
    text_line: PreviewTextLine,
    auto_wrap: bool,
    line_feed_returns: bool,
    tab_stops: Option<[u64; 16]>,
    ambiguous: usize,
    initial_screen: &'a VecDeque<Row>,
    initial_history: &'a history::Scrollback,
    archive_growth: ArchiveGrowth,
    visible_rows: Option<VisibleRows>,
    initial_tail_continues_on_screen: bool,
    archived_screen_revision: bool,
    archived_visible_line: Option<(usize, usize)>,
    wraps_submitted_screen_line: bool,
    initial_parked: Option<&'a Page>,
    extra_screen: Option<&'a VecDeque<Row>>,
    alternate_active: bool,
    screen_changes: usize,
    initial_normal_page_retained: bool,
    initial_scrollback_retained: bool,
    processes_initial_normal_text: bool,
    screen_revisions: Option<(usize, usize)>,
    edited_from: Option<usize>,
    scrollback_text: ScrollbackText,
    may_emit_outside_line_feeds: bool,
    restores_initial_parked_page: bool,
    return_charset: Option<Charset>,
    return_origin: Option<bool>,
    return_auto_wrap: Option<bool>,
    formats_remaining: Option<usize>,
    source_graphic: [u32; 256],
    source_count: usize,
    source_was_graphic: bool,
    graphic_breaks: GraphemeState,
    cluster_breaks: GraphemeState,
    cluster: [u32; 256],
    cluster_count: usize,
    cluster_active: bool,
    visible_cluster: Option<CellAnchor>,
    charset: Charset,
    saved_charset: Charset,
    saved_origin: Option<bool>,
    saved_auto_wrap: bool,
    saved_cursor: Option<PreviewSavedPosition>,
    saved_position: Option<PreviewSavedPosition>,
    cursor_location: PreviewCursorLocation,
    revisits_rows: bool,
    row_moves: usize,
    reply_count: usize,
    repeated_bytes: usize,
    pending: [u8; 4],
    pending_count: usize,
    started: bool,
    escape: u8,
    osc: bool,
    string_bytes: usize,
    parameters: [u8; 4096],
    parameter_count: usize,
}
impl<'a> Probe<'a> {
    fn from_source(source: &Source, model: &'a Model) -> Self {
        let mut result = Self {
            #[cfg(windows)]
            receive_only: model.receive_only,
            unicode: &model.unicode,
            columns: model.columns,
            screen_rows: model.screen_rows,
            cursor_row: Some(model.cursor_row),
            margin_rows: Some((model.margin_top, model.margin_bottom)),
            origin: Some(model.origin),
            text_line: if model.parked.is_none() {
                PreviewTextLine::Initial(model.column + usize::from(model.wrap_pending))
            } else {
                PreviewTextLine::Unknown
            },
            auto_wrap: model.auto_wrap,
            line_feed_returns: model.line_feed_returns,
            tab_stops: Some(model.tab_stops),
            ambiguous: model.ambiguous,
            initial_screen: &model.screen,
            initial_history: &model.history,
            archive_growth: ArchiveGrowth {
                headroom: model.retained.saturating_sub(model.history.len() + model.screen_rows),
                minimum: 0,
                maximum: 0,
            },
            visible_rows: model.parked.is_none().then(|| VisibleRows::new(&model.screen)),
            initial_tail_continues_on_screen: true,
            archived_screen_revision: false,
            archived_visible_line: None,
            wraps_submitted_screen_line: false,
            initial_parked: model.parked.as_ref(),
            extra_screen: model
                .parked
                .as_ref()
                .or(model.alternate.as_ref())
                .map(|p| &p.screen),
            alternate_active: model.parked.is_some(),
            screen_changes: 0,
            initial_normal_page_retained: true,
            initial_scrollback_retained: true,
            processes_initial_normal_text: false,
            screen_revisions: None,
            edited_from: None,
            scrollback_text: ScrollbackText::None,
            may_emit_outside_line_feeds: false,
            restores_initial_parked_page: false,
            return_charset: model.normal_return.map(|state| state.charset),
            return_origin: model.normal_return.map(|state| state.origin),
            return_auto_wrap: model.normal_return.map(|state| state.auto_wrap),
            formats_remaining: None,
            source_graphic: [0; 256],
            source_count: source.last_graphic.len(),
            source_was_graphic: source.last_was_graphic,
            graphic_breaks: source.graphic_breaks,
            cluster_breaks: model.cluster_breaks,
            cluster: [0; 256],
            cluster_count: model.cluster.len(),
            cluster_active: model.cluster_row != 0 || model.archived_cluster.is_some(),
            visible_cluster: model.screen.get(model.cursor_row)
                .filter(|row| row.id == model.cluster_row && model.archived_cluster.is_none())
                .map(|_| CellAnchor { row: model.cursor_row, column: model.cluster_column }),
            charset: source.charset,
            saved_charset: model.saved_cursor.charset,
            saved_origin: Some(model.saved_cursor.origin),
            saved_auto_wrap: model.saved_cursor.auto_wrap,
            saved_cursor: model.saved_cursor.position
                .map(PreviewSavedPosition::from_position),
            saved_position: model.saved_position
                .map(PreviewSavedPosition::from_position),
            cursor_location: match model.offscreen_cursor {
                Some(anchor) if anchor.row < model.history.len() => PreviewCursorLocation::Scrollback(anchor),
                Some(anchor) => PreviewCursorLocation::ClippedScreen(CursorAnchor {
                    row: anchor.row - model.history.len(), ..anchor
                }),
                _ => PreviewCursorLocation::Screen,
            },
            revisits_rows: false,
            row_moves: 0,
            reply_count: 0,
            repeated_bytes: 0,
            pending: source.pending,
            pending_count: source.pending_count,
            started: source.started,
            escape: source.escape,
            osc: source.osc,
            string_bytes: source.string_bytes,
            parameters: [0; 4096],
            parameter_count: source.parameters.len(),
        };
        result.parameters[..source.parameters.len()].copy_from_slice(&source.parameters);
        result.source_graphic[..source.last_graphic.len()].copy_from_slice(&source.last_graphic);
        result.cluster[..model.cluster.len()].copy_from_slice(&model.cluster);
        result
    }
    fn replace_source(&mut self, source: &Source) {
        self.pending = source.pending;
        self.pending_count = source.pending_count;
        self.started = source.started;
        self.escape = source.escape;
        self.osc = source.osc;
        self.string_bytes = source.string_bytes;
        self.parameter_count = source.parameters.len();
        self.parameters[..self.parameter_count].copy_from_slice(&source.parameters);
        self.source_count = source.last_graphic.len();
        self.source_was_graphic = source.last_was_graphic;
        self.graphic_breaks = source.graphic_breaks;
        self.charset = source.charset;
        self.source_graphic[..self.source_count].copy_from_slice(&source.last_graphic);
    }
    fn note_normal_text_work(&mut self) {
        self.may_emit_outside_line_feeds = true;
        if self.initial_normal_page_retained && !self.alternate_active {
            self.processes_initial_normal_text = true;
            if self.initial_scrollback_retained {
                self.scrollback_text = ScrollbackText::Revise;
            }
        }
    }

    fn classify_text_line(&mut self) {
        let (column, row) = match (self.text_line, self.cursor_row) {
            (PreviewTextLine::Initial(column), Some(row)) => (column, row),
            _ => return,
        };
        let visible = match &self.visible_rows {
            Some(visible) => visible,
            None => { self.text_line = PreviewTextLine::Known(column); return; }
        };
        let start = RecordingLine::start(row, |row| visible.rows[row].soft);
        if start == 0 && self.initial_scrollback_retained && self.initial_tail_continues_on_screen
            && self.initial_history.back().map_or(false, |row| row.soft)
        {
            self.text_line = PreviewTextLine::Known(column);
            return;
        }
        let (mut first, mut end) = if start == 0 {
            self.archived_visible_line.unwrap_or((self.initial_screen.len(), 0))
        } else {
            (self.initial_screen.len(), 0)
        };
        let mut recorded = first < end && (first..end).any(|index| !self.initial_screen[index].has_no_recorded_text());
        for index in visible.line(start, self.screen_rows).filter_map(|row| visible.original(row)) {
            first = first.min(index);
            end = end.max(index + 1);
            recorded |= !self.initial_screen[index].has_no_recorded_text();
        }
        self.text_line = if recorded { PreviewTextLine::Screen { column, first, end } }
            else { PreviewTextLine::Unsubmitted(column) };
    }

    fn initially_blank(&self, row: Option<usize>) -> bool {
        row.zip(self.visible_rows.as_ref()).map_or(false, |(row, visible)| {
            visible.rows[row].original.is_none() && !visible.rows[row].revises
        })
    }

    fn note_screen_submission(&mut self, first: usize, end: usize) {
        self.screen_revisions = Some(self.screen_revisions.map_or((first, end), |(start, stop)| {
            (start.min(first), stop.max(end))
        }));
    }

    fn note_visible_edit(&mut self, row: Option<usize>) {
        if !self.alternate_active && self.initial_scrollback_retained {
            let original = row.zip(self.visible_rows.as_mut()).map_or(0, |(row, visible)| {
                visible.rows[row].revises = true;
                self.initial_history.len() + visible.original(row).unwrap_or(self.initial_screen.len())
            });
            self.edited_from = Some(self.edited_from.map_or(original, |prior| prior.min(original)));
        }
    }

    fn note_screen_erase(&mut self, range: EraseRange) {
        let bounds = match range {
            EraseRange::All => Some(0..self.screen_rows),
            EraseRange::Before => self.cursor_row.map(|row| 0..row + 1),
            EraseRange::After => self.cursor_row.map(|row| row..self.screen_rows),
        };
        let first = bounds.as_ref().map(|range| range.start);
        self.note_visible_edit(first);
        if let Some((visible, bounds)) = self.visible_rows.as_mut().zip(bounds) {
            for row in &mut visible.rows[bounds] {
                row.revises |= row.original.is_some();
            }
        }
    }

    fn note_current_row_edit(&mut self) {
        self.classify_text_line();
        if !matches!(self.text_line, PreviewTextLine::Unsubmitted(_)) {
            self.note_visible_edit(self.cursor_row);
        }
    }

    fn forget_text_position(&mut self) {
        self.cursor_row = None;
        self.text_line = PreviewTextLine::Unknown;
        self.visible_rows = None;
    }

    fn note_full_screen_scroll(&mut self, rows: usize, certain: bool) {
        if rows == 0 { return; }
        let retired = self.archive_growth.scroll(rows, certain);
        let revises_first_line = match &self.visible_rows {
            Some(visible) => visible.line(0, self.screen_rows).any(|row| visible.rows[row].revises),
            None => {
                let normal = self.initial_parked.map_or(self.initial_screen, |page| &page.screen);
                RecordingLine::fragments(normal.iter()).enumerate().any(|(index, row)| {
                    row.may_revise_submitted_text()
                        || self.edited_from.map_or(false, |first| self.initial_history.len() + index >= first)
                })
            }
        };
        let screen_revision = self.archived_screen_revision || self.initial_tail_continues_on_screen && revises_first_line;
        if retired != 0 {
            self.may_emit_outside_line_feeds = true;
            if self.initial_scrollback_retained {
                match self.scrollback_text {
                    ScrollbackText::None => self.scrollback_text = ScrollbackText::Retire {
                        rows: retired, edited_from: self.edited_from, screen_revision,
                    },
                    ScrollbackText::Retire { rows, edited_from, screen_revision: prior } => {
                        let edited_from = edited_from.into_iter().chain(self.edited_from).min();
                        self.scrollback_text = ScrollbackText::Retire {
                            rows: rows.saturating_add(retired), edited_from, screen_revision: prior || screen_revision,
                        };
                    }
                    ScrollbackText::Revise => {}
                }
            } else {
                self.processes_initial_normal_text |= self.initial_normal_page_retained;
            }
        }
        if let Some(visible) = &mut self.visible_rows {
            // A hard boundary moved into history ends its connection to the
            // next screen line. Remember any revised fragments already moved
            // into the original tail for subsequent retirements in this batch.
            for index in 0..rows.min(self.screen_rows) {
                let row = visible.rows[index];
                self.archived_screen_revision |= self.initial_tail_continues_on_screen && row.revises;
                self.initial_tail_continues_on_screen &= row.soft;
                if !row.soft {
                    self.archived_visible_line = None;
                } else if let Some(index) = visible.original(index) {
                    self.archived_visible_line = Some(self.archived_visible_line.map_or((index, index + 1), |(first, end)| {
                        (first.min(index), end.max(index + 1))
                    }));
                }
            }
            visible.shift(0, self.screen_rows - 1, rows, false);
        } else {
            self.archived_screen_revision |= screen_revision;
        }
    }

    fn next_screen_rows_are_unsubmitted(&self, row: usize, through: usize) -> bool {
        self.visible_rows.as_ref().map_or(false, |visible| {
            (row + 1..through).filter_map(|row| visible.original(row))
                .all(|index| self.initial_screen[index].has_no_recorded_text())
                && visible.line(through, self.screen_rows).filter_map(|row| visible.original(row))
                    .all(|index| self.initial_screen[index].has_no_recorded_text())
        })
    }

    fn note_graphic(&mut self, graphic: PreviewGraphic) {
        self.visible_cluster = None;
        self.cursor_location = PreviewCursorLocation::Screen;
        self.classify_text_line();
        if let Some(column) = self.text_line.column() {
            let width = match graphic {
                PreviewGraphic::Cluster => self.unicode.width(&self.cluster[..self.cluster_count], self.ambiguous),
                PreviewGraphic::AsciiRun(width) => width,
            };
            let last_width = match graphic { PreviewGraphic::Cluster => width, PreviewGraphic::AsciiRun(_) => 1 };
            let end = column + width;
            if !self.auto_wrap || end <= self.columns {
                self.note_current_row_edit();
                let limit = self.columns - usize::from(!self.auto_wrap);
                self.text_line = self.text_line.at_column(end.min(limit));
                let start = (end - last_width).min(self.columns - last_width);
                self.visible_cluster = self.cursor_row.map(|row| CellAnchor { row, column: start });
                return;
            }
            if let Some((row, (top, bottom))) = self.cursor_row.zip(self.margin_rows) {
                // A wrap first consumes visible rows, then scrolls at the
                // bottom margin. Only a full-screen scroll can retire history.
                let wrapped = match graphic {
                    PreviewGraphic::Cluster => width,
                    PreviewGraphic::AsciiRun(_) => end - self.columns,
                };
                let after_first_wrap = wrapped - 1;
                let advances = after_first_wrap / self.columns + 1;
                let ScreenMotion { row: next_row, scrolls } = downward_motion(row, bottom, self.screen_rows, advances);
                let unsubmitted = matches!(self.text_line, PreviewTextLine::Unsubmitted(_))
                    && (row == next_row || self.next_screen_rows_are_unsubmitted(row, next_row));
                if !unsubmitted {
                    self.note_visible_edit(Some(row));
                }
                let next_column = after_first_wrap % self.columns + 1;
                let line = match (self.text_line, self.visible_rows.as_ref()) {
                    _ if unsubmitted => PreviewTextLine::Unsubmitted(next_column),
                    (PreviewTextLine::Screen { first, end, .. }, Some(visible)) => {
                        let end = visible.line(next_row, self.screen_rows).filter_map(|row| visible.original(row))
                            .fold(end, |end, index| end.max(index + 1));
                        PreviewTextLine::Screen { column: next_column, first, end }
                    }
                    _ => PreviewTextLine::Known(next_column),
                };
                self.wraps_submitted_screen_line |= matches!(line, PreviewTextLine::Screen { .. });
                if scrolls != 0 && !self.alternate_active && !RowShift::Wrap.archives(top, bottom, self.screen_rows, false) {
                    self.note_scroll_displacement(Some(displaced_rows(top, bottom, scrolls, false)));
                }
                if let Some(visible) = &mut self.visible_rows {
                    if !unsubmitted {
                        for row in &mut visible.rows[row..=next_row] { row.revises = true; }
                    }
                    let end = next_row + usize::from(scrolls != 0);
                    for row in &mut visible.rows[row..end] { row.soft = true; }
                }
                if scrolls != 0 && !self.alternate_active {
                    self.shift_visible_rows(top, bottom, scrolls, false, RowShift::Wrap);
                }
                if let Some(visible) = self.visible_rows.as_mut().filter(|_| scrolls != 0) {
                    let first = (bottom + 1).saturating_sub(scrolls).max(top);
                    for row in &mut visible.rows[first..bottom] { row.soft = true; }
                }
                self.cursor_row = Some(next_row);
                self.text_line = line;
                self.visible_cluster = self.cursor_row.map(|row| CellAnchor { row, column: next_column - last_width });
                return;
            }
        }
        self.note_normal_text_work();
        self.forget_text_position();
    }

    fn note_line_advance(&mut self, left: bool, submits_text: bool) {
        self.cursor_location = PreviewCursorLocation::Screen;
        let column = if left { Some(0) } else { self.text_line.column().map(|column| column.min(self.columns - 1)) };
        let hard_end = self.cursor_row.zip(self.visible_rows.as_ref())
            .map_or(false, |(row, visible)| !visible.rows[row].soft);
        if submits_text {
            self.classify_text_line();
            match self.text_line {
                PreviewTextLine::Unsubmitted(_) => {}
                PreviewTextLine::Screen { first, end, .. } => self.note_screen_submission(first, end),
                _ => self.note_normal_text_work(),
            }
        } else if !hard_end {
            // A hard advance can split a wrap and update recording provenance,
            // but only rows that actually retire can emit Text here.
            self.note_current_row_edit();
        }
        if let Some((row, visible)) = self.cursor_row.zip(self.visible_rows.as_mut()) {
            visible.rows[row].split_wrap();
        }
        if let Some((row, (top, bottom))) = self.cursor_row.zip(self.margin_rows) {
            let motion = downward_motion(row, bottom, self.screen_rows, 1);
            if motion.scrolls == 0 {
                self.cursor_row = Some(motion.row);
                self.position_text_preview(column, true);
                return;
            }
            if !self.alternate_active && RowShift::Scroll.archives(top, bottom, self.screen_rows, false) {
                self.note_full_screen_scroll(1, true);
                self.text_line = column.map_or(PreviewTextLine::Unknown, PreviewTextLine::Unsubmitted);
                return;
            }
            if !self.alternate_active {
                self.shift_visible_rows(top, bottom, 1, false, RowShift::Scroll);
                if self.visible_rows.is_some() {
                    self.position_text_preview(column, true);
                    return;
                }
            }
        }
        if !self.alternate_active && self.margin_rows.map_or(true, |(_, bottom)| self.cursor_row.map_or(true, |row| row == bottom)) {
            match self.margin_rows {
                Some((top, bottom)) if !RowShift::Scroll.archives(top, bottom, self.screen_rows, false) =>
                    self.note_scroll_displacement(Some(displaced_rows(top, bottom, 1, false))),
                _ if !submits_text => self.note_full_screen_scroll(1, false),
                _ => {}
            }
            if self.margin_rows.is_none() {
                self.note_scroll_displacement(None);
            }
        }
        self.forget_text_position();
    }

    fn note_reverse_index(&mut self) {
        self.cluster_active = false;
        self.cursor_location = PreviewCursorLocation::Screen;
        if let Some((row, (top, bottom))) = self.cursor_row.zip(self.margin_rows) {
            let column = self.display_column();
            match reverse_index_row(row, top) {
                Some(row) => self.cursor_row = Some(row),
                None if !self.alternate_active => self.shift_visible_rows(top, bottom, 1, true, RowShift::Scroll),
                None => {}
            }
            self.position_text_preview(column, true);
        } else {
            if !self.alternate_active {
                self.note_scroll_displacement(None);
            }
            self.forget_text_position();
        }
    }

    fn cursor_bounds(&self) -> Option<(usize, usize)> {
        if self.origin? { self.margin_rows } else { Some((0, self.screen_rows - 1)) }
    }

    fn position_text_preview(&mut self, column: Option<usize>, changes_row: bool) {
        self.text_line = match column {
            Some(column) if !changes_row => self.text_line.at_column(column),
            Some(column) if self.visible_rows.is_some() && !self.alternate_active && self.cursor_row.is_some() => {
                PreviewTextLine::Initial(column)
            }
            Some(column) => PreviewTextLine::Known(column),
            None => PreviewTextLine::Unknown,
        };
    }

    fn display_column(&self) -> Option<usize> {
        self.text_line.column().map(|column| column.min(self.columns - 1))
    }

    fn change_tab_stop(&mut self, set: bool) {
        if let Some(column) = self.display_column() {
            if let Some(stops) = &mut self.tab_stops {
                let mask = 1 << (column % 64);
                if set { stops[column / 64] |= mask; } else { stops[column / 64] &= !mask; }
            }
        } else {
            self.tab_stops = None;
        }
    }

    fn save_cursor(&mut self) {
        self.saved_charset = self.charset;
        self.saved_origin = self.origin;
        self.saved_auto_wrap = self.auto_wrap;
        self.saved_cursor = Some(self.capture_preview_position(true));
    }

    fn restore_cursor(&mut self) {
        self.charset = self.saved_charset;
        self.origin = self.saved_origin;
        self.auto_wrap = self.saved_auto_wrap;
        self.cluster_active = false;
        self.restore_preview_position(self.saved_cursor.unwrap_or(PreviewSavedPosition {
            row: Some(0), column: Some(0), ..PreviewSavedPosition::default()
        }));
    }

    fn capture_preview_position(&self, wrap: bool) -> PreviewSavedPosition {
        if let PreviewCursorLocation::ClippedScreen(anchor) = self.cursor_location {
            if !self.alternate_active {
                return PreviewSavedPosition {
                    row: Some(anchor.row),
                    column: Some(anchor.column),
                    wrap_pending: wrap && anchor.wrap_pending,
                    normal_screen: true,
                    ..PreviewSavedPosition::default()
                };
            }
        }
        let archived = match self.cursor_location {
            PreviewCursorLocation::Scrollback(mut anchor) if !self.alternate_active => {
                anchor.wrap_pending &= wrap;
                Some(anchor)
            }
            _ => None,
        };
        PreviewSavedPosition {
            row: self.cursor_row,
            column: self.display_column(),
            wrap_pending: wrap && self.text_line.column() == Some(self.columns),
            archived,
            normal_screen: !self.alternate_active,
            archive_lost: false,
        }
    }

    fn restore_preview_position(&mut self, saved: PreviewSavedPosition) {
        let use_normal_position = saved.normal_screen && !self.alternate_active;
        let project_column = |anchor: CursorAnchor| {
            let anchor = anchor.with_auto_wrap(self.auto_wrap || !use_normal_position);
            let (column, pending) = anchor.visible_column(self.columns);
            column + usize::from(pending)
        };
        let fallback = saved.column.map(|column| project_column(CursorAnchor {
            row: 0, column, wrap_pending: saved.wrap_pending,
        }));
        let bounds = self.cursor_bounds();
        let fallback_row = saved.row.zip(bounds).map(|(row, (top, bottom))| row.clamp(top, bottom));
        let archived = saved.archived.filter(|_| use_normal_position && self.initial_scrollback_retained);
        let retained = archived.and_then(|anchor| self.archive_growth.contains_original_row(anchor.row));
        let column = if let Some(anchor) = archived.filter(|_| retained != Some(false)) {
            let anchor = anchor.with_auto_wrap(self.auto_wrap);
            let column = project_column(anchor);
            let archived_row = bounds.map(|(top, _)| top);
            self.cursor_location = PreviewCursorLocation::Scrollback(anchor);
            if retained == Some(true) {
                self.cursor_row = archived_row;
                Some(column)
            } else {
                // A projected scroll may already have evicted this anchor.
                // Retain coordinates that agree with the saved screen fallback.
                self.cursor_row = fallback_row.filter(|&row| Some(row) == archived_row);
                fallback.filter(|&fallback| fallback == column)
            }
        } else {
            self.cursor_row = fallback_row;
            self.cursor_location = PreviewCursorLocation::Screen;
            if use_normal_position && !saved.archive_lost && saved.archived.is_none() {
                if let Some((row, column)) = saved.row.zip(saved.column) {
                    let anchor = CursorAnchor { row, column, wrap_pending: saved.wrap_pending }.with_auto_wrap(self.auto_wrap);
                    if anchor.row >= self.screen_rows || anchor.column >= self.columns {
                        self.cursor_location = PreviewCursorLocation::ClippedScreen(anchor);
                    }
                }
            }
            fallback
        };
        self.position_text_preview(column, true);
    }

    fn reset_saved_positions(&mut self) {
        self.saved_charset = Charset::default();
        self.saved_origin = Some(false);
        self.saved_auto_wrap = true;
        self.saved_cursor = None;
        self.saved_position = None;
    }

    fn note_row_shift(&mut self, count: usize, shift: RowShift, down: bool) {
        // Keep the upper bound when a preceding command leaves the position uncertain.
        let region = if let Some((top, bottom)) = self.margin_rows {
            let start = if shift == RowShift::LineEdit { self.cursor_row } else { Some(top) };
            if start.map_or(false, |start| !(top..=bottom).contains(&start)) { return; }
            start.map(|start| (start, bottom))
        } else {
            None
        };
        self.row_moves = self.row_moves.saturating_add(count);
        if region.is_some() { self.cursor_location = PreviewCursorLocation::Screen; }
        if self.alternate_active { return; }
        if let Some((top, bottom)) = region {
            self.shift_visible_rows(top, bottom, count, down, shift);
            return;
        }
        self.visible_rows = None;
        if shift == RowShift::Scroll && self.margin_rows.map_or(!down, |(top, bottom)| {
            shift.archives(top, bottom, self.screen_rows, down)
        }) {
            self.note_full_screen_scroll(count.min(self.screen_rows), false);
        }
        if shift == RowShift::Scroll {
            self.note_scroll_displacement(None);
        }
    }

    fn shift_visible_rows(&mut self, top: usize, bottom: usize, count: usize, down: bool, shift: RowShift) {
        if shift.archives(top, bottom, self.screen_rows, down) {
            self.note_full_screen_scroll(count.min(self.screen_rows), true);
        } else {
            if shift == RowShift::Scroll {
                self.note_scroll_displacement(Some(displaced_rows(top, bottom, count, down)));
            }
            if let Some(visible) = &mut self.visible_rows {
                let edges = RowShiftEdges::before_shift(top, bottom, count, down, shift, |row| visible.rows[row].soft);
                let mut recording_gap = false;
                if edges.cut_above {
                    if top != 0 {
                        recording_gap = visible.rows[top - 1].split_wrap();
                    } else {
                        recording_gap = self.initial_tail_continues_on_screen
                            && self.initial_history.back().map_or(false, Row::recording_continues);
                        self.initial_tail_continues_on_screen = false;
                        self.archived_visible_line = None;
                    }
                }
                if let Some(row) = edges.cut_inside {
                    recording_gap |= visible.rows[row].split_wrap();
                }
                visible.shift(top, bottom, count, down);
                // Execution can retain a revised recording across the inserted
                // blanks while splitting the display wrap at this edge.
                if recording_gap {
                    for row in &mut visible.rows[displaced_rows(top, bottom, count, !down)] {
                        row.recording_link = true;
                    }
                }
            }
        }
    }

    fn note_scroll_displacement(&mut self, rows: Option<Range<usize>>) {
        let may_emit = rows.zip(self.visible_rows.as_ref()).map_or(true, |(rows, visible)| {
            let has_pending_text = |index: usize| {
                visible.rows[index].revises || visible.original(index).map_or(false, |original| {
                    self.initial_screen[original].pending_units() != 0
                })
            };
            let mut inspected_end = 0;
            for row in rows {
                if row < inspected_end { continue; }
                if has_pending_text(row) {
                    return true;
                }
                if !visible.original(row).map_or(false, |index| {
                    let original = &self.initial_screen[index];
                    !original.excluded && original.contains_recordable_text()
                }) { continue; }
                // An unchanged fragment can emit if its logical line is revised.
                // Once the line is checked, the same result covers every other
                // displaced fragment up to its end.
                let continues = |index: usize| visible.rows[index].may_continue_recording();
                let first = RecordingLine::start(row, continues);
                if first == 0 && self.initial_scrollback_retained && self.initial_tail_continues_on_screen
                    && (self.initial_history.may_revise_submitted_text() || self.initial_history.pending_units() != 0)
                    && self.initial_history.back().map_or(false, |row| row.soft || row.recording_continues())
                { return true; }
                for index in RecordingLine::through_end(first..self.screen_rows, |&index| continues(index)) {
                    if has_pending_text(index) { return true; }
                    inspected_end = index + 1;
                }
            }
            false
        });
        self.revisits_rows |= may_emit;
        self.may_emit_outside_line_feeds |= may_emit;
    }

    fn graphic(&mut self, c: u32) -> Result<(), i32> {
        if !self.source_was_graphic {
            self.graphic_breaks = GraphemeState::default();
        }
        if self.graphic_breaks.push(self.unicode, c) {
            self.source_count = 0;
        }
        if self.source_count < 256 {
            self.source_graphic[self.source_count] = c;
            self.source_count += 1;
        }
        self.source_was_graphic = true;
        if c == 0xfeff {
            self.cursor_location = PreviewCursorLocation::Screen;
            self.note_current_row_edit();
            // Charge all marks to the busiest starting cell. Cursor movement can
            // only spread them across more cells during this operation.
            let remaining = self.formats_remaining.get_or_insert_with(|| {
                let mut maximum = 0;
                for row in self
                    .initial_screen
                    .iter()
                    .chain(self.extra_screen.into_iter().flatten())
                {
                    let mut previous = u32::MAX;
                    let mut run = 0;
                    for mark in row.format_views() {
                        run = if mark.column == previous { run + 1 } else { 1 };
                        previous = mark.column;
                        maximum = maximum.max(run);
                    }
                }
                256usize.saturating_sub(maximum)
            });
            *remaining = remaining.checked_sub(1).ok_or(RESOURCE)?;
            self.cluster_active = false;
            return Ok(());
        }
        if !self.cluster_active {
            self.cluster_breaks = GraphemeState::default();
        }
        let starts_cluster = self.cluster_breaks.push(self.unicode, c);
        if starts_cluster {
            self.cluster_count = 0;
        }
        if self.cluster_count < 256 {
            self.cluster[self.cluster_count] = c;
            self.cluster_count += 1;
            if starts_cluster {
                self.note_graphic(PreviewGraphic::Cluster);
            } else if let Some(anchor) = self.visible_cluster.filter(|anchor| Some(anchor.row) == self.cursor_row) {
                self.text_line = self.text_line.at_column(anchor.column);
                self.note_graphic(PreviewGraphic::Cluster);
            } else {
                // An archived or reflowed cluster may be on a different row.
                self.note_normal_text_work();
                self.forget_text_position();
            }
        }
        self.cluster_active = true;
        Ok(())
    }
    fn decode_source(&mut self, _source: &Source, payload: &[u8], flush: bool) -> Result<(), i32> {
        #[cfg(windows)]
        if let Some(legacy) = &_source.legacy {
            let mut batch = || {
                let mut preview = legacy.clone_state()?;
                let mut converter = BatchConverter::default();
                for byte in payload
                    .iter()
                    .copied()
                    .map(Some)
                    .chain(flush.then_some(None))
                {
                    for item in preview
                        .decode_byte(&mut converter, byte, legacy_vt_byte(self.escape, byte, self.receive_only), 0)?
                        .into_scalars()
                    {
                        self.emit(item.scalar)?;
                    }
                }
                Ok(())
            };
            return if legacy.requires_apartment() {
                in_receive_apartment(batch)
            } else {
                batch()
            };
        }
        self.decode(payload, flush)
    }

    fn decode(&mut self, payload: &[u8], flush: bool) -> Result<(), i32> {
        let mut offset = 0;
        while offset < payload.len() {
            if self.pending_count == 0
                && self.escape == 0
                && !self.charset.graphics()
                && (0x20..=0x7e).contains(&payload[offset])
            {
                let first = offset;
                while offset < payload.len() && (0x20..=0x7e).contains(&payload[offset]) {
                    offset += 1;
                }
                // The first ASCII scalar may still join a preceding Prepend
                // cluster, including its size limit. Every subsequent pair
                // of printable ASCII scalars is an unconditional boundary.
                self.emit(payload[first] as u32)?;
                if offset - first > 1 {
                    self.note_graphic(PreviewGraphic::AsciiRun(offset - first - 1));
                    let last = payload[offset - 1] as u32;
                    self.source_graphic[0] = last;
                    self.source_count = 1;
                    self.source_was_graphic = true;
                    self.cluster[0] = last;
                    self.cluster_count = 1;
                    self.cluster_active = true;
                }
                continue;
            }
            let byte = payload[offset];
            offset += 1;
            for scalar in decode_utf8_byte(&mut self.pending, &mut self.pending_count, byte)
                .map_err(|_| UNSUPPORTED)?
            {
                self.emit(scalar)?;
            }
        }
        if let Some(scalar) = finish_utf8(flush, &mut self.pending_count) {
            self.emit(scalar)?;
        }
        Ok(())
    }
    fn emit(&mut self, c: u32) -> Result<(), i32> {
        if suppress_initial_bom(&mut self.started, c) {
            return Ok(());
        }
        if is_control(c) {
            self.source_was_graphic = false;
        }
        let unit = interpret_scalar(
            c,
            &mut self.escape,
            &mut self.osc,
            &mut self.string_bytes,
            Parameters::Preview(&mut self.parameters, &mut self.parameter_count),
        )
        .map_err(|_| UNSUPPORTED)?;
        match unit {
            Unit::Ignored | Unit::Bell | Unit::Csi(Csi::Rendition | Csi::CursorStyle(_)) => {}
            Unit::Escape(command) => match command {
                Escape::Designate(slot, graphics) => self.charset.designate(slot, graphics),
                Escape::Save => self.save_cursor(),
                Escape::Restore => self.restore_cursor(),
                Escape::Index(left) => {
                    self.note_line_advance(left, false);
                    self.cluster_active = false;
                }
                Escape::ReverseIndex => self.note_reverse_index(),
                Escape::Reset => {
                    self.charset = Charset::default();
                    self.reset_saved_positions();
                    self.cluster_active = false;
                    self.alternate_active = false;
                    self.return_charset = None;
                    self.return_origin = None;
                    self.return_auto_wrap = None;
                    self.origin = Some(false);
                    self.margin_rows = Some((0, self.screen_rows - 1));
                    self.forget_text_position();
                    self.cursor_row = Some(0);
                    self.cursor_location = PreviewCursorLocation::Screen;
                    self.auto_wrap = true;
                    self.line_feed_returns = false;
                    self.tab_stops = Some(DEFAULT_TABS);
                    self.initial_normal_page_retained = false;
                    self.initial_scrollback_retained = false;
                }
                Escape::Tab => self.change_tab_stop(true),
                Escape::Keypad(_) => {}
            },
            Unit::Csi(Csi::Modes(modes, set, _)) => {
                for mode in modes.into_iter().flatten() {
                    match mode {
                        Mode::Wrap => {
                            self.auto_wrap = set;
                            if !set {
                                self.text_line = self.text_line.at_column(self.display_column().unwrap_or(0));
                                if let PreviewCursorLocation::Scrollback(anchor) | PreviewCursorLocation::ClippedScreen(anchor)
                                    = &mut self.cursor_location
                                {
                                    anchor.wrap_pending = false;
                                }
                            }
                        }
                        Mode::Newline => self.line_feed_returns = set,
                        Mode::Origin => {
                            self.cluster_active = false;
                            self.cursor_location = PreviewCursorLocation::Screen;
                            self.origin = Some(set);
                            self.cursor_row = self.cursor_bounds().map(|(top, _)| top);
                            self.position_text_preview(Some(0), true);
                        }
                        Mode::SaveCursor if set => self.save_cursor(),
                        Mode::SaveCursor => self.restore_cursor(),
                        Mode::Screen(mode) if set != self.alternate_active => {
                            self.forget_text_position();
                            // Entering the alternate page submits normal Text.
                            if set {
                                self.note_normal_text_work();
                                self.margin_rows = None;
                            } else if self.initial_normal_page_retained && self.screen_changes == 0 {
                                // A later return restores the page parked during this batch.
                                self.restores_initial_parked_page = true;
                                if let Some(page) = self.initial_parked {
                                    if (page.columns, page.rows) == (self.columns, self.screen_rows) {
                                        self.cursor_row = Some(page.row);
                                    } else {
                                        self.margin_rows = Some((0, self.screen_rows - 1));
                                        self.saved_cursor = self.saved_cursor.map(|_| PreviewSavedPosition::default());
                                        self.saved_position = self.saved_position.map(|_| PreviewSavedPosition::default());
                                    }
                                }
                            } else {
                                self.margin_rows = None;
                            }
                            self.alternate_active = set;
                            if mode == 1049 {
                                if set {
                                    self.return_charset = Some(self.charset);
                                    self.return_origin = self.origin;
                                    self.return_auto_wrap = Some(self.auto_wrap);
                                } else {
                                    self.origin = self.return_origin.take();
                                    if let Some(saved) = self.return_auto_wrap.take() { self.auto_wrap = saved; }
                                    if let Some(saved) = self.return_charset.take() {
                                        self.charset = saved;
                                    }
                                }
                            }
                            self.cluster_active = false;
                            self.revisits_rows = true;
                            self.screen_changes += 1;
                        }
                        _ => {}
                    }
                }
            }
            Unit::Csi(Csi::Reset) => {
                let column = self.display_column();
                self.reset_saved_positions();
                self.cluster_active = false;
                self.origin = Some(false);
                self.margin_rows = Some((0, self.screen_rows - 1));
                self.cursor_location = PreviewCursorLocation::Screen;
                self.position_text_preview(column, true);
                self.auto_wrap = true;
                self.line_feed_returns = false;
            }
            Unit::Csi(Csi::Reply(_)) => self.reply_count += 1,
            Unit::Csi(Csi::Repeat(count)) => {
                let mut spelling = [0; 256];
                let spelling =
                    copy_graphic(&self.source_graphic[..self.source_count], &mut spelling);
                if spelling.is_empty() {
                    return Ok(());
                }
                let bytes: usize = spelling
                    .iter()
                    .map(|&scalar| char::from_u32(scalar).unwrap().len_utf8())
                    .sum();
                self.repeated_bytes += bytes * count;
                if self.repeated_bytes > 1024 * 1024 {
                    return Err(RESOURCE);
                }
                for _ in 0..count {
                    for &scalar in spelling {
                        self.graphic(scalar)?;
                    }
                }
            }
            Unit::Graphic => return self.graphic(self.charset.graphic(c)),
            Unit::Control if c == 14 || c == 15 => self.charset.invoke(c == 14),
            Unit::Control => {
                if control_clears_archived_cursor(c) { self.cursor_location = PreviewCursorLocation::Screen; }
                match c {
                    8 => self.text_line = self.text_line.at_column(self.display_column().unwrap_or(0).saturating_sub(1)),
                    9 => {
                        let column = self.display_column();
                        let next = column.zip(self.tab_stops.as_ref())
                            .map(|(column, stops)| next_tab_stop(column, self.columns, stops));
                        if next.is_none() || next != column {
                            self.note_current_row_edit();
                        }
                        self.position_text_preview(next, false);
                    }
                    10..=12 => self.note_line_advance(self.line_feed_returns, submits_text_on_advance(c)),
                    13 => self.text_line = self.text_line.at_column(0),
                    _ => {}
                }
                self.cluster_active = false;
            }
            Unit::Csi(Csi::Edit(edit)) => {
                match edit {
                    Edit::ClearTab => {
                        self.change_tab_stop(false);
                        return Ok(());
                    }
                    Edit::ClearTabs => {
                        self.tab_stops = Some([0; 16]);
                        return Ok(());
                    }
                    Edit::SavePosition => {
                        self.saved_position = Some(self.capture_preview_position(false));
                        return Ok(());
                    }
                    Edit::RestorePosition if self.saved_position.is_none() => return Ok(()),
                    Edit::Margins { top, bottom } if scroll_margin_bottom(top, bottom, self.screen_rows).is_none() => return Ok(()),
                    _ => {}
                }
                self.revisits_rows |= !matches!(
                    edit,
                    Edit::EraseScreen(_) | Edit::EraseRow(_) | Edit::EraseCells(_) | Edit::ClearScrollback
                );
                if !matches!(edit, Edit::RestorePosition | Edit::ClearScrollback | Edit::ShiftRows { .. }) {
                    self.cursor_location = PreviewCursorLocation::Screen;
                }
                let column = self.display_column();
                match edit {
                    Edit::ShiftRows { count, shift, down } => {
                        self.note_row_shift(count, shift, down);
                        self.position_text_preview(column, true);
                    }
                    Edit::Position { row, column: target } => {
                        if let Some(row) = row {
                            self.cursor_row = self.cursor_bounds().map(|(top, bottom)| (top + row).min(bottom));
                        }
                        self.position_text_preview(target.map(|column| column.min(self.columns - 1)).or(column), row.is_some());
                    }
                    Edit::Move { rows, columns, line_start } => {
                        if rows != 0 {
                            self.cursor_row = self.cursor_row.zip(self.cursor_bounds()).map(|(row, bounds)| {
                                relative_cursor_coordinate(row, rows, bounds)
                            });
                        }
                        let column = if line_start { Some(0) }
                            else { column.map(|column| relative_cursor_coordinate(column, columns, (0, self.columns - 1))) };
                        self.position_text_preview(column, rows != 0);
                    }
                    Edit::Margins { top, bottom } => {
                        self.margin_rows = scroll_margin_bottom(top, bottom, self.screen_rows).map(|bottom| (top, bottom));
                        self.cursor_row = self.cursor_bounds().map(|(top, _)| top);
                        self.position_text_preview(Some(0), true);
                    }
                    Edit::RestorePosition => {
                        if let Some(saved) = self.saved_position { self.restore_preview_position(saved); }
                    }
                    Edit::ClearScrollback if !self.alternate_active => {
                        self.initial_scrollback_retained = false;
                        self.initial_tail_continues_on_screen = false;
                        self.archived_visible_line = None;
                        if matches!(self.cursor_location, PreviewCursorLocation::Scrollback(_)) {
                            self.cursor_location = PreviewCursorLocation::Screen;
                        }
                    }
                    Edit::EraseRow(_) if !self.initially_blank(self.cursor_row) => self.note_current_row_edit(),
                    Edit::EraseScreen(range) => {
                        self.note_screen_erase(range);
                        if range != EraseRange::All { self.position_text_preview(column, false); }
                    }
                    Edit::EraseCells(_) | Edit::ShiftCells { .. } if !self.initially_blank(self.cursor_row) => {
                        self.note_current_row_edit();
                        self.position_text_preview(column, false);
                    }
                    Edit::MoveTabs { count, forward } => {
                        let next = column.zip(self.tab_stops.as_ref()).map(|(column, stops)| {
                            move_tab_stops(column, count, forward, self.columns, stops)
                        });
                        self.position_text_preview(next, false);
                    }
                    _ => {}
                }
                if !matches!(edit, Edit::ClearScrollback) {
                    self.cluster_active = false;
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Mode {
    Wrap,
    Cursor,
    Paste,
    Newline,
    Origin,
    Insert,
    ApplicationCursor,
    SaveCursor,
    Mouse(u32),
    MouseCoordinates,
    Screen(u32),
}
enum Csi {
    Rendition,
    Modes([Option<Mode>; 32], bool, bool),
    Reset,
    Edit(Edit),
    Reply(Reply),
    Repeat(usize),
    CursorStyle(usize),
}

impl Csi {
    fn preserves_recorded_cells(&self) -> bool {
        matches!(self, Self::Reply(_) | Self::Rendition | Self::CursorStyle(_))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EraseRange {
    After,
    Before,
    All,
}

impl EraseRange {
    fn columns(self, cursor: usize, columns: usize) -> (usize, usize) {
        match self {
            Self::After => (cursor, columns),
            Self::Before => (0, cursor + 1),
            Self::All => (0, columns),
        }
    }
}

enum Edit {
    Position { row: Option<usize>, column: Option<usize> },
    Move { rows: isize, columns: isize, line_start: bool },
    EraseRow(EraseRange),
    EraseScreen(EraseRange),
    ClearScrollback,
    EraseCells(usize),
    ShiftCells { count: usize, insert: bool },
    ShiftRows { count: usize, shift: RowShift, down: bool },
    Margins { top: usize, bottom: Option<usize> },
    MoveTabs { count: usize, forward: bool },
    ClearTab,
    ClearTabs,
    SavePosition,
    RestorePosition,
}

fn scroll_margin_bottom(top: usize, bottom: Option<usize>, rows: usize) -> Option<usize> {
    let bottom = bottom.unwrap_or(rows - 1);
    (top < bottom && bottom < rows).then_some(bottom)
}

fn next_tab_stop(column: usize, columns: usize, stops: &[u64; 16]) -> usize {
    ((column + 1)..columns)
        .find(|&stop| stops[stop / 64] & (1 << (stop % 64)) != 0)
        .unwrap_or(columns - 1)
}

fn move_tab_stops(mut column: usize, count: usize, forward: bool, columns: usize, stops: &[u64; 16]) -> usize {
    for _ in 0..count.min(columns) {
        let next = if forward {
            next_tab_stop(column, columns, stops)
        } else {
            (0..column).rev().find(|&stop| stops[stop / 64] & (1 << (stop % 64)) != 0).unwrap_or(0)
        };
        if next == column { break; }
        column = next;
    }
    column
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowShift {
    Scroll,
    Wrap,
    LineEdit,
}

impl RowShift {
    fn archives(self, top: usize, bottom: usize, rows: usize, down: bool) -> bool {
        self != Self::LineEdit && !down && top == 0 && bottom == rows - 1
    }
}

struct RowShiftEdges {
    cut_above: bool,
    cut_inside: Option<usize>,
}

impl RowShiftEdges {
    fn before_shift(top: usize, bottom: usize, count: usize, down: bool, shift: RowShift,
        soft: impl FnMut(usize) -> bool) -> Self
    {
        let removed = displaced_rows(top, bottom, count, down);
        let count = removed.len();
        let keeps_rows = count < bottom - top + 1;
        let continues_through = (keeps_rows || shift == RowShift::Wrap) && removed.into_iter().all(soft);
        if down {
            Self { cut_above: true, cut_inside: (keeps_rows && !continues_through).then(|| bottom - count) }
        } else {
            Self { cut_above: !continues_through, cut_inside: (keeps_rows && shift != RowShift::Wrap).then_some(bottom) }
        }
    }
}

fn displaced_rows(top: usize, bottom: usize, count: usize, down: bool) -> Range<usize> {
    let count = count.min(bottom - top + 1);
    if down { bottom + 1 - count..bottom + 1 } else { top..top + count }
}

struct ScreenMotion {
    row: usize,
    scrolls: usize,
}

fn downward_motion(row: usize, bottom_margin: usize, height: usize, count: usize) -> ScreenMotion {
    let reaches_margin = row <= bottom_margin;
    let limit = if reaches_margin { bottom_margin } else { height - 1 };
    let space = limit - row;
    ScreenMotion {
        row: row + count.min(space),
        scrolls: if reaches_margin { count.saturating_sub(space) } else { 0 },
    }
}

fn reverse_index_row(row: usize, top_margin: usize) -> Option<usize> {
    (row != top_margin).then_some(row.saturating_sub(1))
}

fn relative_cursor_coordinate(position: usize, offset: isize, (first, last): (usize, usize)) -> usize {
    if offset < 0 {
        position.saturating_sub(offset.unsigned_abs()).max(first)
    } else if offset > 0 {
        position.saturating_add(offset as usize).min(last)
    } else {
        position
    }
}

fn submits_text_on_advance(scalar: u32) -> bool { scalar == 10 }

fn control_clears_archived_cursor(scalar: u32) -> bool { matches!(scalar, 8 | 9 | 13) }

const MAX_REPLIES: usize = 128;

enum Reply {
    Status,
    Position(bool),
    Attributes,
}

fn parse_csi(parameters: &[u8], final_byte: u8) -> Result<Unit, i32> {
    if final_byte == b'p' && parameters == b"!" {
        return Ok(Unit::Csi(Csi::Reset));
    }
    if final_byte == b'q' {
        let style = parameters
            .strip_suffix(b" ")
            .filter(|value| !value.is_empty())
            .and_then(number);
        return Ok(match style {
            Some(style @ 0..=6) => Unit::Csi(Csi::CursorStyle(style)),
            _ => Unit::Ignored,
        });
    }
    let reply = match (final_byte, parameters) {
        (b'n', b"5") => Some(Reply::Status),
        (b'n', b"6") => Some(Reply::Position(false)),
        (b'n', b"?6") => Some(Reply::Position(true)),
        (b'c', b"" | b"0") => Some(Reply::Attributes),
        _ => None,
    };
    if let Some(reply) = reply {
        return Ok(Unit::Csi(Csi::Reply(reply)));
    }
    if final_byte == b'm' {
        let mut groups = 0;
        for parameter in parameters.split(|&byte| byte == b';') {
            groups += 1;
            if groups > 32 || parameter.iter().filter(|&&byte| byte == b':').count() >= 16 {
                return Err(RESOURCE);
            }
        }
        let valid = parameters
            .iter()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b';' | b':'));
        return Ok(if valid {
            Unit::Csi(Csi::Rendition)
        } else {
            Unit::Ignored
        });
    }
    if matches!(final_byte, b'h' | b'l') {
        let private = parameters.starts_with(b"?");
        let mut modes = [None; 32];
        let mut any = false;
        for (index, parameter) in parameters[private as usize..]
            .split(|&byte| byte == b';')
            .enumerate()
        {
            let slot = modes.get_mut(index).ok_or(RESOURCE)?;
            if !parameter.iter().all(u8::is_ascii_digit) {
                return Ok(Unit::Ignored);
            }
            *slot = match (private, parameter) {
                (true, b"7") => Some(Mode::Wrap),
                (true, b"25") => Some(Mode::Cursor),
                (true, b"2004") => Some(Mode::Paste),
                (true, b"1") => Some(Mode::ApplicationCursor),
                (true, b"6") => Some(Mode::Origin),
                (true, b"1048") => Some(Mode::SaveCursor),
                (true, b"9") => Some(Mode::Mouse(9)),
                (true, b"1000") => Some(Mode::Mouse(1000)),
                (true, b"1002") => Some(Mode::Mouse(1002)),
                (true, b"1003") => Some(Mode::Mouse(1003)),
                (true, b"1006") => Some(Mode::MouseCoordinates),
                (true, b"47") => Some(Mode::Screen(47)),
                (true, b"1047") => Some(Mode::Screen(1047)),
                (true, b"1049") => Some(Mode::Screen(1049)),
                (false, b"4") => Some(Mode::Insert),
                (false, b"20") => Some(Mode::Newline),
                _ => None,
            };
            any |= slot.is_some();
        }
        return Ok(if any {
            Unit::Csi(Csi::Modes(modes, final_byte == b'h', private))
        } else {
            Unit::Ignored
        });
    }
    let mut values = [0usize; 2];
    let mut index = 0;
    for &byte in parameters {
        if byte.is_ascii_digit() {
            values[index] = (values[index] * 10 + (byte - b'0') as usize).min(1024);
        } else if byte == b';' && index == 0 && matches!(final_byte, b'H' | b'f' | b'r') {
            index = 1;
        } else {
            return Ok(Unit::Ignored);
        }
    }
    let [first, second] = values;
    let count = first.max(1);
    let displacement = count as isize;
    let start = count - 1;
    let erase_range = |mode| match mode {
        0 => Some(EraseRange::After),
        1 => Some(EraseRange::Before),
        2 => Some(EraseRange::All),
        _ => None,
    };
    let edit = match final_byte {
        b'H' | b'f' => Edit::Position { row: Some(start), column: Some(second.max(1) - 1) },
        b'G' | b'`' => Edit::Position { row: None, column: Some(start) },
        b'd' => Edit::Position { row: Some(start), column: None },
        b'A' | b'F' => Edit::Move { rows: -displacement, columns: 0, line_start: final_byte == b'F' },
        b'B' | b'E' => Edit::Move { rows: displacement, columns: 0, line_start: final_byte == b'E' },
        b'C' => Edit::Move { rows: 0, columns: displacement, line_start: false },
        b'D' => Edit::Move { rows: 0, columns: -displacement, line_start: false },
        b'J' if first == 3 => Edit::ClearScrollback,
        b'J' | b'K' => match erase_range(first) {
            Some(range) if final_byte == b'J' => Edit::EraseScreen(range),
            Some(range) => Edit::EraseRow(range),
            None => return Ok(Unit::Ignored),
        },
        b'X' => Edit::EraseCells(count),
        b'@' | b'P' => Edit::ShiftCells { count, insert: final_byte == b'@' },
        b'L' | b'M' | b'S' | b'T' => Edit::ShiftRows {
            count,
            shift: if matches!(final_byte, b'L' | b'M') { RowShift::LineEdit } else { RowShift::Scroll },
            down: matches!(final_byte, b'L' | b'T'),
        },
        b'r' => Edit::Margins { top: start, bottom: second.checked_sub(1) },
        b'I' | b'Z' => Edit::MoveTabs { count, forward: final_byte == b'I' },
        b'g' if first == 0 => Edit::ClearTab,
        b'g' if first == 3 => Edit::ClearTabs,
        b's' if parameters.is_empty() => Edit::SavePosition,
        b'u' if parameters.is_empty() => Edit::RestorePosition,
        b'b' => return Ok(Unit::Csi(Csi::Repeat(count))),
        _ => return Ok(Unit::Ignored),
    };
    Ok(Unit::Csi(Csi::Edit(edit)))
}

fn copy_graphic<'a>(source: &[u32], copy: &'a mut [u32; 256]) -> &'a [u32] {
    let destination = &mut copy[..source.len()];
    destination.copy_from_slice(source);
    destination
}
#[inline]
fn next_utf8_unit(bytes: &[u8]) -> Option<(Option<u32>, usize)> {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.chars().next().map(|c| (Some(c as u32), c.len_utf8())),
        Err(error) => error.error_len().map(|used| (None, used)),
    }
}

fn decode_utf8_byte(
    pending: &mut [u8; 4],
    count: &mut usize,
    byte: u8,
) -> Result<impl Iterator<Item = u32>, i32> {
    let mut output = [0; 4];
    if *count == 0 && byte.is_ascii() {
        output[0] = byte as u32;
        return Ok(output.into_iter().take(1));
    }
    if *count == pending.len() {
        return Err(RESOURCE);
    }
    pending[*count] = byte;
    *count += 1;
    let mut emitted = 0;
    while *count != 0 {
        let (scalar, used) = match next_utf8_unit(&pending[..*count]) {
            Some((scalar, used)) => (scalar.unwrap_or(0xfffd), used),
            None => break,
        };
        output[emitted] = scalar;
        emitted += 1;
        pending.copy_within(used..*count, 0);
        *count -= used;
    }
    Ok(output.into_iter().take(emitted))
}

fn finish_utf8(flush: bool, count: &mut usize) -> Option<u32> {
    if flush && *count != 0 {
        *count = 0;
        Some(0xfffd)
    } else {
        None
    }
}

fn suppress_initial_bom(started: &mut bool, scalar: u32) -> bool {
    !std::mem::replace(started, true) && scalar == 0xfeff
}

fn number(bytes: &[u8]) -> Option<usize> {
    let mut number = 0usize;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        number = number.checked_mul(10)?.checked_add((b - b'0') as usize)?;
        if number > i32::MAX as usize {
            return None;
        }
    }
    Some(number)
}
const PALETTE: [u32; 16] = [
    0x000000, 0xcd0000, 0x00cd00, 0xcdcd00, 0x0000ee, 0xcd00cd, 0x00cdcd, 0xe5e5e5, 0x7f7f7f,
    0xff0000, 0x00ff00, 0xffff00, 0x5c5cff, 0xff00ff, 0x00ffff, 0xffffff,
];
fn color(fields: &[&[u8]], colon: bool) -> Option<u32> {
    if fields.len() == 2 && fields[0] == b"5" && !fields[1].is_empty() {
        let index = number(fields[1])?;
        if index > 255 {
            return None;
        }
        if index < 16 {
            return Some(PALETTE[index]);
        }
        if index < 232 {
            let index = index - 16;
            let levels = [0, 95, 135, 175, 215, 255];
            return Some(levels[index / 36] << 16 | levels[index / 6 % 6] << 8 | levels[index % 6]);
        }
        return Some((8 + 10 * (index as u32 - 232)) * 0x010101);
    }
    let fields = if fields.len() == 5
        && colon
        && fields[0] == b"2"
        && (fields[1].is_empty() || fields[1] == b"0")
    {
        &fields[1..]
    } else if fields.len() == 4 && fields[0] == b"2" {
        fields
    } else {
        return None;
    };
    if fields[1..].iter().any(|v| v.is_empty()) {
        return None;
    }
    let (r, g, b) = (number(fields[1])?, number(fields[2])?, number(fields[3])?);
    if r > 255 || g > 255 || b > 255 {
        return None;
    }
    Some((r as u32) << 16 | (g as u32) << 8 | b as u32)
}
fn apply_sgr(p: &[u8], style: &mut Style) -> bool {
    let mut parameters: [&[u8]; 32] = [&[]; 32];
    let mut length = 0;
    for parameter in p.split(|b| *b == b';') {
        parameters[length] = parameter;
        length += 1;
    }
    let parts = &parameters[..length];
    let mut applied = false;
    let mut index = 0;
    while index < parts.len() {
        let mut subparameters: [&[u8]; 16] = [&[]; 16];
        let mut length = 0;
        for field in parts[index].split(|b| *b == b':') {
            subparameters[length] = field;
            length += 1;
        }
        let fields = &subparameters[..length];
        let command = number(fields[0]).unwrap_or(usize::MAX);
        if command == 38 || command == 48 {
            let selected = if fields.len() > 1 {
                color(&fields[1..], true)
            } else {
                let length = if index + 1 < parts.len() {
                    match number(parts[index + 1]) {
                        Some(2) => 4,
                        Some(5) => 2,
                        _ => 1,
                    }
                } else {
                    0
                };
                let available = length.min(parts.len() - index - 1);
                let selected = if available == length {
                    color(&parts[index + 1..index + 1 + available], false)
                } else {
                    None
                };
                index += available;
                selected
            };
            if let Some(value) = selected {
                if command == 38 {
                    style.fg = 0x01000000 | value;
                } else {
                    style.bg = 0x01000000 | value;
                }
                applied = true;
            }
        } else if fields.len() == 1 {
            match command {
                0 => {
                    *style = Style::default();
                    applied = true;
                }
                30..=37 | 90..=97 => {
                    style.fg = 0x01000000
                        | PALETTE[if command >= 90 {
                            command - 82
                        } else {
                            command - 30
                        }];
                    applied = true;
                }
                40..=47 | 100..=107 => {
                    style.bg = 0x01000000
                        | PALETTE[if command >= 100 {
                            command - 92
                        } else {
                            command - 40
                        }];
                    applied = true;
                }
                39 => {
                    style.fg = 0;
                    applied = true;
                }
                49 => {
                    style.bg = 0;
                    applied = true;
                }
                _ => {
                    let flag = match command {
                        1 => 1,
                        2 => 2,
                        3 | 23 => 4,
                        4 | 24 => 8,
                        7 | 27 => 16,
                        8 | 28 => 32,
                        9 | 29 => 64,
                        22 => 3,
                        _ => 0,
                    };
                    if flag != 0 {
                        if command < 20 {
                            style.flags |= flag;
                        } else {
                            style.flags &= !flag;
                        }
                        applied = true;
                    }
                }
            }
        }
        index += 1;
    }
    applied
}

#[cfg(test)]
#[path = "recording_work.rs"]
pub(crate) mod recording_work;
