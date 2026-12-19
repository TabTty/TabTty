use crate::unicode::{GraphemeState, Unicode};
use crate::receive::{DecodedUnit, SourceBytes};
use crate::{
    account, CellOrigin, CellView, Effects, FormatView, ReceiveObservation, RowView, ScreenRowView, TextPosition,
    ScreenState, SnapshotView, Stats, LIVE_MODELS,
};
#[cfg(windows)]
use crate::legacy_receive::{in_receive_apartment, BatchConverter, Event, Receiver};
use std::collections::hash_map::DefaultHasher;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::mem::size_of;
use std::ops::Range;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

#[cfg(test)]
std::thread_local! {
    pub(super) static TAB_TAIL_VISITS: std::cell::Cell<usize> = std::cell::Cell::new(0);
    pub(super) static ERASED_COLUMN_VISITS: std::cell::Cell<usize> = std::cell::Cell::new(0);
    pub(super) static TEXT_CONTENT_COLUMN_VISITS: std::cell::Cell<usize> = std::cell::Cell::new(0);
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
pub(crate) use history::MAX_DEPENDENCIES;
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
const MAX_FORMATS_PER_COLUMN: usize = 256;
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

#[derive(Clone, Copy)]
enum CaptureAction { Discard, Submit, Retire }

#[derive(Clone, Copy)]
struct TerminalCapture {
    alternate: bool,
    action: CaptureAction,
}

impl TerminalCapture {
    const SUBMIT: Self = Self { alternate: false, action: CaptureAction::Submit };
    const RETIRE: Self = Self { alternate: false, action: CaptureAction::Retire };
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

    // The last Vec growth can double any capacity below the output bound.
    // The previous allocation overlaps a reallocation, and the final buffer
    // stays live while the managed adapter copies chunks for the writer.
    fn peak_growth(&self, bytes: usize) -> u64 {
        if bytes == 0 { return 0; }
        let growth = if self.bytes.capacity() < bytes { (bytes * 2).max(8) } else { 0 };
        // At least 4093 payload bytes per non-final chunk. Include x64 array
        // headers, alignment, list entries and the list's backing array.
        let chunks = (bytes + 4092) / 4093;
        (growth + bytes + chunks * 48 + 64) as u64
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

    fn escape_marker(&mut self, sequence: &[u8]) -> Result<(), i32> {
        let spelling = sequence.strip_prefix(&[27]).ok_or(RESOURCE)?;
        self.append(b"!![[ESC:");
        self.quoted(std::str::from_utf8(spelling).map_err(|_| RESOURCE)?);
        self.append(b"]]!!");
        Ok(())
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
            origin: CellOrigin::Ordinary,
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
struct CellShift {
    start: usize,
    count: usize,
    columns: usize,
    insert: bool,
}

impl CellShift {
    fn project(self, column: usize) -> usize {
        if column < self.start { column }
        else if self.insert { (column + self.count).min(self.columns - 1) }
        else { column.saturating_sub(self.count).max(self.start) }
    }
}

#[derive(Clone, Copy)]
struct LogicalPosition { id: i64, utf16: i64, stored: i64 }
#[derive(Clone, Copy)]
struct RowContinuation(Option<LogicalPosition>);

struct RowAdvance {
    row_id: i64,
    continuation: RowContinuation,
}

impl RowAdvance {
    fn apply(self, next: &mut Row) {
        if next.id == self.row_id { return; }
        next.start_after(self.continuation);
    }
}

impl LogicalPosition {
    fn start(id: i64) -> Self { Self { id, utf16: 0, stored: 0 } }
}

struct Row {
    id: i64,
    logical: LogicalPosition,
    // Included only by ranges crossing into this logical line.
    entry_revision: i64,
    break_revision: i64,
    revision: i64,
    content_revision: i64,
    tab_revision: u64,
    cells: Vec<CellView>,
    arena: Vec<u16>,
    plain: Vec<u16>,
    // Trailing display cells with no corresponding received history text.
    display_padding: u16,
    positions: Vec<TextPosition>,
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
    positioned_graphic_query: std::cell::Cell<PositionedGraphicQuery>,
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

// Complementary prefix and suffix queries share one empty interval and
// one witness. A 1,024-column row needs 10 bits for the start, 11 for the
// exclusive end and 11 for the one-based witness (zero means absent).
#[derive(Clone, Copy, Default)]
#[repr(transparent)]
struct PositionedGraphicQuery(u32);

impl PositionedGraphicQuery {
    const END_SHIFT: u32 = 10;
    const WITNESS_SHIFT: u32 = 21;
    const RANGE_MASK: u32 = (1 << Self::WITNESS_SHIFT) - 1;

    fn empty_columns(self) -> Range<usize> {
        let start = self.0 & ((1 << Self::END_SHIFT) - 1);
        let end = (self.0 & Self::RANGE_MASK) >> Self::END_SHIFT;
        start as usize..end as usize
    }

    fn witness(self) -> Option<usize> {
        ((self.0 >> Self::WITNESS_SHIFT) as usize).checked_sub(1)
    }

    fn with_witness(self, column: usize) -> Self {
        Self((self.0 & Self::RANGE_MASK) | ((column as u32 + 1) << Self::WITNESS_SHIFT))
    }

    fn with_empty_columns(self, columns: Range<usize>) -> Self {
        Self((self.0 & !Self::RANGE_MASK) | columns.start as u32 | ((columns.end as u32) << Self::END_SHIFT))
    }

    fn invalidate(&mut self, columns: Range<usize>) {
        let empty = self.empty_columns();
        if self.witness().map_or(false, |column| columns.contains(&column)) {
            self.0 &= Self::RANGE_MASK;
        }
        if columns.start < empty.end && empty.start < columns.end {
            self.0 &= !Self::RANGE_MASK;
        }
    }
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
// The prefix before the rightmost wide glyph has been measured on this row.
const KNOWN_MARGIN_PREFIX: u8 = 16;
// A projected row can carry erased wide cells after a tab. The bit lets
// ordinary narrow edits skip searching for that provenance.
const HAS_ERASED_WIDE_TAB_TAIL: u8 = 128;

const ROW_DIRTY: u8 = 1;
const ERASED_WRAP: u8 = 2;
const TRAILING_WRAP: u8 = 4;
const FORMAT_WRAP: u8 = 8;
const SHIFTED_CONTINUATION: u8 = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
enum HistoryTail {
    End,
    Graphic,
    Format,
}

#[derive(Clone, Copy)]
struct TabFollower {
    row_id: i64,
    revision: i64,
    tab_revision: u64,
    first: usize,
    end: usize,
    contiguous: bool,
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

const PRECEDING_FORMAT: u8 = 32;
// A received mark can anchor columns even if reflow moves it to column zero.
const POSITIONED_FORMAT: u8 = 16;
const PROJECTED_FORMAT_ANCHOR: u8 = 8;
const SHIFTED_FORMAT_ANCHOR: u8 = 4;
const UNWRITTEN_FORMAT: u8 = 1;
const RETIRING_FORMAT: u8 = 2;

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
            // Deleting every cell before a pending-wrap mark moves it to
            // this fragment's start. It must no longer follow the preceding
            // fragment when a subsequent resize restores the same boundary.
            if mark.column == 0 { *flags &= !PRECEDING_FORMAT; }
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

fn through_end<T>(rows: impl Iterator<Item = T>, mut soft: impl FnMut(&T) -> bool) -> impl Iterator<Item = T> {
    let mut continues = true;
    rows.take_while(move |row| std::mem::replace(&mut continues, soft(row)))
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

}

struct RowItem<'a> {
    text: &'a [u16],
    column: usize,
    width: u16,
    revision: i64,
    blank: bool,
}

struct RowItems<'a> {
    row: &'a Row,
    column: usize,
    end: usize,
    formats: std::iter::Peekable<std::slice::Iter<'a, FormatView>>,
}

impl<'a> Iterator for RowItems<'a> {
    type Item = RowItem<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let column = self.column;
            if let Some(mark) = self.formats.next_if(|mark| mark.column as usize == column) {
                return Some(RowItem {
                    text: &[0xfeff],
                    column,
                    width: 0,
                    revision: mark.revision,
                    blank: false,
                });
            }
            if column >= self.end { return None; }
            let cell = self.row.cells.get(column).copied();
            self.column += 1;
            if cell.map_or(false, |cell| cell.width < 0) { continue; }
            let graphic = cell.filter(|cell| cell.width > 0);
            return Some(RowItem {
                text: graphic.map_or(&[32u16][..], |cell| self.row.text(cell)),
                column,
                width: graphic.map_or(1, |cell| cell.width as u16),
                revision: cell.map_or(0, |cell| cell.revision),
                blank: graphic.is_none(),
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
            entry_revision: 0,
            break_revision: 0,
            revision: 1,
            content_revision: 1,
            tab_revision: 0,
            cells: Vec::with_capacity(columns),
            arena: Vec::with_capacity(columns * 2),
            plain: Vec::new(),
            display_padding: 0,
            positions: Vec::new(),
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
            soft: false,
            state: ROW_DIRTY,
        }
    }
    fn recycle(&mut self, id: i64) {
        self.id = id;
        self.logical = LogicalPosition::start(id);
        self.entry_revision = 0;
        self.break_revision = 0;
        self.revision = 1;
        self.content_revision = 1;
        self.tab_revision = 0;
        self.cells.clear();
        self.graphics = GraphicColumns::default();
        self.positioned_wrap_anchors = PositionedWrapAnchors::default();
        self.positioned_graphic_query.set(Default::default());
        self.arena.clear();
        self.plain.clear();
        self.display_padding = 0;
        self.positions = Vec::new();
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
        self.soft = false;
        self.state = ROW_DIRTY;
    }
    fn dirty(&self) -> bool { self.state & ROW_DIRTY != 0 }
    fn bytes(&self) -> usize {
        self.cells.capacity() * size_of::<CellView>()
            + self.arena.capacity() * 2
            + self.plain.capacity() * 2
            + self.positions.capacity() * size_of::<TextPosition>()
            + self.tabs.capacity() * size_of::<TabSpan>()
            + self.formats.as_ref().map_or(0, |formats| formats.bytes())
    }
    fn change_tab_revision(&mut self) { self.tab_revision = self.tab_revision.wrapping_add(1); }
    fn potential_units(&self) -> u64 {
        (self.arena.len()
            + self.cells.len().max(usize::from(self.wrapped_columns.max(self.display_wrap_columns)))
            + self.tab_extent()
            + self.format_units()) as u64
    }
    fn plain_growth_bound(&self) -> u64 {
        self.potential_units() * 32 + 128
    }
    fn contains_recordable_text(&self) -> bool {
        self.wrapped_columns != 0 || self.has_text_content()
    }
    fn has_history_content(&self) -> bool {
        self.has_live_graphic() || !self.format_views().is_empty()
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
        self.format_views().len() + self.last_format_column()
    }
    fn format_views(&self) -> &[FormatView] {
        self.formats.as_ref().map_or(&[], |formats| formats.views.as_slice())
    }

    fn max_formats_per_column(&self, columns: usize) -> usize {
        let mut run = FormatRun::default();
        for mark in self.format_views().iter().take_while(|mark| mark.column as usize <= columns) {
            run.push(mark.column as usize);
        }
        run.maximum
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
        if end - start >= MAX_FORMATS_PER_COLUMN {
            return Err(RESOURCE);
        }
        let index = end;
        self.formats.get_or_insert_with(Box::default).insert(
            index,
            FormatView {
                revision,
                column,
                scalar: 0xfeff,
            },
            flags,
        );
        self.invalidate();
        Ok(index)
    }

    fn receive_format(&mut self, column: usize, revision: i64, preceding_fragment: bool, recording: bool) -> Result<(), i32> {
        // A received mark anchors the gap from the last graphic up to its
        // display address, including slots retained across earlier reflows.
        let gap = (self.wrap_padding_flags & STABLE_WRAP_PROJECTION != 0).then(|| self.recording_end(false)..column);
        let fills_exposed_tail = self.fills_exposed_tab_tail(column);
        let flags = if preceding_fragment { PRECEDING_FORMAT } else if column != 0 { POSITIONED_FORMAT } else { 0 };
        self.stamp_addressed_gap(column, revision);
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
        Ok(())
    }

    fn retain_formats(&mut self, mut keep: impl FnMut(&FormatView) -> bool) {
        let formats = match &mut self.formats { Some(formats) => formats, None => return };
        let flags = &mut formats.flags;
        let positioned = &mut formats.positioned;
        let mut index = 0;
        let mut retained = 0;
        formats.views.retain(|mark| {
            let keep = keep(mark);
            if keep {
                if !flags.is_empty() { flags[retained] = flags[index]; }
                retained += 1;
            } else if flags.get(index).map_or(false, |&flags| flags & POSITIONED_FORMAT != 0) {
                *positioned -= 1;
            }
            index += 1;
            keep
        });
        flags.truncate(retained);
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
        // A later fragment or zero-width mark can keep erased cells in
        // history as spaces. Retain their revisions and any earlier gap.
        let retain = start.max(self.history_gap_end()).max(self.last_format_column());
        while self.cells.len() > retain && self.cells.last()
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
            cell.origin == CellOrigin::CoveredSpace || cell.width == 1 && self.text(*cell) == [32]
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
            origin: CellOrigin::Ordinary,
            glyph_flags: 0,
            anchors_wrap_padding: false,
            blank: Default::default(),
        };
        if width == 2 {
            self.cells[column + 1] = CellView {
                width: -1,
                origin: if covered_input_space { CellOrigin::CoveredSpace } else { CellOrigin::Ordinary },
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
        self.stamp_addressed_gap(column, revision);
        if self.write(column, value, width, style, revision)? {
            if self.erased_wrap() {
                // Keep the physical span. Its trailing blanks remain display
                // padding until a later fragment has content.
                self.wrapped_columns = self.display_wrap_columns;
            }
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
            if clears_wide_tail && !inside_narrow_wrap
                && (value != [32] || !self.recorded_wrap_padding.is_empty())
            {
                self.trim_projected_wrap();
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
        {
            return;
        }
        if column < start {
            self.recorded_wrap_padding = 0..0;
        } else {
            self.recorded_wrap_padding.start = ((column + width) as u16).min(self.recorded_wrap_padding.end);
        }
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
        let tab_extent = if self.tabs.is_empty() { None } else { Some(self.recording_end(true)) };
        let tab_revision = self.tab_revision;
        let margin_cache = self.unaffected_margin_cache(end);
        let old_tail = self.history_suffix_length();
        let text_changed = self.clear_glyph_cells(start..end, revision, tab_glyph);
        let formats = self.format_views();
        let first = formats.partition_point(|mark| (mark.column as usize) < start);
        let removes_format = formats.get(first).map_or(false, |mark| (mark.column as usize) < end);
        if removes_format {
            // Removing a mark exposes the underlying history item even when
            // erasing the cell alone would have left a blank unchanged.
            let column = formats[first].column as usize;
            self.retain_formats(|mark| !(start..end).contains(&(mark.column as usize)));
            self.stamp_history_cells(column, end.min(self.history_columns()), revision);
        }
        let shortened_tab_tail = tab_extent.map_or(false, |end| end > self.recording_end(true));
        let content_changed = text_changed || removes_format || shortened_tab_tail;
        if content_changed {
            self.record_shortened_suffix(old_tail, revision);
            self.invalidate();
            self.wrap_padding_flags |= margin_cache;
        } else {
            self.revision += 1;
        }
        if content_changed || self.tab_revision != tab_revision {
            // An erase adjoining the projected gap can extend that gap.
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
                }
            }
            // Keep projected display columns when a narrowed tab loses
            // cells. The unused part of that tab contributes no Text.
            let live = self.recording_end(false) as u16;
            if self.soft && self.trimmed_wrap_padding() && text_changed && live < self.wrapped_columns
                && end >= usize::from(self.wrapped_columns) && self.wrapped_columns >= self.reflow_padding_width
            {
                self.recorded_wrap_padding = live..self.wrapped_columns;
            } else if !self.soft || !self.recorded_wrap_padding.is_empty() {
                self.trim_projected_wrap();
            }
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
        shift: CellShift,
        content_end: usize,
        style: Style,
        revision: i64,
        unpositioned_tail: bool,
    ) {
        let CellShift { start, count, columns, insert } = shift;
        let moves_recording_extent = unpositioned_tail && self.soft && !self.trimmed_wrap_padding()
            && self.recorded_wrap_padding.is_empty() && usize::from(self.wrapped_columns) <= content_end;
        let shifts_text = self.shift_reaches_body(start, content_end);
        let old_tail = self.history_suffix_length();
        if !shifts_text && (start >= self.cells.len() && style == Style::default()
            || start + 1 == columns && self.cells.get(start).map_or(false, |cell| cell.width == 0 && cell.style() == style)
        ) {
            return;
        }
        if start < usize::from(self.recorded_wrap_padding.end) {
            self.recorded_wrap_padding.end = self.recorded_wrap_padding.end.min(start as u16);
        }
        let mut clipped_wide = false;
        if insert {
            if self.cells.get(start).map_or(false, |cell| cell.width == -1) {
                self.clear_cells(start, start + 1, revision);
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
        if !shifts_text {
            self.revision += 1;
            return;
        }
        self.shift_tabs(shift);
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
        } else {
            self.trim_projected_wrap();
        }
        if let Some(formats) = &mut self.formats {
            let first = formats.views.partition_point(|mark| (mark.column as usize) < start);
            let delete_end = formats.views.partition_point(|mark| (mark.column as usize) < start + count);
            let retain_end = if insert {
                formats.views.partition_point(|mark| mark.column as usize <= columns - count)
            } else { formats.views.len() };
            let removed = if insert { retain_end..formats.views.len() } else { first..delete_end };
            formats.remove_columns_and_shift(removed, first, count, insert, revision);
        }
        // Deletion can expose implicit spaces through the end of the wrap.
        // Materialize those history positions before stamping the shifted suffix.
        let end = self.cells.len().max(self.history_gap_end()).max(self.last_format_column());
        self.stamp_history_cells(start, end, revision);
        self.record_shortened_suffix(old_tail, revision);
        self.change_tab_revision();
        self.invalidate();
    }
    fn shift_tabs(&mut self, shift: CellShift) {
        let CellShift { start, count, columns, insert } = shift;
        let (start, count, columns) = (start as u16, count as u16, columns as u16);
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
        let old_extent = self.soft.then(|| self.display_blank_extent());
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
            return erased;
        }
        let added = self.tabs.len() - span_count;
        self.keep_interior_wrap_padding(usize::from(self.tabs[index].start), 0, false);
        self.keep_interior_wrap_padding(usize::from(self.tabs[index + added - 1].end) - 1, 1, false);
        // Even an intact tab can extend the gap before a continuation.
        // Refresh the cached text and its offsets together in that case.
        if old_extent.map_or(false, |end| end != self.display_blank_extent())
            || self.tabs[index..].first().map_or(false, |span| span.origin == tab.origin && !span.intact()) {
            self.state |= ROW_DIRTY;
            self.revision += 1;
        }
        self.change_tab_revision();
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

    fn tab_extent(&self) -> usize {
        self.tabs.last().map_or(0, |tab| usize::from(tab.end))
    }

    fn display_blank_extent(&self) -> usize {
        // Inserting cells can move an intact tab past the original wrap.
        // Its full span separates this fragment from the next glyph.
        // Even a zero-width format on a later row has a display address.
        // Terminal recording can omit columns that precede that address.
        if self.soft {
            let extent = if self.state & FORMAT_WRAP != 0 {
                self.wrapped_columns.max(self.display_wrap_columns)
            } else { self.wrapped_columns };
            return self.tab_extent().max(usize::from(extent));
        }
        self.tabs.iter().filter(|tab| !tab.intact())
            .map(|tab| usize::from(tab.end))
            .max().unwrap_or(0)
            .max(usize::from(self.wrapped_columns))
    }

    // A soft boundary is interior only when more text follows on the
    // same logical line. A tab or a saved cursor can occupy several empty
    // fragments without contributing any characters of its own.
    fn mark_history_tails(rows: &mut VecDeque<Row>) {
        Self::update_history_tails(rows, 0..rows.len(), None);
    }

    // Recompute the edited interval and any empty fragments leading into it.
    // The first preceding text or hard boundary isolates the earlier rows.
    // Return the continuation state only if the gap reaches scrollback.
    fn update_history_tails(rows: &mut VecDeque<Row>, edited: Range<usize>, edit_stamp: Option<i64>) -> Option<HistoryTail> {
        let mut follows = rows.get(edited.end).map_or(HistoryTail::End, Row::history_start);
        for index in (0..edited.end).rev() {
            let row = &mut rows[index];
            if index < edited.start && !row.soft { return None; }
            row.set_history_tail(follows, edit_stamp);
            let anchored = row.has_history_content();
            if index < edited.start && anchored { return None; }
            follows = row.history_start();
            if row.state & SHIFTED_CONTINUATION != 0 {
                row.state &= !SHIFTED_CONTINUATION;
                if let Some(stamp) = edit_stamp {
                    Self::stamp_following_item(rows, index + 1, stamp);
                }
            }
        }
        Some(follows)
    }

    fn history_start(&self) -> HistoryTail {
        if self.has_live_graphic() { HistoryTail::Graphic }
        else if !self.format_views().is_empty() { HistoryTail::Format }
        else { self.history_tail() }
    }

    fn history_tail(&self) -> HistoryTail {
        if !self.has_interior_wrap() { HistoryTail::End }
        else if self.state & FORMAT_WRAP != 0 { HistoryTail::Format }
        else { HistoryTail::Graphic }
    }

    fn set_history_tail(&mut self, follows: HistoryTail, edit_stamp: Option<i64>) {
        if !self.soft || self.history_tail() == follows { return; }
        let old_extent = self.display_blank_extent();
        let was_interior = self.has_interior_wrap();
        self.state &= !(TRAILING_WRAP | FORMAT_WRAP);
        self.state |= match follows {
            HistoryTail::End => TRAILING_WRAP,
            HistoryTail::Format => FORMAT_WRAP,
            HistoryTail::Graphic => 0,
        };
        let end = self.display_blank_extent();
        if end != old_extent {
            self.revision += 1;
            self.state |= ROW_DIRTY;
        }
        if let Some(stamp) = edit_stamp.filter(|_| self.has_interior_wrap()) {
            self.stamp_history_gap(if was_interior { old_extent } else { 0 }, end, stamp);
        }
    }

    // A resize between erasure and a later write can put the entire
    // interval on one row. It then has no wrap transition to stamp.
    fn stamp_addressed_gap(&mut self, column: usize, stamp: i64) {
        // The graphics extent is an upper bound after erasure. Only an
        // adjacent glyph proves that there is no gap before this write.
        if column == 0 || self.cells.get(column - 1).map_or(false, |cell| cell.width != 0) {
            return;
        }
        self.stamp_history_gap(self.history_gap_end(), column, stamp);
    }

    fn stamp_history_gap(&mut self, previous: usize, end: usize, stamp: i64) {
        // Only the newly visible synthetic suffix changes. A typed space
        // belongs to the surviving text and keeps its original revision.
        if previous >= end { return; }
        self.stamp_history_cells(self.text_end().max(previous), end, stamp);
    }

    fn stamp_history_cells(&mut self, start: usize, end: usize, stamp: i64) {
        if start >= end { return; }
        if self.cells.len() < end {
            self.cells.resize(end, CellView::blank(Style::default()));
        }
        for cell in &mut self.cells[start..end] { cell.revision = stamp; }
    }

    fn has_interior_wrap(&self) -> bool {
        self.soft && self.state & TRAILING_WRAP == 0
    }

    // Cells inside a wrap leave history spaces when erased. Beyond it,
    // removing a glyph or format shifts the next fragment or hard break.
    fn history_suffix_length(&self) -> usize {
        let end = self.history_gap_end();
        if self.graphics.extent() <= end && self.format_views().is_empty() { return 0; }
        self.text_end().saturating_sub(end) + self.format_views().len()
    }

    fn record_shortened_suffix(&mut self, previous: usize, stamp: i64) {
        if previous == 0 || previous <= self.history_suffix_length() { return; }
        if self.soft {
            self.state |= SHIFTED_CONTINUATION;
        } else {
            self.break_revision = stamp;
        }
    }

    // A trailing soft wrap can contain no history units. The next item
    // then belongs to a later fragment, possibly the hard break itself.
    fn stamp_following_item(rows: &mut VecDeque<Row>, start: usize, stamp: i64) {
        for row in rows.iter_mut().skip(start) {
            if row.soft && !row.has_history_content() && row.history_gap_end() == 0 { continue; }
            row.stamp_first_history_item(stamp);
            break;
        }
    }

    fn stamp_first_history_item(&mut self, stamp: i64) {
        if let Some(mark) = self.formats.as_mut().and_then(|f| f.views.first_mut()).filter(|m| m.column == 0) {
            mark.revision = stamp;
        } else if self.has_history_content() || self.history_gap_end() != 0 {
            self.stamp_history_cells(0, 1, stamp);
        } else if !self.soft {
            self.break_revision = stamp;
        }
    }

    fn history_gap_end(&self) -> usize {
        if self.has_interior_wrap() { self.display_blank_extent() } else { 0 }
    }

    fn history_columns(&self) -> usize {
        self.text_end().max(self.history_gap_end())
    }

    fn history_padding(&self) -> usize {
        if self.has_interior_wrap() { 0 } else { self.display_padding as usize }
    }

    fn recording_end(&self, continues: bool) -> usize {
        let end = self.text_end().max(self.tab_extent());
        if continues { end.max(usize::from(self.wrapped_columns)) } else { end }
    }

    fn shift_reaches_body(&self, column: usize, content_end: usize) -> bool {
        column < content_end
            || self.format_views().last().map_or(false, |mark| mark.column as usize == column)
    }

    fn wide_tail_covers_input_space(&self, column: usize) -> bool {
        self.cells.get(column + 1).map_or(false, |cell| cell.width == -1 && cell.origin == CellOrigin::CoveredSpace)
    }

    fn reflow_columns(&self) -> usize {
        self.cells.len().max(self.tab_extent())
            .max(self.last_format_column())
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
        self.positioned_graphic_query.set(Default::default());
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

    fn invalidate_positioned_graphics(&self, columns: Range<usize>) {
        let mut query = self.positioned_graphic_query.get();
        query.invalidate(columns);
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
        if let Some(column) = old.witness().filter(|column| columns.contains(column)) {
            if self.cells.get(column).map_or(false, owns_position) { return true; }
        }
        let empty = old.empty_columns();
        if empty.start <= columns.start && columns.end <= empty.end { return false; }
        let end = columns.end.min(self.cells.len());
        if columns.start >= end { return false; }
        let witness = self.cells[columns.start..end].iter().position(owns_position).map(|offset| columns.start + offset);
        let next = match witness {
            Some(column) => old.with_witness(column),
            None => old.with_empty_columns(columns.start..end),
        };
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

    fn has_positioned_space_before(&self, end: usize, cache: &mut Option<PositionedSpace>) -> bool {
        let is_space = |cell: &CellView| {
            #[cfg(test)]
            TEXT_CONTENT_COLUMN_VISITS.with(|n| n.set(n.get() + 1));
            cell.width > 0 && cell.anchors_wrap_padding && self.text(*cell) == [32]
        };
        if self.positioned_wrap_anchors.is_empty() { return false; }
        let end = end.min(self.cells.len());
        let (mut witness, checked) = cache.filter(|entry| entry.row == self.id)
            .map_or((usize::MAX, 0), |PositionedSpace { revision, witness, checked, .. }| {
                if revision == self.content_revision { (witness, checked) }
                else { (self.cells.get(witness).filter(|cell| is_space(cell)).map_or(usize::MAX, |_| witness), 0) }
            });
        if witness < end {
            *cache = Some(PositionedSpace { row: self.id, revision: self.content_revision, witness, checked });
            return true;
        }
        if let Some(column) = self.positioned_wrap_anchors.single_column() {
            witness = self.cells.get(column).filter(|cell| is_space(cell)).map_or(usize::MAX, |_| column);
        } else if checked < end {
            if let Some(offset) = self.cells[checked..end].iter().position(is_space) { witness = checked + offset; }
        }
        *cache = Some(PositionedSpace { row: self.id, revision: self.content_revision, witness, checked: checked.max(end) });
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

    fn row_items(&self, end: usize) -> RowItems<'_> {
        RowItems {
            row: self,
            column: 0,
            end,
            formats: self.format_views().iter().peekable(),
        }
    }

    fn display_items(&self) -> RowItems<'_> {
        self.row_items(self.cells.len().max(self.display_blank_extent())
            .max(self.last_format_column()))
    }

    fn history_text(&self) -> &[u16] {
        &self.plain[..self.plain.len() - self.history_padding()]
    }

    fn spans(&self, mut visit: impl FnMut(usize, usize) -> bool) {
        if self.positions.is_empty() {
            for offset in 0..self.history_text().len() {
                if !visit(offset, offset + 1) { break; }
            }
        } else {
            for position in &self.positions[..self.positions.len() - self.history_padding()] {
                if !visit(position.start as usize, position.end as usize) { break; }
            }
        }
    }

    fn continuation(&self) -> RowContinuation {
        let stored = if self.positions.is_empty() { self.plain.len() } else { self.positions.len() };
        self.continuation_after(self.history_text().len(), stored - self.history_padding())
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
        let blanks = self.history_columns();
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

    fn wrap(&mut self, column: usize, stamp: i64) -> RowAdvance {
        // A wide glyph can wrap before a write reaches the addressed cell.
        // The intervening blanks then become visible on the outgoing row.
        let previous = self.history_gap_end();
        let transition = self.advance(true, column);
        self.stamp_history_gap(previous, self.history_gap_end(), stamp);
        transition
    }

    fn hard_break(&mut self, stamp: i64) -> RowAdvance {
        // A restored newline is a new history item. Advancing over an
        // unchanged explicit break must leave its proof intact.
        if self.soft { self.break_revision = stamp; }
        self.advance(false, 0)
    }

    fn advance(&mut self, soft: bool, column: usize) -> RowAdvance {
        if self.state & FORMAT_WRAP != 0 { self.state |= ROW_DIRTY; }
        self.state &= !(ERASED_WRAP | TRAILING_WRAP | FORMAT_WRAP);
        if self.soft != soft {
            self.soft = soft;
            self.revision += 1;
            if !soft { self.trim_recording_wrap(); }
        }
        self.display_wrap_columns = if soft { column.max(self.recording_end(false)) as u16 } else { 0 };
        if soft {
            let columns = self.recording_end(false).max(column) as u16;
            if self.wrapped_columns != columns {
                self.wrapped_columns = columns;
                self.state |= ROW_DIRTY;
            }
            let column = usize::from(columns);
            let keep_formats = self.format_views().last().map_or(false, |mark| mark.column as usize == column);
            if keep_formats {
                self.formats.as_mut().unwrap().attach_wrap_boundary(column);
            }
        }
        RowAdvance {
            row_id: self.id,
            continuation: self.retiring_continuation(),
        }
    }

    fn trim_projected_wrap(&mut self) {
        if self.trimmed_wrap_padding() {
            self.wrapped_columns = self.wrapped_columns.min(self.recording_end(false) as u16);
        }
    }

    fn restore_erased_wrap(&mut self, stamp: i64) {
        // Reflow can split an erased interval across several rows. Restoring
        // its physical width can expose more spaces than the tail change did.
        let previous = self.history_gap_end();
        self.wrapped_columns = self.display_wrap_columns;
        self.state &= !(ERASED_WRAP | TRAILING_WRAP);
        self.stamp_history_gap(previous, self.display_blank_extent(), stamp);
        self.invalidate();
    }

    fn erased_wrap(&self) -> bool {
        self.soft && self.state & ERASED_WRAP != 0
    }

    fn erase_wrap_suffix(&mut self) {
        if self.soft {
            if !self.has_text_content() { self.trim_recording_wrap(); }
            self.state |= ERASED_WRAP | ROW_DIRTY;
        }
    }

    fn trim_recording_wrap(&mut self) {
        if self.wrapped_columns == 0 { return; }
        self.wrapped_columns = 0;
        self.state |= ROW_DIRTY;
    }

    fn refresh_plain(&mut self) {
        if !self.dirty() { return; }
        let mut plain = std::mem::take(&mut self.plain);
        plain.clear();
        if self.cells.last().map_or(false, |cell| cell.width != 0) {
            plain.reserve(self.cells.len());
        }
        let mut positions = Vec::new();
        self.display_padding = self.visit_display(self.display_blank_extent(), |text, column, width|
            append_display(&mut plain, &mut positions, text, column, width));
        self.plain = plain;
        self.positions = positions;
        self.state &= !ROW_DIRTY;
    }

    fn visit_display(&self, blank_end: usize, mut visit: impl FnMut(&[u16], usize, u16)) -> u16 {
        let mut column = 0;
        for item in self.display_items().filter(|item| !item.blank) {
            for blank_column in column..item.column {
                visit(&[32], blank_column, 1);
            }
            visit(item.text, item.column, item.width);
            column = column.max(item.column + item.width as usize);
        }
        for blank_column in column..blank_end {
            visit(&[32], blank_column, 1);
        }
        // Received spaces are glyphs and have already advanced column.
        blank_end.saturating_sub(column) as u16
    }
    fn last_format_column(&self) -> usize {
        self.format_views().last().map_or(0, |mark| mark.column as usize)
    }

    fn text_end(&self) -> usize {
        self.cells
            .iter()
            .rposition(|cell| cell.width != 0)
            .map_or(0, |last| last + 1)
            .max(self.last_format_column())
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ParserState {
    #[default]
    Ground,
    Escape,
    Csi,
    String,
    StringEscape,
    Intermediate,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ControlParser {
    escape: ParserState,
    osc: bool,
    string_bytes: usize,
}

#[derive(Default)]
struct Source {
    #[cfg(windows)]
    legacy: Option<Receiver>,
    pending: SourceBytes,
    started: bool,
    parser: ControlParser,
    parameters: Vec<u8>,
    last_graphic: Vec<u32>,
    graphic_breaks: GraphemeState,
    last_was_graphic: bool,
    escape_interval: u32,
    text_sequence: Vec<u8>,
    decoded_sequence: Vec<u8>,
    text_sequence_split: bool,
}

impl Source {
    fn clear_text_sequence(&mut self, split: bool) {
        self.text_sequence.clear();
        self.decoded_sequence.clear();
        self.text_sequence_split = split;
    }

    // A scalar other than backslash, an invalid unit or a codec operation
    // rules out ST. Keep the ESC only if it belongs to this recording interval.
    fn separate_string_escape(&mut self, log: &mut RecordingBuffer, legacy: bool) {
        let recorded = self.text_sequence.last() == Some(&27);
        if recorded { self.text_sequence.pop(); }
        if !self.text_sequence.is_empty() {
            log.hex_marker(b"FRG", &[&self.text_sequence]);
        }
        self.clear_text_sequence(!recorded);
        if recorded {
            self.text_sequence.push(27);
            if legacy { self.decoded_sequence.push(27); }
        }
    }

    fn visit_text_fragments(&self, mut emit: impl FnMut(&[u8], &[u8])) {
        let pending = self.pending_bytes();
        let suffix = pending.eligible();
        let mut sequence = self.text_sequence.as_slice();
        // A multibyte lead following ESC already rules out the ASCII ST
        // terminator, even if no scalar has reached the parser at cutoff.
        if self.parser.escape == ParserState::StringEscape && pending.len != 0 && sequence.len() > 1 && sequence.last() == Some(&27) {
            let (string, escape) = sequence.split_at(sequence.len() - 1);
            emit(string, &[]);
            sequence = escape;
        }
        // A pending JIS ESC starts a different operation. A bare ESC in a
        // string may still be the first byte of ST. Pending character bytes
        // otherwise continue the same unfinished unit as the parser prefix.
        let new_escape = pending.raw().starts_with(&[27]) && !(self.parser.escape == ParserState::String && pending.len == 1);
        if new_escape && !sequence.is_empty() && !suffix.is_empty() {
            emit(sequence, &[]);
            emit(suffix, &[]);
        } else if !sequence.is_empty() || !suffix.is_empty() {
            emit(sequence, suffix);
        }
    }

    fn pending_bytes(&self) -> &SourceBytes {
        #[cfg(windows)]
        if let Some(receiver) = &self.legacy { return &receiver.pending; }
        &self.pending
    }

    fn interrupt_bytes(&mut self) {
        #[cfg(windows)]
        if let Some(receiver) = &mut self.legacy {
            receiver.pending.skipped = receiver.pending.len;
            return;
        }
        self.pending.skipped = self.pending.len;
    }
}

#[derive(Clone, Copy, Default)]
struct Charset(u8);

// Source 2 exists for confirmed local echo on Telnet and serial sessions.
// Only the completed G-set state is shared. Source 1 is SSH stderr.
fn charset_slot(source: usize) -> usize {
    usize::from(source == 1)
}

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
struct VisibleContinuation {
    row: i64,
    revision: i64,
    first_graphic: usize,
    first_character: usize,
}

impl VisibleContinuation {
    fn matches(self, row: &Row) -> bool {
        self.row == row.id && self.revision == row.content_revision
    }
}

#[derive(Clone, Copy)]
struct PositionedSpace {
    row: i64,
    revision: i64,
    witness: usize,
    checked: usize,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum CursorAffinity {
    #[default]
    Cell,
    // Keep the trailing edge distinct from the start of the next glyph.
    AfterCell,
    // The gap before a wide glyph belongs to the preceding fragment.
    WideMargin,
    // A wider row can absorb an empty continuation without storing any cells.
    EmptyContinuation { wide: bool },
}

#[derive(Clone, Copy, Default)]
struct CursorAnchor {
    row: usize,
    column: usize,
    affinity: CursorAffinity,
}

impl CursorAnchor {
    fn at(row: usize, column: usize, wrap_pending: bool) -> Self {
        let affinity = if wrap_pending { CursorAffinity::AfterCell } else { CursorAffinity::Cell };
        Self { row, column, affinity }
    }

    fn after_cell(self) -> bool {
        self.affinity == CursorAffinity::AfterCell
    }

    fn with_auto_wrap(mut self, auto_wrap: bool, columns: usize) -> Self {
        if self.after_cell() && !auto_wrap {
            // Cancelling wrap leaves the displayed column unchanged.
            if self.column + 1 < columns { self.column += 1; }
            self.affinity = CursorAffinity::Cell;
        }
        self
    }

    fn visible_column(self, columns: usize) -> (usize, bool) {
        let trailing = matches!(self.affinity, CursorAffinity::AfterCell | CursorAffinity::WideMargin);
        let position = self.column + usize::from(trailing);
        (position.min(columns - 1), self.after_cell() && position == columns)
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
    screen: CursorAnchor,
    archived: Option<RetainedCursor>,
    archive_lost: bool,
}

impl SavedPosition {
    fn screen_anchor(self, archived: usize) -> CursorAnchor {
        CursorAnchor { row: archived + self.screen.row, ..self.screen }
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
    cursor: CursorAnchor,
    columns: usize,
    rows: usize,
    projected_cursor: Option<CursorAnchor>,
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
    required: u64,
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
#[derive(Clone, Copy, PartialEq, Eq)]
struct RecordingPart {
    owner: u32,
    formats: u32,
}

impl RecordingPart {
    fn new(formats: u32, owner: u32) -> Result<Self, i32> {
        if owner == 0 || formats == 0 || formats & !Model::RECORDING_FORMATS != 0 {
            return Err(1);
        }
        Ok(Self { owner, formats })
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
    projected_cursor: Option<CursorAnchor>,
    archived_cluster: Option<CellAnchor>,
    style: Style,
    cluster: Vec<u32>,
    cluster_breaks: GraphemeState,
    layout_epoch: i64,
    cluster_row: i64,
    cluster_column: usize,
    cluster_width: usize,
    cluster_style: Style,
    sources: [Source; 3],
    charsets: [Charset; 2],
    logging: u32,
    recording_interval: u32,
    part: Option<RecordingPart>,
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
    saved: PerScreen<SavedCursor>,
    parked: Option<Page>,
    alternate: Option<Page>,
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
    view_rows: Vec<RowView>,
    feed_bytes: u64,
    feed_batches: u64,
    snapshots: u64,
    unsupported: u64,
    accounted: u64,
    peak_owned: u64,
    limit: u64,
    quota: u64,
    generation: u64,
    content_stamp: i64,
    // Prefix of the last projected row whose cells have all been erased.
    erased_prefix: Option<ErasedPrefix>,
    erased_tab_suffix: Option<ErasedTabSuffix>,
    // Layout replacement clears both caches. In-place content edits advance
    // the row revisions, including independent tab changes.
    visible_continuation: Option<VisibleContinuation>,
    positioned_space: Option<PositionedSpace>,
    tab_follower: Option<TabFollower>,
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
            projected_cursor: None,
            archived_cluster: None,
            style: Style::default(),
            cluster: Vec::with_capacity(256),
            cluster_breaks: GraphemeState::default(),
            layout_epoch: 0,
            cluster_row: 0,
            cluster_column: 0,
            cluster_width: 0,
            cluster_style: Style::default(),
            charsets: [Charset::default(); 2],
            sources: [
                Source::default(),
                Source::default(),
                Source {
                    started: true,
                    ..Source::default()
                },
            ],
            logging: 0,
            recording_interval: 0,
            part: None,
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
            saved: PerScreen::default(),
            parked: None,
            alternate: None,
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
            view_rows: Vec::new(),
            feed_bytes: 0,
            feed_batches: 0,
            snapshots: 0,
            unsupported: 0,
            accounted: 0,
            peak_owned: 0,
            limit: u64::MAX,
            quota: 0,
            generation: 0,
            content_stamp: 0,
            erased_prefix: None,
            erased_tab_suffix: None,
            visible_continuation: None,
            positioned_space: None,
            tab_follower: None,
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
        self.check_receive(flags)?;
        self.invalidate_prepared();
        self.content_stamp = self.content_stamp.checked_add(1).ok_or(RESOURCE)?;
        self.archived_during_operation = 0;
        self.clear_effects();
        if self.failed {
            return Err(UNSUPPORTED);
        }
        self.observe = flags & 4 != 0;
        Ok(())
    }
    fn finish_result(&mut self, result: Result<(), i32>) -> Result<(), i32> {
        if let Err(code) = result {
            self.failed = true;
            if code == UNSUPPORTED {
                self.unsupported += 1;
            }
        } else {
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
        if index < 2 && self.recording_text() && !payload.is_empty() {
            self.interrupt_text_sequences(Some(index), true);
        }
        self.active_source = index;
        let mut source = std::mem::take(&mut self.sources[index]);
        let result = self.decode(&mut source, payload, false);
        // Even input that produced no scalar breaks a pair across reads.
        if !payload.is_empty() && payload.last() != Some(&b'\r') { self.terminal_previous_cr = false; }
        self.sources[index] = source;
        self.finish_result(result)
    }
    pub fn set_terminal_threshold(&mut self, cells: u64) {
        if self.terminal_threshold != cells {
            self.invalidate_prepared();
            self.terminal_threshold = cells;
        }
    }

    pub fn complete(&mut self, flags: u32) -> Result<(), i32> {
        self.start_call(flags)?;
        if self.finished {
            return Ok(());
        }
        let mut result = Ok(());
        if self.recording_text() { self.finish_text_prefix(); }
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
            if self.recording_text() {
                self.interrupt_text_sequences(None, true);
            }
        }
        self.finish_result(result)
    }
    pub fn flush(&mut self, flags: u32) -> Result<(), i32> {
        self.start_call(flags)?;
        self.update_accounting();
        Ok(())
    }

    pub(super) const RECORD_TERMINAL: u32 = 1;
    pub(super) const RECORD_TEXT: u32 = 2;
    const RECORD_RAW: u32 = 8;

    pub(super) const RECORDING_FORMATS: u32 = Self::RECORD_TERMINAL | Self::RECORD_TEXT | Self::RECORD_RAW;

    fn recording_terminal(&self) -> bool {
        self.logging & Self::RECORD_TERMINAL != 0
    }

    fn recording_text(&self) -> bool {
        self.logging & Self::RECORD_TEXT != 0
    }

    fn check_operation_flags(flags: u32) -> Result<(), i32> {
        if flags & 0xf8 != 0 || flags >> 8 > MAX_REPLIES as u32 { return Err(1); }
        Ok(())
    }

    // Only Begin selects Text. Receive callers supply the current Terminal
    // bit and may request observations, but cannot change the part's formats.
    pub fn check_receive(&self, flags: u32) -> Result<u32, i32> {
        Self::check_operation_flags(flags)?;
        if flags & (Self::RECORD_TERMINAL | Self::RECORD_TEXT) != self.logging & Self::RECORD_TERMINAL {
            return Err(1);
        }
        Ok(self.part.filter(|part| part.formats & Self::RECORD_RAW != 0)
            .map_or(0, |part| part.owner))
    }

    pub fn begin_part(&mut self, formats: u32, owner: u32) -> Result<(), i32> {
        if self.finished || self.failed || self.logging != 0 || self.part.is_some() {
            return Err(1);
        }
        self.part = Some(RecordingPart::new(formats, owner)?);
        self.begin_recording(formats & (Self::RECORD_TERMINAL | Self::RECORD_TEXT), owner);
        Ok(())
    }

    fn check_part_end(&self, formats: u32, owner: u32) -> Result<bool, i32> {
        let requested = RecordingPart::new(formats, owner)?;
        match self.part {
            None => Ok(false),
            Some(active) if active == requested => Ok(true),
            Some(_) => Err(1),
        }
    }

    pub fn part_end_required(&mut self, formats: u32, owner: u32) -> Result<Option<u64>, i32> {
        if !self.check_part_end(formats, owner)? { return Ok(None); }
        if self.logging == 0 { return Ok(Some(0)); } // Raw has no pending display effects.
        self.preflight(2, 0, &[], formats & Self::RECORD_TERMINAL).map(Some)
    }

    pub fn end_part(&mut self, formats: u32, owner: u32, cutoff: u32, abort: bool) -> Result<bool, i32> {
        if !self.check_part_end(formats, owner)? { return Ok(false); }
        let terminal = formats & Self::RECORD_TERMINAL;
        if !abort && self.logging != 0 { self.admit(2, 0, &[], terminal)?; }
        self.cutoff_recording(terminal, cutoff, abort)?;
        self.part = None;
        Ok(true)
    }

    pub fn begin_recording(&mut self, flags: u32, interval: u32) {
        self.invalidate_prepared();
        self.logging = flags;
        self.terminal_last_line = None;
        self.terminal_previous_cr = false;
        self.recording_interval = interval;
        // Decoding and parsing continue between parts. Any open unit at
        // activation has a prefix outside this part.
        if self.recording_text() { self.interrupt_text_sequences(None, false); }
        self.update_accounting();
    }

    pub fn cutoff_recording(&mut self, flags: u32, interval: u32, abort: bool) -> Result<(), i32> {
        self.invalidate_prepared();
        if abort || self.logging == 0 {
            self.clear_effects();
            self.text_prefix_len = 0;
        } else {
            self.flush(flags)?;
            if self.recording_text() { self.finish_text_prefix(); }
        }
        if self.recording_text() { self.interrupt_text_sequences(None, !abort); }
        if self.recording_terminal() && (!abort || self.parked.is_none()) {
            self.capture_terminal(!abort);
        }
        self.logging = 0;
        self.recording_interval = interval;
        self.update_accounting();
        Ok(())
    }

    pub fn prepare_resize(&self, columns: usize, rows: usize) -> Result<PreparedResize, i32> {
        let rows = rows.min(self.retained);
        let required = self.resize_required(columns, rows);
        if required > self.limit {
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
                self.reflow_cluster(),
                columns,
            )?)
        };
        Ok(PreparedResize {
            owner: self.id,
            generation: self.generation,
            required,
            columns,
            rows,
            page,
        })
    }

    pub fn apply_resize(&mut self, plan: PreparedResize) -> Result<(), i32> {
        if plan.owner != self.id || plan.generation != self.generation {
            return Err(1);
        }
        // The caller can lower its allowance without changing the display.
        if plan.required > self.limit {
            return Err(5);
        }
        self.clear_effects();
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
            ResizePage::Alternate => { self.clip_alternate(self.columns, plan.columns, plan.rows); }
            ResizePage::HeightOnly => self.resize_normal_height(plan.rows),
            ResizePage::Normal(reflow) => { self.apply_reflow(reflow, plan.columns, plan.rows); }
        }
        // Only a terminal resize resets the scrolling region. An inactive
        // page may catch up later, after the host has set new margins.
        self.margin_top = 0;
        self.margin_bottom = self.screen_rows - 1;
        if self.recording_terminal() && self.parked.is_none() && (placement_changed || self.terminal_retirement.is_some()) {
            self.check_terminal_threshold(0);
        }
        self.invalidate_layout();
        self.update_accounting();
        Ok(())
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
            let can_capture = self.recording_terminal() && self.terminal_threshold != 0
                && self.terminal_pending_bound > self.terminal_threshold
                && (!self.terminal_threshold_deferred || history_after != self.history.len());
            let effect = if can_capture { self.height_resize_terminal_growth() } else { 0 };
            return staged + self.normal_height_growth(&self.screen, rows) + effect;
        }
        let delivery = if self.recording_terminal() && (self.history.terminal_pending().1 != 0
            || self.screen.iter().any(|row| row.terminal_pending().1 != 0)) {
            self.terminal_log.peak_growth(RECORDING_EFFECT_LIMIT)
        } else { 0 };
        self.reflow_required(&self.screen, columns) + size_of::<crate::ResizePlan>() as u64 + delivery
    }

    fn height_resize_terminal_growth(&self) -> u64 {
        // A height change only moves existing rows. With no pending history,
        // all output comes from the original screen, including line separators.
        let limit = RECORDING_EFFECT_LIMIT as u64;
        let bytes = if self.history.terminal_pending().1 == 0 {
            self.screen.iter().map(|row| 2 * (row.potential_units() + 2)).sum::<u64>().min(limit)
        } else { limit };
        self.terminal_log.peak_growth(bytes as usize)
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
        let index_growth = if self.history.index_is_current() {
            transferred
                .filter(|row| row.dirty())
                .map(Row::plain_growth_bound)
                .sum()
        } else {
            0
        };
        growth(visible, screen.capacity()) as u64 + growth(archived, self.history.capacity()) as u64 + index_growth
    }

    fn resize_normal_height(&mut self, rows: usize) {
        let cursor = self.reflow_cursor();
        let cluster = self.reflow_cluster();
        let saved_cursor = self.saved_resize_position();
        let archived = (self.history.len() + self.screen.len()).saturating_sub(rows);
        let moved_into_history = archived.saturating_sub(self.history.len());
        let returned = self.history.len().saturating_sub(archived);
        let index_is_current = self.history.index_is_current();
        // Reserve the final destination while its old buffer is still
        // charged. Intermediate growth can exceed the resize reservation.
        if moved_into_history != 0 { Row::mark_history_tails(&mut self.screen); }
        self.screen.reserve(returned);
        self.history.reserve_rows(moved_into_history);
        while self.history.len() < archived {
            self.history.push(self.screen.pop_front().unwrap());
        }
        while self.history.len() > archived {
            self.screen.push_front(self.history.pop_back().unwrap());
        }
        if index_is_current {
            self.history.index_rows(moved_into_history);
        }
        self.screen_rows = rows;
        self.place_reflow_cursor(cursor, true);
        self.place_reflow_cluster(cluster);
        self.remap_saved_position(saved_cursor);
    }

    fn screen_cursor(&self) -> CursorAnchor {
        CursorAnchor::at(self.cursor_row, self.column, self.wrap_pending)
    }

    fn reflow_cursor(&self) -> CursorAnchor {
        let (projected, cursor) = match &self.parked {
            Some(page) => (page.projected_cursor, page.cursor),
            None => (self.projected_cursor, self.screen_cursor()),
        };
        projected.unwrap_or(CursorAnchor { row: self.history.len() + cursor.row, ..cursor })
    }

    fn position_after_reflow(&self, mut saved: SavedPosition, mapped: Option<CursorAnchor>) -> SavedPosition {
        saved.archived = None;
        saved.archive_lost = mapped.is_none();
        if let Some(anchor) = mapped {
            if anchor.row < self.history.len() {
                saved.archived = Some(RetainedCursor { anchor, row_id: self.history[anchor.row].id });
            } else {
                // A visible save uses a screen coordinate, even if the text scrolls.
                saved.screen = CursorAnchor { row: anchor.row - self.history.len(), ..anchor };
            }
        }
        saved
    }

    // Only the normal screen participates in retained history and reflow.
    fn remap_saved_position(&mut self, mapped: Option<CursorAnchor>) {
        self.saved.normal.position = self.saved.normal.position
            .map(|saved| self.position_after_reflow(saved, mapped));
    }

    fn resolve_saved_position(&self, saved: SavedPosition) -> Option<CursorAnchor> {
        if saved.archive_lost { return None; }
        if let Some(archived) = saved.archived {
            return self.history.get(archived.anchor.row).filter(|row| row.id == archived.row_id)
                .map(|_| archived.anchor);
        }
        Some(saved.screen_anchor(self.history.len()))
    }

    fn saved_resize_position(&self) -> Option<CursorAnchor> {
        self.saved.normal.position.and_then(|saved| self.resolve_saved_position(saved))
    }

    fn reflow_cluster(&self) -> Option<CellAnchor> {
        if let Some(archived) = self.archived_cluster { return Some(archived); }
        if self.cluster_row == 0 { return None; }
        let index = self.screen.iter().position(|row| row.id == self.cluster_row)?;
        Some(CellAnchor { row: self.history.len() + index, column: self.cluster_column })
    }

    fn place_reflow_cursor(&mut self, cursor: CursorAnchor, retained: bool) {
        let cursor = cursor.with_auto_wrap(self.auto_wrap, self.columns);
        let archived = self.history.len();
        let visible = archived..archived + self.screen_rows;
        let offscreen = !visible.contains(&cursor.row) || cursor.column >= self.columns;
        self.cursor_row = cursor.row.saturating_sub(archived).min(self.screen_rows - 1);
        (self.column, self.wrap_pending) = cursor.visible_column(self.columns);
        let folded = cursor.affinity != CursorAffinity::Cell && !self.wrap_pending;
        self.projected_cursor = (retained && (offscreen || folded)).then_some(cursor);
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
        self.projected_cursor = None;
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
        let first = planned.rows.len().saturating_sub(rows);
        self.history.reflow_joins(&self.screen, &planned.rows);
        self.screen = planned.rows.split_off(first);
        self.history.replace(planned.rows);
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
        self.remap_saved_position(planned.saved_cursor);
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
    }
    fn decode(&mut self, source: &mut Source, payload: &[u8], flush: bool) -> Result<(), i32> {
        let recording = self.active_source < 2 && self.recording_text();
        if flush && recording {
            // An incomplete character and the unfinished control containing it
            // form one fragment. The display still processes its own EOF.
            Self::interrupt_text_source(source, &mut self.text_log, recording);
        }
        #[cfg(windows)]
        if let Some(mut receiver) = source.legacy.take() {
            let batch = LegacyBatch::Live(&mut receiver, self.recording_interval, recording);
            let result = batch.decode(payload, flush, source.parser.escape, |event, offset| {
                match event {
                    Event::Character(unit) => self.apply_scalar(source, unit, true, &payload[..offset])?,
                    Event::Codec(bytes) | Event::Fragment(bytes) => {
                        // A shift or a new prefix breaks CRLF adjacency on this
                        // source. Flushing a prefix at EOF adds no input.
                        if offset < payload.len() && self.observe && self.active_source < 2 {
                            self.observations.push(ReceiveObservation {
                                scalar: u32::from(bytes.data[0]),
                                flags: self.active_source as u32,
                            });
                        }
                        self.apply_codec_operation(source, bytes, matches!(event, Event::Fragment(_)))?;
                    }
                }
                Ok(source.parser.escape)
            });
            source.legacy = Some(receiver);
            return result;
        }
        for (offset, &byte) in payload.iter().enumerate() {
            for unit in source.pending.utf8_byte(byte, recording) {
                let signature = suppress_initial_bom(&mut source.started, unit.scalar());
                if signature {
                    // Earlier bytes may already have been submitted as fragments.
                    if recording && unit.bytes.skipped != 0 && !unit.bytes.eligible().is_empty() {
                        self.release_text_prefix();
                        self.text_log.hex_marker(b"FRG", &[unit.bytes.eligible()]);
                    }
                } else {
                    self.apply_scalar(source, unit, false, &payload[..offset])?;
                }
            }
        }
        if flush && source.pending.len != 0 {
            let bytes = std::mem::take(&mut source.pending);
            self.apply_scalar(source, DecodedUnit { value: None, bytes }, false, &[])?;
        }
        Ok(())
    }

    #[cfg(windows)]
    fn apply_codec_operation(&mut self, source: &mut Source, bytes: SourceBytes, interrupted: bool) -> Result<(), i32> {
        let raw = bytes.eligible();
        if !raw.is_empty() {
            self.release_text_prefix();
            if source.parser.escape == ParserState::StringEscape { source.separate_string_escape(&mut self.text_log, true); }
        }
        if source.parser.escape != ParserState::Ground {
            apply_codec_control(bytes, &mut source.parser.escape, Parameters::Live(&mut source.parameters));
            Self::interrupt_text_source(source, &mut self.text_log, !raw.is_empty());
        }
        if raw.is_empty() { return Ok(()); }
        if interrupted || bytes.skipped != 0 {
            self.text_log.hex_marker(b"FRG", &[raw]);
        } else if let [14 | 15] = raw {
            self.text_log.single_control(u32::from(raw[0]));
        } else if raw.starts_with(&[27]) {
            self.text_log.escape_marker(raw)?;
        } else {
            self.text_log.hex_marker(b"BAD", &[raw]);
        }
        Ok(())
    }

    fn capture_terminal(&mut self, submit: bool) {
        self.capture_terminal_rows(if submit { CaptureAction::Submit } else { CaptureAction::Discard }, 0..self.screen.len());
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
                        &mut self.terminal_last_line, &mut spacing, TerminalCapture::SUBMIT, 0..usize::MAX);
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
        self.collect_terminal_rows(CaptureAction::Submit, history_rows, screen_rows, &mut spacing, first_line);
        self.finish_selected_tab(end_of_scope, &mut spacing, false);
    }

    fn capture_terminal_rows(&mut self, action: CaptureAction, screen_rows: Range<usize>) {
        let mut spacing = TerminalSpacing::default();
        let end = self.history.len() + screen_rows.end;
        self.collect_terminal_rows(action, self.history.len(), screen_rows, &mut spacing, None);
        self.finish_selected_tab(end, &mut spacing, matches!(action, CaptureAction::Retire));
    }

    fn terminal_screen_line(&self, row: usize) -> i64 {
        let mut head = row;
        while head > 0 && self.screen[head - 1].soft { head -= 1; }
        let first = &self.screen[head];
        if head != 0 || self.parked.is_some() { first.id }
        else if self.history.is_empty() { first.logical.id }
        else { self.history.terminal_continuation().unwrap_or(first.id) }
    }

    fn collect_terminal_rows(&mut self, action: CaptureAction, history_rows: usize, screen_rows: Range<usize>,
        spacing: &mut TerminalSpacing, first_line: Option<i64>) {
        let alternate = self.parked.is_some();
        let capture = TerminalCapture { alternate, action };
        let retiring = matches!(action, CaptureAction::Retire);
        let spacing_continues = spacing.line.is_some();
        if !alternate {
            let buffer = &mut self.terminal_log;
            let last = &mut self.terminal_last_line;
            self.history.edit_terminal_pending(history_rows, spacing_continues, |row, line| {
                Self::collect_terminal_row(row, line, buffer, last, spacing, capture)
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
                    spacing, capture);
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
        let mut collect = |row: &mut Row| Self::collect_terminal_columns(row, line, buffer, last, spacing,
            if retiring { TerminalCapture::RETIRE } else { TerminalCapture::SUBMIT },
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
        spacing: &mut TerminalSpacing, capture: TerminalCapture) {
        Self::collect_terminal_columns(row, line, buffer, last_line, spacing, capture, 0..usize::MAX);
        if !row.soft { *spacing = TerminalSpacing::default(); }
    }

    fn collect_terminal_columns(row: &mut Row, line: i64, buffer: &mut RecordingBuffer, last_line: &mut Option<i64>,
        spacing: &mut TerminalSpacing, capture: TerminalCapture, columns: Range<usize>) {
        #[cfg(test)]
        recording_work::visit(&recording_work::CAPTURE);
        let TerminalCapture { alternate, action } = capture;
        let submit = !matches!(action, CaptureAction::Discard);
        let retiring = matches!(action, CaptureAction::Retire);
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
            self.collect_terminal_rows(CaptureAction::Submit, displaced.end.min(archived), 0..displaced.end.saturating_sub(archived), &mut spacing, None);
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
            self.collect_terminal_rows(CaptureAction::Retire, archived, 0..bottom, &mut spacing, None);
            let row = &mut self.screen[bottom];
            Self::collect_terminal_columns(row, wrap_line, &mut self.terminal_log, &mut self.terminal_last_line,
                &mut spacing, TerminalCapture::RETIRE, 0..usize::MAX);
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
        self.capture_terminal_rows(CaptureAction::Retire, selected);
        self.retirement_capture = true;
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
        if submit && keep.is_some() && self.sources[..2].iter().enumerate().any(|(i, source)| {
            keep != Some(i) && (!source.text_sequence.is_empty() || !source.pending_bytes().eligible().is_empty())
        }) {
            self.release_text_prefix();
        }
        for (index, source) in self.sources[..2].iter_mut().enumerate() {
            if keep == Some(index) { continue; }
            Self::interrupt_text_source(source, &mut self.text_log, submit);
        }
    }

    fn interrupt_text_source(source: &mut Source, log: &mut RecordingBuffer, submit: bool) {
        if submit {
            source.visit_text_fragments(|first, second| log.hex_marker(b"FRG", &[first, second]));
        }
        source.clear_text_sequence(source.parser.escape != ParserState::Ground);
        source.interrupt_bytes();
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

    fn record_received_unit(&mut self, source: &mut Source, unit: &Unit, decoded: &DecodedUnit,
        legacy: bool, prior_escape: ParserState, resolved: u32) -> Result<(), i32>
    {
        use ParserState::{Csi, Escape, Ground, Intermediate, String, StringEscape};
        let c = decoded.scalar();
        let prior_escape = if prior_escape == StringEscape && c != 92 {
            source.separate_string_escape(&mut self.text_log, legacy);
            Escape
        } else { prior_escape };
        if decoded.value.is_none() || decoded.bytes.skipped != 0 {
            self.release_text_prefix();
            let suffix = decoded.bytes.eligible();
            if source.parser.escape == String && decoded.value.is_some() {
                source.text_sequence.extend_from_slice(suffix);
                source.text_sequence_split = true;
            } else {
                if !source.text_sequence.is_empty() {
                    self.text_log.hex_marker(b"FRG", &[&source.text_sequence]);
                }
                source.clear_text_sequence(source.parser.escape != Ground);
                if !suffix.is_empty() {
                    let name = if decoded.bytes.skipped == 0 { b"BAD" } else { b"FRG" };
                    self.text_log.hex_marker(name, &[suffix]);
                }
            }
            return Ok(());
        }
        let in_sequence = prior_escape != Ground || c == 27;
        let interrupted = prior_escape != Ground && (matches!(c, 24 | 26)
            || !matches!(prior_escape, String | StringEscape) && (c < 32 || c > 126));
        if interrupted {
            if !source.text_sequence.is_empty() {
                self.text_log.hex_marker(b"FRG", &[&source.text_sequence]);
            }
            source.clear_text_sequence(source.parser.escape != Ground && c != 27);
        }
        let sequence_byte = in_sequence && (!interrupted || c == 27);
        if sequence_byte {
            source.text_sequence.extend_from_slice(decoded.bytes.eligible());
            if legacy && !source.text_sequence_split {
                let mut bytes = [0; 4];
                source.decoded_sequence.extend_from_slice(char::from_u32(c).unwrap().encode_utf8(&mut bytes).as_bytes());
            }
        }
        if (!matches!(unit, Unit::Graphic) || (0x80..=0x9f).contains(&c)) && self.text_prefix_len != 0 {
            self.release_text_prefix();
        }
        match unit {
            _ if sequence_byte && source.text_sequence_split => {
                if source.parser.escape == Ground && !source.text_sequence.is_empty() {
                    self.text_log.hex_marker(b"FRG", &[&source.text_sequence]);
                }
            }
            _ if (!matches!(prior_escape, String | StringEscape) || interrupted) && (0x80..=0x9f).contains(&c) => {
                self.text_log.hex_marker(b"CTL", &[decoded.bytes.eligible()]);
            }
            _ if interrupted && c > 127 => self.ordinary_text(resolved),
            _ if prior_escape == String && c == 7 && source.parser.osc || prior_escape == StringEscape && c == 92 => {
                let sequence = if legacy { &source.decoded_sequence } else { &source.text_sequence };
                self.text_log.string_marker(sequence, c == 7);
            }
            Unit::Escape(_) | Unit::SaveCursor | Unit::RestoreCursor if prior_escape != Csi => {
                self.text_log.escape_marker(&source.text_sequence)?;
            }
            Unit::Ignored if sequence_byte && source.parser.escape == Ground && matches!(prior_escape, Escape | Intermediate) => {
                self.text_log.hex_marker(b"UNK", &[&source.text_sequence]);
            }
            Unit::Graphic => self.ordinary_text(resolved),
            _ if (!matches!(prior_escape, String | StringEscape) || interrupted) && (c < 32 && c != 27 || c == 127) => {
                self.text_log.single_control(c);
            }
            _ if prior_escape == Csi && (0x40..=0x7e).contains(&c) && source.escape_interval == self.recording_interval => {
                self.text_log.csi_marker(&source.parameters, c as u8);
            }
            _ => {}
        }
        if source.parser.escape == Ground { source.clear_text_sequence(false); }
        Ok(())
    }

    fn current_charset(&mut self) -> &mut Charset {
        &mut self.charsets[charset_slot(self.active_source)]
    }

    fn apply_scalar(&mut self, source: &mut Source, decoded: DecodedUnit, legacy: bool,
        preceding: &[u8]) -> Result<(), i32>
    {
        let interval = self.recording_interval;
        let c = decoded.scalar();
        if is_control(c) {
            source.last_was_graphic = false;
        }
        if c == 27 {
            source.escape_interval = interval;
        }
        let prior_escape = source.parser.escape;
        let unit = interpret_scalar(
            c,
            &mut source.parser,
            Parameters::Live(&mut source.parameters),
        )?;
        if self.observe && self.active_source < 2 {
            // ESC may have cancelled a control string. Only the parser knows
            // whether this delimiter executed or belonged to the payload.
            let visible = prior_escape == ParserState::Ground || matches!(unit, Unit::Graphic)
                || matches!(unit, Unit::Control) && matches!(c, 9 | 10 | 13);
            self.observations.push(ReceiveObservation {
                scalar: c,
                flags: self.active_source as u32 | ((visible as u32) << 1),
            });
        }
        // Resolve graphics once, while the current source still owns the
        // pre-edit character set. Macro observations use the decoded scalar.
        let resolved = if matches!(unit, Unit::Graphic) { self.current_charset().graphic(c) } else { c };
        if self.active_source < 2 && self.recording_text() {
            self.record_received_unit(source, &unit, &decoded, legacy, prior_escape, resolved)?;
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
        let local_edit = self.terminal_threshold_deferred && unit.edits_row_columns()
            && self.screen.get(self.cursor_row).map_or(false, |row| {
                if row.soft { return false; }
                let previous = self.cursor_row.checked_sub(1).and_then(|i| self.screen.get(i))
                    .or_else(|| self.history.back());
                !previous.map_or(false, |row| row.soft)
                    || matches!(unit, Unit::Csi(Csi::Edit(Edit::ShiftCells { .. })))
                        && !row.shift_reaches_body(self.column, row.recording_end(false))
            });
        let local_row = |model: &Self| capture_row((model.cursor_row, &model.screen[model.cursor_row]));
        let local_before = local_edit.then(|| local_row(self));
        let prior = (self.terminal_threshold_deferred && !local_edit && unit.may_edit_terminal_layout(c)).then(|| {
            (self.history.len(), self.screen.iter().enumerate().filter_map(capture_row).collect::<Vec<_>>())
        });
        self.terminal_threshold_checked = false;
        // Pair only a display CR with the very next input byte. A codec
        // operation can consume bytes without reaching the display parser.
        if c == 13 {
            self.terminal_previous_cr = matches!(unit, Unit::Control) && self.recording_terminal() && self.parked.is_none();
        }
        let previous_cr = c == 10 && self.terminal_previous_cr && preceding.last().map_or(true, |&b| b == b'\r');
        let result = self.apply_display_unit(source, unit, resolved, previous_cr);
        if !self.terminal_threshold_checked && (self.terminal_retirement.is_some() || self.retirement_capture
            || local_before.map_or(false, |before| before != local_row(self)) || prior.map_or(false, |(history, rows)| {
            history != self.history.len() || rows.into_iter().ne(self.screen.iter().enumerate().filter_map(capture_row))
        })) {
            self.check_terminal_threshold(0);
        }
        self.clear_terminal_retirement_flags();
        result
    }

    fn apply_display_unit(&mut self, source: &mut Source, unit: Unit, c: u32, previous_cr: bool) -> Result<(), i32> {
        match unit {
            Unit::Ignored => {
                return Ok(());
            }
            Unit::Bell => {
                self.bells += 1;
                return Ok(());
            }
            Unit::Escape(command) => return self.escape(command),
            Unit::SaveCursor => {
                self.save_cursor();
                return Ok(());
            }
            Unit::RestoreCursor => {
                self.restore_cursor();
                return Ok(());
            }
            Unit::Csi(Csi::Repeat(count)) => {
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
                return self.csi(source, command);
            }
            Unit::Control => {}
            Unit::Graphic => return self.print(source, c),
        }
        if control_clears_archived_cursor(c) {
            self.clear_archived_anchors();
        }
        match c {
            13 => {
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
                self.cluster_row = 0;
                let next = self.next_tab(self.column);
                if next == self.column {
                    self.wrap_pending = false;
                    return Ok(());
                }
                self.ensure_cursor();
                let recording = self.recording_terminal() && self.parked.is_none();
                let wrote_tab = self.screen[self.cursor_row].add_tab(self.column, next, recording);
                if recording && wrote_tab { self.check_terminal_threshold(next - self.column); }
                self.column = next;
                self.wrap_pending = false;
                return Ok(());
            }
            10 | 11 | 12 => {
                if c == 10 && self.recording_terminal() && self.parked.is_none() {
                    self.capture_terminal(true);
                    if previous_cr { self.terminal_log.append(b"\r\0"); }
                    self.terminal_log.append(b"\n\0");
                    self.terminal_last_line = None;
                }
                self.move_down(self.line_feed_returns);
                return Ok(());
            }
            14 | 15 => {
                self.current_charset().invoke(c == 14);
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
        if c == 0xfeff {
            self.clear_archived_anchors();
            self.cluster_row = 0;
            self.ensure_cursor();
            let recording = self.recording_terminal() && self.parked.is_none();
            let row = &mut self.screen[self.cursor_row];
            let column = self.column + self.wrap_pending as usize;
            let preceding = self.wrap_pending || column != 0 && row.soft && column == usize::from(row.wrapped_columns);
            let prefix = self.erased_prefix.filter(|p| p.row == row.id && p.revision == row.revision);
            let leading = self.visible_continuation.filter(|entry| entry.matches(row));
            let before = row.content_revision;
            let first_item = !row.has_history_content();
            row.receive_format(column, self.content_stamp, preceding, recording)?;
            if let Some(follower) = &mut self.tab_follower {
                if follower.row_id == row.id && follower.revision == before { follower.revision = row.content_revision; }
            }
            if let Some(entry) = leading {
                self.visible_continuation = Some(VisibleContinuation { revision: row.content_revision, ..entry });
            }
            if let Some(mut prefix) = prefix {
                prefix.revision = row.revision;
                self.erased_prefix = Some(prefix);
            }
            if first_item { self.mark_preceding_gap_interior(); }
            if recording { self.check_terminal_threshold(0); }
            return Ok(());
        }
        if self.cluster_row == 0 && self.archived_cluster.is_none() {
            self.cluster_breaks = GraphemeState::default();
        }
        if !self.cluster_breaks.push(&self.unicode, c) {
            if let Some(anchor) = self.archived_cluster {
                if self.cluster.len() == 256 { return Ok(()); }
                self.cluster.push(c);
                return self.extend_archived_cluster(anchor);
            }
            let row = if self.screen.get(self.cursor_row).map_or(false, |row| row.id == self.cluster_row) {
                self.cursor_row
            } else {
                self.screen.iter().position(|row| row.id == self.cluster_row).ok_or(RESOURCE)?
            };
            if self.cluster.len() == 256 {
                return Ok(());
            }
            self.cluster.push(c);
            self.projected_cursor = None;
            return self.extend_cluster(row);
        }
        self.clear_archived_anchors();
        self.cluster.clear();
        self.cluster.push(c);
        let width = self.unicode.width(&self.cluster, self.ambiguous);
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
            self.shift_cursor_cells(width, true);
        }
        let row = &self.screen[self.cursor_row];
        let tail = self.column + width;
        let row_index = self.history.len() + self.cursor_row;
        let following = self.screen.get(self.cursor_row + 1);
        let omits_narrow_wide_tail = (value != [32] || self.column != 0) && row.soft && row.trimmed_wrap_padding()
            && tail + 1 == self.columns && self.columns < usize::from(row.reflow_padding_width)
            && row.cells.get(tail).map_or(false, |cell| {
                if cell.width != -1 { return false; }
                let keeps_space = cell.origin == CellOrigin::CoveredSpace && following.map_or(false, |next| {
                    next.cells.first().map_or(false, |c| c.width == 1 && next.text(*c) == [32])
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
            && (row_index == 0 || !self.normal_row(row_index - 1).soft);
        let prefix = self.erased_prefix.filter(|p| p.row == row.id && p.revision == row.revision);
        let Range {start: first_changed, end: last_changed} = row.glyph_columns(self.column, tail);
        let reopened = prefix.map_or(0, |p| (first_changed..last_changed.min(p.end))
            .filter(|&column| row.cells.get(column).map_or(false, |cell| cell.blank.erased())).count());
        // Writes after the first non-space cannot change either leading
        // position. Earlier redraws must also preserve the glyph's space class.
        let continuation = self.visible_continuation.filter(|entry| {
            entry.matches(row) && (first_changed > entry.first_character
                || first_changed > entry.first_graphic && last_changed <= entry.first_character && value == [32]
                || row.cells.get(self.column).map_or(false, |cell|
                    cell.width == width as i16 && (row.text(*cell) == [32]) == (value == [32])))
        });
        let first_item = !self.screen[self.cursor_row].has_history_content();
        self.screen[self.cursor_row].write_received(
            self.column,
            value,
            width,
            self.columns,
            self.style,
            self.content_stamp,
            starts_recording_line,
        )?;
        if self.recording_terminal() && self.parked.is_none() {
            self.screen[self.cursor_row].cells[self.column].glyph_flags |= CellView::UNWRITTEN;
        }

        if let Some(entry) = continuation {
            self.visible_continuation = Some(VisibleContinuation { revision: self.screen[self.cursor_row].content_revision, ..entry });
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
        if first_item { self.mark_preceding_gap_interior(); }
        self.promote_interior_wrap_padding(skips_margin_cell, self.screen[self.cursor_row].content_revision != revision);
        self.update_positioned_space_after_edit(revision, first_changed..last_changed);
        self.after_cluster();
        if self.recording_terminal() && self.parked.is_none() {
            self.check_terminal_threshold(width);
        }
        Ok(())
    }
    fn update_history_tails(&mut self, edited: Range<usize>) {
        if let Some(follows) = Row::update_history_tails(&mut self.screen, edited, Some(self.content_stamp)) {
            if self.parked.is_none() { self.history.update_tail(self.history.len(), follows, self.content_stamp); }
        }
    }

    fn mark_preceding_gap_interior(&mut self) {
        let end = self.cursor_row;
        if end == 0 || self.screen[end - 1].soft
            && self.screen[end - 1].history_tail() != self.screen[end].history_start() {
            self.update_history_tails(end..end);
        }
    }

    fn promote_interior_wrap_padding(&mut self, skips_margin_cell: bool, changed: bool) {
        let current = self.history.len() + self.cursor_row;
        if current == 0 || self.cursor_row == 0 && !self.history.has_trimmed_wraps() {
            return;
        }
        // A later glyph makes the whole preceding gap interior, including
        // rows crossed by a tab or an early wrap before a wide glyph.
        if changed && self.parked.is_none() {
            let first = if self.history.has_trimmed_wraps() { 0 } else { self.history.len() };
            for index in (first..current).rev() {
                let row = self.normal_row(index);
                if !row.soft { break; }
                let anchored = row.has_history_content();
                if row.erased_wrap() {
                    let stamp = self.content_stamp;
                    self.edit_retained_row(index, |row| row.restore_erased_wrap(stamp));
                }
                if anchored { break; }
            }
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
        if wraps {
            self.mark_preceding_gap_interior();
            self.promote_interior_wrap_padding(true, true);
        }
        self.after_cluster();
        Ok(())
    }

    fn extend_archived_cluster(&mut self, mut anchor: CellAnchor) -> Result<(), i32> {
        let width = self.unicode.width(&self.cluster, self.ambiguous);
        let wrap = self.auto_wrap && anchor.column + width > self.columns;
        let covered_input_space = self.history[anchor.row].wide_tail_covers_input_space(anchor.column);
        let previous_end = anchor.column + self.cluster_width;
        let stamp = self.content_stamp;
        let transition = self.history.edit_content(anchor.row, |row| {
            row.invalidate();
            row.clear_cells(anchor.column, previous_end, stamp);
            wrap.then(|| {
                let transition = row.wrap(anchor.column, stamp);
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
        self.place_reflow_cursor(CursorAnchor::at(anchor.row, column, wrap_pending), true);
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
        let style = self.cluster_style;
        let stamp = self.content_stamp;
        let columns = self.columns;
        let starts_recording_line = value == [32] && anchor.column == 0
            && (anchor.row == 0 || !self.normal_row(anchor.row - 1).soft);
        let record_terminal = self.recording_terminal() && self.parked.is_none();
        self.edit_retained_row(anchor.row, |row| -> Result<(), i32> {
            let replaced_body = row.has_text_content();

            // Extending a grapheme preserves the slot consumed by its base.
            // A later independent write obtains ownership from the current tabs.
            let replaced_tab_slot = row.cells.get(anchor.column).map_or(false, |cell| cell.blank.replaced_tab_slot());
            row.write_received(anchor.column, value, width, columns, style, stamp, starts_recording_line)?;
            if record_terminal { row.cells[anchor.column].glyph_flags |= CellView::UNWRITTEN; }
            if replaced_tab_slot { row.cells[anchor.column].blank.remember_replaced_tab_slot(); }
            if width == 2 && covered_input_space {
                row.cells[anchor.column + 1].origin = CellOrigin::CoveredSpace;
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
            Ok(())
        })?;
        if record_terminal { self.check_terminal_threshold(width); }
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
            self.retire();
        }
    }
    fn advance(&mut self, soft: bool) {
        self.ensure_cursor();
        let motion = downward_motion(self.cursor_row, self.margin_bottom, self.screen_rows, 1);
        if soft && motion.scrolls == 0 && motion.row == self.cursor_row {
            // The write resumes at column zero of the same physical row.
            // Keep its recorded text and boundary attached to that row.
            return;
        }
        let shift = if soft { RowShift::Wrap } else { RowShift::Scroll };
        if soft && motion.scrolls != 0 && self.parked.is_none() && self.recording_terminal()
            && !shift.archives(self.margin_top, self.margin_bottom, self.screen_rows, false)
        {
            // Freeze the suffix's line before the wrap redirects the bottom
            // row's soft link from its old neighbor to the inserted row.
            let first = self.history.len() + self.margin_top;
            self.before_terminal_displacement(first..first + 1, false, Some(self.margin_bottom));
        }
        if soft {
            let row = &mut self.screen[self.cursor_row];
            row.keep_interior_wrap_padding(self.column + usize::from(self.wrap_pending), 0, false);
        }
        let empty_fragment = !self.screen[self.cursor_row].has_history_content();
        let joining = soft && !self.screen[self.cursor_row].soft && motion.scrolls == 0 && self.parked.is_none();
        let cut = !soft && self.screen[self.cursor_row].soft;
        let row = &mut self.screen[self.cursor_row];
        let transition = if soft { row.wrap(self.column, self.content_stamp) }
            else { row.hard_break(self.content_stamp) };
        if joining {
            if let Some(next) = self.screen.get(motion.row) { self.history.record_join(next.id); }
        }
        if soft && empty_fragment { self.mark_preceding_gap_interior(); }
        else if cut {
            // The following fragment becomes a separate line again. Its
            // former range must not revive even if the glyphs are identical.
            Row::stamp_following_item(&mut self.screen, self.cursor_row + 1, self.content_stamp);
            self.update_history_tails(self.cursor_row..self.cursor_row);
        }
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
        self.edit_retained_row(index, |row| transition.apply(row));
    }
    fn scroll_region(&mut self, top: usize, bottom: usize, count: usize, down: bool, shift: RowShift) {
        let normal = self.parked.is_none();
        let archives_rows = normal && shift.archives(top, bottom, self.screen_rows, down);
        self.cluster_row = 0;
        while self.screen.len() <= bottom {
            let row = self.new_row();
            self.screen.push_back(row);
        }
        let count = count.min(bottom - top + 1);
        if normal && (shift == RowShift::Scroll || archives_rows) && self.recording_terminal() {
            let archived = self.history.len();
            let displaced = if archives_rows {
                0..(archived + self.screen.len() + count).saturating_sub(self.retained)
            } else {
                let rows = displaced_rows(top, bottom, count, down);
                archived + rows.start..archived + rows.end
            };
            self.before_terminal_displacement(displaced, archives_rows, None);
        }
        if !archives_rows {
            let edges = RowShiftEdges::before_shift(top, bottom, count, down, shift, |row| self.screen[row].soft);
            let stamp = self.content_stamp;
            if edges.cut_above && (top != 0 || normal && !self.history.is_empty()) {
                let preceding = self.history.len() + top - 1;
                self.edit_retained_row(preceding, |row| row.hard_break(stamp));
                if top == 0 && !self.history[preceding].has_history_content() {
                    self.history.update_tail(preceding, HistoryTail::End, self.content_stamp);
                }
            }
            if let Some(row) = edges.cut_inside { self.screen[row].hard_break(stamp); }
        }
        for _ in 0..count {
            let old = self.screen.remove(if down { bottom } else { top }).unwrap();
            if archives_rows {
                self.history.push(old);
                self.archived_during_operation += 1;
            }
            let mut row = self.new_row();
            row.erase(0, self.columns, self.style.erase(), self.content_stamp);
            self.screen.insert(if down { top } else { bottom }, row);
            self.retire();
        }
        if !archives_rows {
            // A shifted block keeps its own text. Only the joins at either
            // end change, including a join to a newly inserted empty line.
            let split = if down { top + count } else { bottom + 1 - count };
            for index in [top, split, bottom + 1] {
                if index < self.screen.len() && index != 0 && !self.screen[index - 1].soft {
                    self.screen[index].entry_revision = self.content_stamp;
                }
            }
            // A cut immediately above the region can leave earlier soft
            // fragments without their last visible continuation.
            self.update_history_tails(top.saturating_sub(1)..bottom + 1);
        }
    }

    fn move_down(&mut self, left: bool) {
        self.clear_archived_anchors();
        self.cluster_row = 0;
        self.advance(false);
        if left {
            self.column = 0;
        }
        self.wrap_pending = false;
    }

    fn retire(&mut self) {
        if self.parked.is_some() {
            return;
        }
        while self.history.len() + self.screen.len() > self.retained {
            if self.history.is_empty() {
                break;
            }
            let mut old = self.history.pop_front(self.screen.front_mut()).unwrap();
            if let Some(saved) = &mut self.saved.normal.position { saved.retire_front(); }
            self.projected_cursor = self.projected_cursor.and_then(|mut cursor| {
                cursor.row = cursor.row.checked_sub(1)?;
                Some(cursor)
            });
            self.archived_cluster = self.archived_cluster.and_then(|mut anchor| {
                anchor.row = anchor.row.checked_sub(1)?;
                Some(anchor)
            });
            if self.spares.len() < 2 {
                old.recycle(0);
                self.spares.push(old);
            }
        }
    }

    fn normal_row(&self, index: usize) -> &Row {
        if index < self.history.len() {
            &self.history[index]
        } else {
            &self.screen[index - self.history.len()]
        }
    }

    fn next_tab(&self, column: usize) -> usize {
        next_tab_stop(column, self.columns, &self.tab_stops)
    }

    fn capture_position(&self) -> SavedPosition {
        let saved = SavedPosition {
            screen: self.screen_cursor(),
            ..SavedPosition::default()
        };
        if self.parked.is_none() {
            self.position_after_reflow(saved, Some(self.reflow_cursor()))
        } else {
            saved
        }
    }

    fn restore_position(&mut self, saved: SavedPosition) {
        self.clear_archived_anchors();
        self.cluster_row = 0;
        if self.parked.is_none() {
            let resolved = self.resolve_saved_position(saved);
            let cursor = resolved.unwrap_or_else(|| saved.screen_anchor(self.history.len()));
            self.place_reflow_cursor(cursor, resolved.is_some());
        } else {
            self.cursor_row = saved.screen.row.min(self.screen_rows - 1);
            self.column = saved.screen.column.min(self.columns - 1);
            self.wrap_pending = saved.screen.after_cell() && self.column == self.columns - 1;
        }
        self.reconcile_cursor_modes();
    }

    fn reconcile_cursor_modes(&mut self) {
        if self.origin && !(self.margin_top..=self.margin_bottom).contains(&self.cursor_row) {
            // Origin correction moves the cursor. A later save must capture
            // this row even if the pre-correction row is still in history.
            self.cursor_row = self.cursor_row.clamp(self.margin_top, self.margin_bottom);
            self.projected_cursor = None;
        }
        if !self.auto_wrap {
            self.wrap_pending = false;
            if let Some(cursor) = &mut self.projected_cursor {
                *cursor = cursor.with_auto_wrap(false, self.columns);
            }
        }
    }

    fn invalidate_layout(&mut self) {
        self.erased_prefix = None;
        self.erased_tab_suffix = None;
        self.visible_continuation = None;
        self.positioned_space = None;
        self.layout_epoch = self.layout_epoch.wrapping_add(1);
    }

    fn reset(&mut self, hard: bool) {
        self.clear_archived_anchors();
        self.invalidate_layout();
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
        self.cursor_visible = true;
        if !hard {
            *self.current_charset() = Charset::default();
            *self.saved.active(self.parked.is_some()) = SavedCursor::default();
        } else {
            if self.parked.is_some() && self.recording_terminal() {
                self.capture_terminal(true);
            }
            self.parked = None;
            self.alternate = None;
            self.saved = PerScreen::default();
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
            self.charsets = [Charset::default(); 2];
        }
    }

    fn take_page(&mut self) -> Page {
        Page {
            screen: std::mem::take(&mut self.screen),
            cursor: self.screen_cursor(),
            columns: self.columns,
            rows: self.screen_rows,
            projected_cursor: self.projected_cursor.take(),
        }
    }

    fn use_page(&mut self, page: Page) {
        self.screen = page.screen;
        self.cursor_row = page.cursor.row;
        self.column = page.cursor.column;
        self.wrap_pending = page.cursor.after_cell();
        self.projected_cursor = page.projected_cursor;
    }

    fn escape(&mut self, command: Escape) -> Result<(), i32> {
        match command {
            Escape::Index(left) => self.move_down(left),
            Escape::ReverseIndex => {
                self.clear_archived_anchors();
                self.cluster_row = 0;
                self.wrap_pending = false;
                match reverse_index_row(self.cursor_row, self.margin_top) {
                    Some(row) => self.cursor_row = row,
                    None => self.scroll_region(self.margin_top, self.margin_bottom, 1, true, RowShift::Scroll),
                }
            }
            Escape::Tab => {
                self.tab_stops[self.column / 64] |= 1 << (self.column % 64);
            }
            Escape::Keypad(application) => {
                self.application_keypad = application;
            }
            Escape::Reset => self.reset(true),
            Escape::Designate(slot, graphics) => {
                self.current_charset().designate(slot, graphics);
                return Ok(());
            }
        }
        Ok(())
    }

    fn csi(&mut self, source: &mut Source, command: Csi) -> Result<(), i32> {
        if let Csi::Reply(reply) = command {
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
                        self.reconcile_cursor_modes();
                    }
                    Mode::Cursor => {
                        self.cursor_visible = set;
                    }
                    Mode::Paste => {
                        self.bracketed_paste = set;
                    }
                    Mode::Newline => {
                        self.line_feed_returns = set;
                    }
                    Mode::Insert => {
                        self.insert = set;
                    }
                    Mode::ApplicationCursor => {
                        self.application_cursor = set;
                    }
                    Mode::Mouse(tracking) => {
                        self.mouse_tracking = if set { tracking } else { 0 };
                        self.mouse_generation = self.mouse_generation.wrapping_add(1);
                    }
                    Mode::MouseCoordinates => {
                        self.mouse_sgr = set;
                        self.mouse_generation = self.mouse_generation.wrapping_add(1);
                    }
                    Mode::ScreenCursor(mode) => self.set_cursor_mode(mode, set)?,
                    Mode::Origin => {
                        self.clear_archived_anchors();
                        self.origin = set;
                        self.cursor_row = if set { self.margin_top } else { 0 };
                        self.column = 0;
                        self.cluster_row = 0;
                        self.wrap_pending = false;
                    }
                }
            }
            return Ok(());
        } else if matches!(command, Csi::Reset) {
            self.reset(false);
        } else if let Csi::Edit(edit) = command {
            let affected = match edit {
                Edit::EraseScreen(_) => Some(0..self.screen_rows),
                Edit::EraseRow(_) | Edit::EraseCells(_) | Edit::ShiftCells { .. } => {
                    Some(self.cursor_row..self.cursor_row + 1)
                }
                _ => None,
            };
            if self.apply_edit(edit) {
                if let Some(rows) = affected {
                    let end = rows.end.min(self.screen.len());
                    self.update_history_tails(rows.start..end);
                }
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
                self.clear_archived_anchors();
                self.cluster_row = 0;
                self.ensure_cursor();
                let (start, end) = range.columns(self.column, self.columns);
                self.erase_recording_cells(start, end);
                return true;
            }
            Edit::EraseScreen(EraseRange::All) => {
                self.clear_archived_anchors();
                self.cluster_row = 0;
                while self.screen.len() < self.screen_rows {
                    let row = self.new_row();
                    self.screen.push_back(row);
                }
                for row in &mut self.screen {
                    row.erase(0, self.columns, self.style.erase(), self.content_stamp);
                    row.erase_wrap_suffix();
                }
                return true;
            }
            Edit::EraseScreen(range) => {
                let first = if range == EraseRange::After { self.cursor_row } else { 0 };
                self.ensure_cursor();
                let last = if range == EraseRange::Before { self.cursor_row + 1 } else { self.screen.len() };
                for (offset, row) in self.screen.range_mut(first..last).enumerate() {
                    let (start, end) = if first + offset == self.cursor_row {
                        range.columns(self.column, self.columns)
                    } else {
                        (0, self.columns)
                    };
                    row.erase(start, end, self.style.erase(), self.content_stamp);
                    if range == EraseRange::After { row.erase_wrap_suffix(); }
                }
            }
            Edit::ClearScrollback => {
                if self.parked.is_none() {
                    let removed = self.history.len();
                    self.projected_cursor = self.projected_cursor.and_then(|mut cursor| {
                        cursor.row = cursor.row.checked_sub(removed)?;
                        Some(cursor)
                    });
                    if let Some(saved) = &mut self.saved.normal.position { saved.discard_archive(); }
                    self.archived_cluster = None;
                    self.history.clear(self.screen.front_mut());
                }
                return true;
            }
            Edit::EraseCells(count) => {
                self.ensure_cursor();
                let end = self.column + count.min(self.columns - self.column);
                self.erase_recording_cells(self.column, end);
            }
            Edit::ShiftCells { count, insert } => {
                self.ensure_cursor();
                let row = &self.screen[self.cursor_row];
                let wrap_extent = row.wrapped_columns.max(row.recorded_wrap_padding.end);
                let keeps_wrap = row.soft && row.trimmed_wrap_padding()
                    && self.columns < usize::from(row.reflow_padding_width)
                    && self.column < row.text_end()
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
                self.shift_cursor_cells(count.min(self.columns - self.column), insert);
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
                }
                if deletes_wide_prefix {
                    let row = &mut self.screen[self.cursor_row];
                    row.wrapped_columns = wrap_extent;
                    row.recorded_wrap_padding = wrap_extent.saturating_sub(count as u16)..wrap_extent;
                }
                if preserves_anchored_columns {
                    let row = &mut self.screen[self.cursor_row];
                    row.wrapped_columns = wrap_extent;
                    row.recorded_wrap_padding = wrap_extent..wrap_extent;
                }
                if !insert && moves_content { self.restore_promoted_wrap_padding(); }
            }
            Edit::ShiftRows { count, shift, down } => {
                let top = if shift == RowShift::LineEdit { self.cursor_row } else { self.margin_top };
                if !(self.margin_top..=self.margin_bottom).contains(&top) {
                    return true;
                }
                self.scroll_region(top, self.margin_bottom, count, down, shift);
            }
            Edit::Margins { top, bottom } => {
                let bottom = match scroll_margin_bottom(top, bottom, self.screen_rows) {
                    Some(bottom) => bottom,
                    None => {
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
                return true;
            }
            Edit::ClearTabs => {
                self.tab_stops = [0; 16];
                return true;
            }
        }
        self.clear_archived_anchors();
        self.cluster_row = 0;
        self.wrap_pending = false;
        true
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
            self.history.edit_rows(|row| {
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
        (size_of::<Self>() + row_capacity * size_of::<Row>() + columns * 80 + 128 * 1024) as u64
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
            && self.screen[self.cursor_row].soft
            && self.screen.get(self.cursor_row + 1).map_or(false, Row::preserves_preceding_columns) {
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
            && !(current.soft && self.screen.get(self.cursor_row + 1).map_or(false, Row::preserves_preceding_columns))
            && current.has_positioned_graphic(0..usize::from(current.recorded_wrap_padding.start))
            && !current.has_positioned_graphic(usize::from(current.recorded_wrap_padding.start)..current.cells.len())
        {
            self.screen[self.cursor_row].set_promoted_wrap_padding(false);
            return true;
        }
        // A surviving received item retains the preceding logical columns.
        // A glyph replacing a tab slot retains that tab's projection instead;
        // erasing the final such anchor must still release the obsolete gap.
        if preceding && current.preserves_preceding_columns()
            && current.cells.get(last).map_or(false, |cell| cell.width > 0
                && !cell.blank.replaced_tab_slot()) {
            return false;
        }
        if self.screen[self.cursor_row].promoted_wrap_padding() && self.screen[self.cursor_row].soft
            && self.screen.get(self.cursor_row + 1).map_or(false, Row::has_text_content) { return false; }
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
            usize::from(row.recorded_wrap_padding.end)
        } else { 0 };
        let unpositioned_head = (interval_end.is_some() || anchored_prefix) && !row.preserves_preceding_columns()
            && (row.graphics.extent() == 0 || row.graphics.count() == 1
                && row.graphics.extent() == head + 1 && row.cells[head].width == 1
                && !row.cells[head].blank.replaced_tab_slot());
        if !unpositioned_head && row.has_text_content() {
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
                prior.set_promoted_wrap_padding(prior.has_positioned_graphic(usize::from(prior.recorded_wrap_padding.start)..prior.cells.len()));
                }
            });
        }
        true
    }

    fn erase_recording_cells(&mut self, requested_start: usize, requested_end: usize) {
        let row = &self.screen[self.cursor_row];
        let Range { start, end } = row.glyph_columns(requested_start, requested_end);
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
            if let Some(entry) = self.visible_continuation.filter(|entry| entry.matches(next)) {
                return (entry.first_graphic, entry.first_character);
            }
            let first = next.cells.iter().position(|cell| cell.width > 0).unwrap_or(usize::MAX);
            let character = (first < next.cells.len()).then_some(first)
                .and_then(|i| next.cells[i..].iter().position(|cell| cell.width > 0 && next.text(*cell) != [32]).map(|offset| i + offset))
                .unwrap_or(usize::MAX);
            self.visible_continuation = Some(VisibleContinuation {
                row: next.id, revision: next.content_revision, first_graphic: first, first_character: character,
            });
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
        let following_tab_part = leads_tab && continuation.map_or(false, |next| next.soft);
        let tab_tail_anchor = following_tab_part && !continuation_reaches_margin && through_end(
            self.screen.iter().skip(self.cursor_row + 2), |next| next.soft)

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
        let anchored_next_mark = !starts_line && row.soft && row.trimmed_wrap_padding()
            && self.columns < usize::from(row.reflow_padding_width) && continuation.map_or(false, |next|
                next.format_views().first().map_or(false, |mark| mark.column == 0)
                    && next.cells.first().map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding));
        let revision = (row.content_revision, row.tab_revision);
        let retained_leading_positions = self.visible_continuation.filter(|entry| {
            entry.matches(row) && (end <= entry.first_graphic || start > entry.first_character
                || start > entry.first_graphic && end <= entry.first_character)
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
            && row.promoted_wrap_padding() && following_position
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
        if let Some(entry) = retained_leading_positions {
            self.visible_continuation = Some(VisibleContinuation { revision: self.screen[self.cursor_row].content_revision, ..entry });
        }
        let row = &mut self.screen[self.cursor_row];
        let lost_last_item = (row.content_revision, row.tab_revision) != revision && row.tabs.is_empty()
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

    fn shift_cursor_cells(&mut self, width: usize, insert: bool) {
        let row = &self.screen[self.cursor_row];
        let cleared = self.erased_prefix.filter(|p| p.row == row.id && p.revision == row.revision
            && self.column < p.end);
        let lost = cleared.map_or(0, |p| {
            let lost = if insert { (self.columns - width).max(self.column)..p.end }
                else { self.column..(self.column + width).min(p.end) };
            lost.filter(|&i| !row.cells.get(i).map_or(false, |c| c.blank.erased())).count()
        });
        let content_end = row.recording_end(false);
        let unpositioned_tail = if row.soft && row.shift_reaches_body(self.column, content_end) {
            let mut mark = false;
            let mut positioned = false;
            for next in through_end(self.screen.iter().skip(self.cursor_row + 1),
                |next| next.soft) {
                mark |= !next.format_views().is_empty();
                positioned |= next.has_recording_cells()
                    || next.formats.as_ref().map_or(false, |formats| formats.positioned != 0);
                if positioned { break; }
            }
            mark && !positioned
        } else { false };
        let shift = CellShift { start: self.column, count: width, columns: self.columns, insert };
        self.history.shift_joins(row, shift);
        self.screen[self.cursor_row].shift_cells(
            shift,
            content_end,
            self.style.erase(),
            self.content_stamp,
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
    }

    fn update_positioned_space_after_edit(&mut self, revision: i64, changed: Range<usize>) {
        let row = &self.screen[self.cursor_row];
        if let Some(entry) = &mut self.positioned_space {
            if entry.row == row.id && entry.revision == revision {
                // Unchanged prefix cells retain their negative search result.
                // A changed witness is rediscovered only if it is still a space.
                if changed.contains(&entry.witness) { entry.witness = usize::MAX; }
                entry.revision = row.content_revision;
                entry.checked = entry.checked.min(changed.start);
            }
        }
    }

    fn apply_recording_erase(&mut self, start: usize, end: usize, glyph: Range<usize>, starts_line: bool) {
        let row = &mut self.screen[self.cursor_row];
        let empty = !row.has_items_in(start..end);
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
        if empty_before_margin_glyph || emptied_margin {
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
        let split_tab_tail = row.text_end() == 0 && row.soft && row.trimmed_wrap_padding()
            && self.columns == usize::from(row.reflow_padding_width) && end == self.columns
            && row.tabs.last().map_or(false, |tail| usize::from(tail.end) == end
                && (end - start > 1 && usize::from(tail.start) < start
                    || row.tabs.iter().any(|tab| tab.origin == tail.origin && tab.start < tail.start
                        && usize::from(tab.start) < start && usize::from(tail.start) >= start)));
        let tab_padding_start = row.tabs.last().filter(|tab| split_tab_tail && usize::from(tab.end) == end)
            .map(|tab| if usize::from(tab.start) < start { start as u16 } else { 0 });
        let trims_tab_tail = row.soft && row.trimmed_wrap_padding() && row.text_end() != 0
            && end == self.columns && row.tabs.last().map_or(false, |tab| usize::from(tab.end) == end && usize::from(tab.start) < end);
        let unused_before_wide_wrap = row.soft && start + 1 == self.columns
            && row.cells.get(start).map_or(true, |cell| cell.width == 0)
            && next.and_then(|next| next.cells.first()).map_or(false, |cell| cell.width == 2);
        let before_wide_wrap = row.soft && usize::from(row.display_wrap_columns) + 1 == self.columns
            && next.and_then(|next| next.cells.first()).map_or(false, |cell| cell.width == 2);
        let continuation_at_margin = next.and_then(|r| r.cells.first())
            .map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding);
        let continuation_mark = next.map_or(false, |r| !r.format_views().is_empty());
        let edited_continuation = !unused_before_wide_wrap && row.promoted_wrap_padding()
            && row.soft && next.map_or(false, Row::has_text_content);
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
            && wide_at_tab_end
            && row.cells.get(glyph.start).map_or(false, |cell| cell.width > 0 && (row.text(*cell) == [32]
                || cell.width == 2 && !row.tabs.is_empty() || effective_end > glyph.start + cell.width as usize
                || cell.width == 1 && row.text_end() == glyph.start + 1 && !cell.blank.replaced_tab_slot()
                || !row.tabs.last().map_or(false, |tab| usize::from(tab.end) == glyph.start)));
        // The glyph which clipped the tab determines the newly exposed span.
        // Empty cells included in the same ECH do not move its endpoint.
        // The displaced slot and the following glyph belong to the same
        // erase whether the following glyph is live or already erased.
        let clips_tab_slot = wide_at_tab_end && row.cells[glyph.start].blank.replaced_tab_slot();
        let follower = glyph.start + 2;
        let next_glyph = row.cells.get(follower).copied().filter(|_| follower < effective_end);
        let erased_follower = row.cells.get(follower).copied().filter(|cell| cell.blank.erased());
        let clipped_wide = row.tabs.last().map(|tab| usize::from(tab.end)).filter(|&column| {
            row.cells.get(column).map_or(false, |cell| cell.width == 2 && cell.blank.replaced_tab_slot())
        });
        let separated_follower = clipped_wide.filter(|column| glyph.contains(column)).map_or(false, |column| {
            let tab_changed = glyph.start < column;
            let follower = row.cells[column].blank;
            row.trimmed_wrap_padding() && (follower.separated_tab_follower_erased()
                || tab_changed && (follower.erased_tab_follower()
                    || row.display_wrap_columns > row.wrapped_columns
                        && row.cells.get(column + 2).map_or(true, |cell| cell.width == 0)
                        && row.cells.get(column + 3..effective_end.min(row.cells.len())).map_or(false, |cells| {
                            cells.iter().any(|cell| cell.width > 0)
                        })))
        });
        let clipped_prefix = clipped_wide.filter(|&column| !empty && column + 2 <= glyph.start
            && !row.cells[column].blank.erased_tab_follower());
        let cleared_tab_suffix = separated_follower || clips_tab_slot && (next_glyph.map_or(false, |cell| cell.width == 2)
            || erased_follower.map_or(false, |cell| cell.blank.wide_tab_tail()));
        let exposes_display_suffix = clips_tab_slot && !cleared_tab_suffix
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
                && row.format_views().last().map_or(true, |mark| mark.column < u32::from(tab.end)));
            let restores_display_tail = !row.cells[i].inherited_tab_slot() && (!outside_tab || beyond_tab_gap) && row.cells[i].blank.after_tab()
                && row.cells.get(tail).map_or(false, |cell| cell.blank.after_tab() && cell.blank.display_only());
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
        let clears_projected_wide = !starts_line && row.soft && row.trimmed_wrap_padding() && effective_end == self.columns && start < self.columns
            && row.cells.get(margin_glyph).map_or(false, |cell| cell.width == 2 && (cell.blank.beyond_wrap()));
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
        if row.trimmed_wrap_padding() && anchor == Some(effective_end) {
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
                    while row.tabs.get(live_tab).map_or(false, |span| usize::from(span.end) <= column) { live_tab += 1; }
                    let live_slot = row.tabs.get(live_tab).map_or(false, |span| usize::from(span.start) <= column);
                    if live_slot || replaced {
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
        if resolves_mark_tail || removed_tab_suffix || cuts_interior_tab && content_changed {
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
            && !continuation_at_margin && !preserves_addressed_tail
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
        let pending_projected_tab = row.wrap_padding_flags & HAS_ERASED_WIDE_TAB_TAIL != 0;
        if content_changed && !starts_line && row.soft && row.trimmed_wrap_padding()
            && body_end == 0 && row.format_views().is_empty() && continuation_mark
            && !continuation_at_margin && !preserves_addressed_tail && row.wrapped_columns < wrap_extent
            && pending_projected_tab
        {
            // The last received item of the projected wrap was removed.
            // The following fragment still has its own body columns.
            row.recorded_wrap_padding = 0..wrap_extent;
            row.set_promoted_wrap_padding(false);
            {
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
        if let Some(first_blank) = tab_padding_start {
            row.wrapped_columns = wrap_extent;
            row.recorded_wrap_padding = first_blank.max(row.recording_end(false) as u16)..wrap_extent;
        } else if preserves_wrap_padding || trims_tab_tail {
            row.wrapped_columns = wrap_extent;
            row.recorded_wrap_padding = row.recording_end(false) as u16..wrap_extent;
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
    // Only the selected page can receive a mark. A parked normal page
    // catches up with a resize on its first return, before the next write.
    fn format_capacity(&self, alternate: bool) -> usize {
        let count = |row: &Row| row.max_formats_per_column(self.columns);
        let maximum = if alternate == self.parked.is_some() {
            self.screen.iter().map(count).max()
        } else if alternate {
            // clip_alternate keeps the top rows and the marks through the
            // right margin. Discarded marks cannot constrain the new page.
            self.alternate.iter().flat_map(|page| &page.screen)
                .take(self.screen_rows).map(count).max()
        } else {
            let page = self.parked.as_ref().unwrap();
            // Width changes are projected once in switch_screen, even
            // for a return with no subsequent marks.
            debug_assert_eq!(page.columns, self.columns);
            let returned = if page.rows != self.screen_rows {
                self.screen_rows.saturating_sub(page.screen.len())
            } else {
                0
            };
            page.screen.iter().rev().take(self.screen_rows)
                .chain(self.history.iter().rev().take(returned))
                .map(count).max()
        };
        MAX_FORMATS_PER_COLUMN.saturating_sub(maximum.unwrap_or(0))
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
        if operation > 3 || source > 2 { return Err(1); }
        if operation <= 2 {
            self.check_receive(flags)?;
        } else {
            Self::check_operation_flags(flags)?;
        }
        let observe = flags & 4 != 0;
        let mut row_moves = 0;
        let mut repeated_bytes = 0;
        let mut screen_changes = 0;
        let mut restores_initial_parked_page = false;
        if operation == 0 {
            if (self.finished && source != 2) || payload.len() > 1024 * 1024 {
                return Err(UNSUPPORTED);
            }
            let mut probe = Probe::from_source(source, self);
            probe.decode_source(&self.sources[source], payload, false)?;
            if probe.reply_count + pending_replies > MAX_REPLIES {
                return Err(4);
            }
            row_moves = probe.row_moves.min(self.retained) as u64;
            repeated_bytes = probe.repeated_bytes as u64;
            screen_changes = probe.screen_changes as u64;
            restores_initial_parked_page = probe.restores_initial_parked_page;
        } else if operation == 1 {
            let mut probe = Probe::from_source(0, self);
            #[cfg(all(test, windows))]
            check_eof_converter(&self.sources[0], EofConverterWalk::Estimate(0))?;
            probe.decode_source(&self.sources[0], &[], true)?;
            probe.replace_source(1);
            #[cfg(all(test, windows))]
            check_eof_converter(&self.sources[1], EofConverterWalk::Estimate(1))?;
            probe.decode_source(&self.sources[1], &[], true)?;
            restores_initial_parked_page = probe.restores_initial_parked_page;
            screen_changes = probe.screen_changes as u64;
        }
        let owned = self.quota;
        if operation == 2 {
            let terminal = if self.recording_terminal() {
                self.terminal_log.peak_growth(RECORDING_EFFECT_LIMIT)
            } else { 0 };
            let text = if self.recording_text() {
                let fragment = |n| if n == 0 { 0 } else { b"!![[FRG:hex=]]!!".len() + 2 * n };
                let mut pending = fragment(self.text_prefix_len);
                for source in &self.sources[..2] {
                    source.visit_text_fragments(|first, second| pending += fragment(first.len() + second.len()));
                }
                self.text_log.peak_growth(pending.min(RECORDING_EFFECT_LIMIT))
            } else { 0 };
            return Ok(owned + terminal + text);
        }
        let parked_resize = self.parked.as_ref().filter(|_| restores_initial_parked_page);
        let reflows_normal_text = parked_resize.map_or(false, |page| page.columns != self.columns);
        let required = if operation <= 2 {
            let bytes = if operation == 0 {
                payload.len() as u64 + repeated_bytes
            } else if operation == 1 && !self.finished {
                16
            } else {
                0
            };
            // A received control can expand to a printable marker. Include a
            // partial control from the preceding call, independently of rows.
            let text_effect = if self.recording_text() && (operation != 0 || source < 2) {
                (bytes + 8192) * 32
            } else { 0 };
            let terminal_effect = if self.recording_terminal() { bytes * 3 + 8192 } else { 0 };
            let recording = text_effect.min(RECORDING_EFFECT_LIMIT as u64)
                + terminal_effect.min(RECORDING_EFFECT_LIMIT as u64);
            let observations = if observe {
                // A decoded scalar or a silent codec operation consumes at
                // least one byte. Allow another event for screen changes,
                // plus carried prefixes and up to 32 modes from a prior CSI.
                (2 * payload.len() as u64 + 64) * 32
            } else {
                0
            };
            // Include the viewport, replacements from partial scrolls and
            // each scroll that can add a row to retained history.
            let extra_rows = bytes + row_moves + screen_changes + 1;
            let row_growth = (self.screen_rows as u64 + extra_rows)
                * (self.columns as u64 * 80 + size_of::<Row>() as u64 + 128) * 2;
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
// Match the managed parser: ESC inside OSC ends the ignored string and the
// next scalar is interpreted as an ordinary ESC continuation, not only ST.
fn consume_control_string(parser: &mut ControlParser, scalar: u32) -> Result<bool, i32> {
    let ControlParser { escape, osc, string_bytes } = parser;
    if *escape == ParserState::StringEscape {
        *escape = ParserState::Escape;
        return Ok(false);
    }
    if *escape != ParserState::String {
        return Ok(false);
    }
    if matches!(scalar, 24 | 26) || (scalar == 7 && *osc) {
        *escape = ParserState::Ground;
    } else if scalar == 27 {
        *escape = ParserState::StringEscape;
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
    SaveCursor,
    RestoreCursor,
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

}

enum Escape {
    Index(bool),
    ReverseIndex,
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
    parser: &mut ControlParser,
    mut parameters: Parameters<'_>,
) -> Result<Unit, i32> {
    if parser.escape == ParserState::StringEscape {
        parameters.clear();
    }
    if consume_control_string(parser, scalar)? {
        return Ok(Unit::Ignored);
    }
    let ControlParser { escape, osc, string_bytes } = parser;
    match scalar {
        27 => {
            *escape = ParserState::Escape;
            parameters.clear();
            return Ok(Unit::Ignored);
        }
        24 | 26 => {
            *escape = ParserState::Ground;
            return Ok(Unit::Ignored);
        }
        7 => return Ok(Unit::Bell),
        8..=15 => return Ok(Unit::Control),
        _ if is_control(scalar) => return Ok(Unit::Ignored),
        _ => {}
    }
    match *escape {
        ParserState::Ground => return Ok(Unit::Graphic),
        ParserState::Escape => {
            *escape = ParserState::Ground;
            match scalar {
                91 => *escape = ParserState::Csi,
                93 | 80 | 88 | 94 | 95 => {
                    *escape = ParserState::String;
                    *osc = scalar == 93;
                    *string_bytes = 0;
                }
                92 => {}
                68 | 69 => return Ok(Unit::Escape(Escape::Index(scalar == 69))),
                77 => return Ok(Unit::Escape(Escape::ReverseIndex)),
                55 => return Ok(Unit::SaveCursor),
                56 => return Ok(Unit::RestoreCursor),
                72 => return Ok(Unit::Escape(Escape::Tab)),
                61 | 62 => return Ok(Unit::Escape(Escape::Keypad(scalar == 61))),
                99 => return Ok(Unit::Escape(Escape::Reset)),
                0x20..=0x2f => {
                    parameters.push(scalar as u8)?;
                    *escape = ParserState::Intermediate;
                }
                _ => {}
            }
        }
        ParserState::Intermediate if (0x20..=0x2f).contains(&scalar) => parameters.push(scalar as u8)?,
        ParserState::Intermediate => {
            *escape = ParserState::Ground;
            let slot = match parameters.as_slice() {
                b"(" => 0,
                b")" => 1,
                _ => return Ok(Unit::Ignored),
            };
            if matches!(scalar, 48 | 66) {
                return Ok(Unit::Escape(Escape::Designate(slot, scalar == 48)));
            }
        }
        ParserState::Csi if scalar > 159 => {
            *escape = ParserState::Ground;
            return Ok(Unit::Graphic);
        }
        _ if (0x40..=0x7e).contains(&scalar) => {
            *escape = ParserState::Ground;
            return parse_csi(parameters.as_slice(), scalar as u8);
        }
        _ if (0x20..=0x3f).contains(&scalar) => parameters.push(scalar as u8)?,
        _ => *escape = ParserState::Ground,
    }
    Ok(Unit::Ignored)
}

#[cfg(windows)]
fn apply_codec_control(bytes: SourceBytes, escape: &mut ParserState, mut parameters: Parameters<'_>) {
    // A codec designation cancels a prior VT sequence, even outside a
    // recording interval. SO/SI leave the sequence in progress.
    if bytes.raw().starts_with(&[27]) {
        *escape = ParserState::Ground;
        parameters.clear();
    }
}

#[cfg(windows)]
enum LegacyBatch<'a> {
    Live(&'a mut Receiver, u32, bool),
    Estimate(&'a Receiver),
}

#[cfg(windows)]
impl LegacyBatch<'_> {
    fn decode(
        self,
        payload: &[u8],
        flush: bool,
        escape: ParserState,
        mut apply: impl FnMut(Event, usize) -> Result<ParserState, i32>,
    ) -> Result<(), i32> {
        let requires_apartment = match &self {
            Self::Live(receiver, ..) => receiver.requires_apartment(),
            Self::Estimate(receiver) => receiver.requires_apartment(),
        };
        let batch = || {
            // Clone and release the preview inside the same ICU apartment.
            let mut preview;
            let (receiver, interval, recording) = match self {
                Self::Live(receiver, interval, recording) => (receiver, interval, recording),
                Self::Estimate(receiver) => {
                    preview = receiver.clone_state()?;
                    (&mut preview, 0, false)
                }
            };
            let mut converter = BatchConverter::default();
            let escape = std::cell::Cell::new(escape);
            for (offset, byte) in payload.iter().copied().map(Some).chain(flush.then_some(None)).enumerate() {
                let input = crate::legacy_receive::DecodeInput {
                    byte,
                    in_vt: || legacy_vt_byte(escape.get(), byte),
                    interval,
                    recording,
                };
                receiver.decode_byte(&mut converter, input, |event, _| {
                    escape.set(apply(event, offset)?);
                    Ok(())
                })?;
            }
            Ok(())
        };
        if requires_apartment { in_receive_apartment(batch) } else { batch() }
    }
}

#[cfg(windows)]
fn legacy_vt_byte(escape: ParserState, byte: Option<u8>) -> bool {
    // Decode string text in the selected encoding. Let the parser consume its
    // controls literally so SO and SI in payload cannot change the decoder.
    byte.map_or(false, |b| match escape {
        ParserState::Ground => false,
        ParserState::String => b < 0x20,
        _ => b.is_ascii() && !matches!(b, 14 | 15),
    })
}

#[derive(Default)]
struct FormatRun {
    column: usize,
    count: usize,
    maximum: usize,
}

impl FormatRun {
    fn push(&mut self, column: usize) {
        self.count = if self.column == column { self.count + 1 } else { 1 };
        self.column = column;
        self.maximum = self.maximum.max(self.count);
    }
}

// Simulate decoding and bounded display effects without editing rows or
// copying retained content. REP needs only the last graphic of this source.
struct Probe<'a> {
    model: &'a Model,
    alternate_active: bool,
    screen_changes: usize,
    restores_initial_parked_page: bool,
    formats_remaining: PerScreen<Option<usize>>,
    source_graphic: [u32; 256],
    source_count: usize,
    source_was_graphic: bool,
    graphic_breaks: GraphemeState,
    charset: Charset,
    saved: PerScreen<Charset>,
    row_moves: usize,
    reply_count: usize,
    repeated_bytes: usize,
    pending: SourceBytes,
    started: bool,
    parser: ControlParser,
    parameters: [u8; 4096],
    parameter_count: usize,
}

impl<'a> Probe<'a> {
    fn from_source(source: usize, model: &'a Model) -> Self {
        let mut result = Self {
            model,
            alternate_active: model.parked.is_some(),
            screen_changes: 0,
            restores_initial_parked_page: false,
            formats_remaining: PerScreen::default(),
            source_graphic: [0; 256],
            source_count: 0,
            source_was_graphic: false,
            graphic_breaks: GraphemeState::default(),
            charset: Charset::default(),
            saved: PerScreen {
                normal: model.saved.normal.charset,
                alternate: model.saved.alternate.charset,
            },
            row_moves: 0,
            reply_count: 0,
            repeated_bytes: 0,
            pending: SourceBytes::default(),
            started: false,
            parser: ControlParser::default(),
            parameters: [0; 4096],
            parameter_count: 0,
        };
        result.replace_source(source);
        result
    }

    fn replace_source(&mut self, index: usize) {
        let source = &self.model.sources[index];
        self.pending = source.pending;
        self.started = source.started;
        self.parser = source.parser;
        self.parameter_count = source.parameters.len();
        self.parameters[..self.parameter_count].copy_from_slice(&source.parameters);
        self.source_count = source.last_graphic.len();
        self.source_was_graphic = source.last_was_graphic;
        self.graphic_breaks = source.graphic_breaks;
        self.charset = self.model.charsets[charset_slot(index)];
        self.source_graphic[..self.source_count].copy_from_slice(&source.last_graphic);
    }

    fn graphic(&mut self, c: u32) -> Result<(), i32> {
        if !self.source_was_graphic {
            self.graphic_breaks = GraphemeState::default();
        }
        if self.graphic_breaks.push(&self.model.unicode, c) {
            self.source_count = 0;
        }
        if self.source_count < 256 {
            self.source_graphic[self.source_count] = c;
            self.source_count += 1;
        }
        self.source_was_graphic = true;
        if c == 0xfeff {
            // Charge each page's marks to its busiest starting cell.
            let remaining = self.formats_remaining.active(self.alternate_active)
                .get_or_insert_with(|| self.model.format_capacity(self.alternate_active));
            *remaining = remaining.checked_sub(1).ok_or(RESOURCE)?;
        }
        Ok(())
    }

    fn decode_source(&mut self, _source: &Source, payload: &[u8], flush: bool) -> Result<(), i32> {
        #[cfg(windows)]
        if let Some(legacy) = &_source.legacy {
            return LegacyBatch::Estimate(legacy).decode(payload, flush, self.parser.escape, |event, _| {
                match event {
                    Event::Character(unit) => self.emit(unit.scalar())?,
                    Event::Codec(bytes) | Event::Fragment(bytes) => {
                        apply_codec_control(bytes, &mut self.parser.escape,
                            Parameters::Preview(&mut self.parameters, &mut self.parameter_count));
                    }
                }
                Ok(self.parser.escape)
            });
        }
        self.decode(payload, flush)
    }

    fn decode(&mut self, payload: &[u8], flush: bool) -> Result<(), i32> {
        let mut offset = 0;
        while offset < payload.len() {
            if self.pending.len == 0
                && self.parser.escape == ParserState::Ground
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
                    let last = payload[offset - 1] as u32;
                    self.source_graphic[0] = last;
                    self.source_count = 1;
                    self.source_was_graphic = true;
                }
                continue;
            }
            let byte = payload[offset];
            offset += 1;
            for unit in self.pending.utf8_byte(byte, false) {
                self.emit(unit.scalar())?;
            }
        }
        if flush && self.pending.len != 0 {
            self.pending = SourceBytes::default();
            self.emit(0xfffd)?;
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
            &mut self.parser,
            Parameters::Preview(&mut self.parameters, &mut self.parameter_count),
        )
        .map_err(|_| UNSUPPORTED)?;
        match unit {
            Unit::Escape(Escape::Designate(slot, graphics)) => self.charset.designate(slot, graphics),
            Unit::SaveCursor => self.save_cursor(),
            Unit::RestoreCursor => self.restore_cursor(),
            Unit::Escape(Escape::Reset) => {
                self.charset = Charset::default();
                self.saved = PerScreen::default();
                self.formats_remaining = PerScreen {
                    normal: Some(MAX_FORMATS_PER_COLUMN),
                    alternate: Some(MAX_FORMATS_PER_COLUMN),
                };
                self.alternate_active = false;
            }
            Unit::Csi(Csi::Modes(modes, set, _)) => {
                for mode in modes.into_iter().flatten() {
                    if let Mode::ScreenCursor(mode) = mode { self.set_cursor_mode(mode, set)?; }
                }
            }
            Unit::Csi(Csi::Reset) => {
                self.charset = Charset::default();
                *self.saved.active(self.alternate_active) = Charset::default();
            }
            Unit::Csi(Csi::Reply(_)) => self.reply_count += 1,
            Unit::Csi(Csi::Edit(Edit::ShiftRows { count, .. })) => {
                // No single command can move more than the visible rows.
                self.row_moves = self.row_moves.saturating_add(count.min(self.model.screen_rows));
            }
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
            _ => {}
        }
        Ok(())
    }
}

#[derive(Default)]
struct PerScreen<T> {
    normal: T,
    alternate: T,
}

impl<T> PerScreen<T> {
    fn active(&mut self, alternate: bool) -> &mut T {
        if alternate { &mut self.alternate } else { &mut self.normal }
    }
}

#[derive(Clone, Copy)]
enum CursorMode {
    Switch,
    ClearOnReturn,
    SaveRestore,
    SaveAndSwitch,
}

// Estimate and Execute must agree on the screen owning each command, even
// when a repeated mode changes a save without switching screens.
trait CursorCommands {
    fn save_cursor(&mut self);
    fn restore_cursor(&mut self);
    fn switch_screen(&mut self, enable: bool, clear_alternate: bool) -> Result<(), i32>;

    fn set_cursor_mode(&mut self, mode: CursorMode, set: bool) -> Result<(), i32> {
        match mode {
            CursorMode::Switch => self.switch_screen(set, false)?,
            CursorMode::ClearOnReturn => self.switch_screen(set, !set)?,
            CursorMode::SaveRestore if set => self.save_cursor(),
            CursorMode::SaveRestore => self.restore_cursor(),
            CursorMode::SaveAndSwitch if set => {
                self.save_cursor();
                self.switch_screen(true, true)?;
            }
            CursorMode::SaveAndSwitch => {
                self.switch_screen(false, false)?;
                self.restore_cursor();
            }
        }
        Ok(())
    }
}

impl CursorCommands for Model {
    fn save_cursor(&mut self) {
        *self.saved.active(self.parked.is_some()) = SavedCursor {
            position: Some(self.capture_position()),
            style: self.style,
            origin: self.origin,
            auto_wrap: self.auto_wrap,
            charset: self.charsets[charset_slot(self.active_source)],
        };
    }

    fn restore_cursor(&mut self) {
        let saved = *self.saved.active(self.parked.is_some());
        self.style = saved.style;
        self.origin = saved.origin;
        self.auto_wrap = saved.auto_wrap;
        *self.current_charset() = saved.charset;
        self.restore_position(saved.position.unwrap_or_default());
    }

    fn switch_screen(&mut self, enable: bool, clear_alternate: bool) -> Result<(), i32> {
        if enable && self.observe && self.active_source < 2 {
            self.observations.push(ReceiveObservation {
                scalar: 0,
                flags: 4,
            });
        }
        if self.parked.is_some() == enable {
            return Ok(());
        }
        if self.recording_terminal() {
            self.capture_terminal(true);
        }
        self.cluster_row = 0;
        self.archived_cluster = None;
        if enable {
            if clear_alternate { self.alternate = None; }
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
            let height_changed = parked.rows != self.screen_rows;
            let planned = if parked.columns != self.columns {
                Some(reflow::normal(self, &parked.screen, None, self.columns)?)
            } else {
                None
            };
            let normal = self.parked.take().unwrap();
            self.alternate = if clear_alternate {
                None
            } else {
                Some(self.take_page())
            };
            self.use_page(normal);
            if let Some(planned) = planned {
                self.apply_reflow(planned, self.columns, self.screen_rows);
            } else if height_changed {
                self.resize_normal_height(self.screen_rows);
            }
        }
        self.reconcile_cursor_modes();
        self.invalidate_layout();
        Ok(())
    }
}

impl CursorCommands for Probe<'_> {
    fn save_cursor(&mut self) {
        *self.saved.active(self.alternate_active) = self.charset;
    }

    fn restore_cursor(&mut self) {
        self.charset = *self.saved.active(self.alternate_active);
    }

    fn switch_screen(&mut self, enable: bool, clear_alternate: bool) -> Result<(), i32> {
        if enable != self.alternate_active {
            if clear_alternate {
                self.formats_remaining.alternate = Some(MAX_FORMATS_PER_COLUMN);
            }
            if !enable && self.screen_changes == 0 {
                self.restores_initial_parked_page = true;
                if let Some(page) = &self.model.parked {
                    if page.columns != self.model.columns {
                        self.formats_remaining.normal = Some(reflow::format_capacity(self.model, &page.screen)?);
                    }
                }
            }
            self.alternate_active = enable;
            self.screen_changes += 1;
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
    ScreenCursor(CursorMode),
    Mouse(u32),
    MouseCoordinates,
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
                (true, b"1048") => Some(Mode::ScreenCursor(CursorMode::SaveRestore)),
                (true, b"9") => Some(Mode::Mouse(9)),
                (true, b"1000") => Some(Mode::Mouse(1000)),
                (true, b"1002") => Some(Mode::Mouse(1002)),
                (true, b"1003") => Some(Mode::Mouse(1003)),
                (true, b"1006") => Some(Mode::MouseCoordinates),
                (true, b"47") => Some(Mode::ScreenCursor(CursorMode::Switch)),
                (true, b"1047") => Some(Mode::ScreenCursor(CursorMode::ClearOnReturn)),
                (true, b"1049") => Some(Mode::ScreenCursor(CursorMode::SaveAndSwitch)),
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
        b's' if parameters.is_empty() => return Ok(Unit::SaveCursor),
        b'u' if parameters.is_empty() => return Ok(Unit::RestoreCursor),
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
