use crate::encoding::LegacyEncoding;
use crate::unicode::{GraphemeState, Unicode};
use crate::receive::{DecodedUnit, SourceBytes};
use crate::{
    account, CellOrigin, CellView, Effects, FormatView, ReceiveObservation, RowView, ScreenRowView, TextPosition,
    ScreenState, SnapshotView, Stats, LIVE_MODELS, MAX_COLUMNS,
};
#[cfg(windows)]
use crate::legacy_receive::{in_receive_apartment, BatchConverter, Event, Receiver};
use std::collections::hash_map::DefaultHasher;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::mem::size_of;
use std::num::NonZeroUsize;
use std::ops::Range;
use std::sync::atomic::{AtomicI64, Ordering};

#[cfg(test)]
std::thread_local! {
    pub(super) static TAB_TAIL_VISITS: std::cell::Cell<usize> = std::cell::Cell::new(0);
    pub(super) static TEXT_CONTENT_COLUMN_VISITS: std::cell::Cell<usize> = std::cell::Cell::new(0);
    pub(super) static HISTORY_CELL_REWRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static TAIL_TRIM_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static FORMAT_COLUMN_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static DISPLAY_CELL_READS: std::cell::RefCell<Option<Vec<usize>>> = const { std::cell::RefCell::new(None) };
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
    if matches!(&source.decoder.codec, Codec::Legacy(receiver) if receiver.requires_apartment()) {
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
#[path = "csi.rs"]
mod csi;
#[path = "history.rs"]
mod history;
#[path = "recording.rs"]
mod recording;
#[path = "reflow.rs"]
mod reflow;
#[path = "row_columns.rs"]
mod row_columns;
use recording::{CaptureAction, TerminalCapture, TerminalLog, TerminalSpacing, TextLog, TextMarker};
use row_columns::{ColumnBits, PositionedGraphicQuery, PositionedWrapAnchors, RowColumns};
pub(crate) use history::MAX_DEPENDENCIES;
pub use history::{HistoryFragmentView, HistoryMatchView, HistoryPageView, HistoryPoint, HistoryRange,
    HistorySearchCheckpoint, HistorySearchPageView, HistorySearchWindow, OrdinalEquals};
// Native identities are process-unique and disjoint from C#'s positive row IDs.
static NEXT_ROW_ID: AtomicI64 = AtomicI64::new(-1);
fn next_row_id() -> i64 {
    NEXT_ROW_ID
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_sub(1))
        .expect("Native terminal row identity space exhausted.")
}
const NULL: u16 = u16::MAX;
const MAX_RETAINED_CLUSTER_SCALARS: usize = 256;
const MAX_RETAINED_CLUSTER_UNITS: usize = MAX_RETAINED_CLUSTER_SCALARS * char::MAX.len_utf16();
const MAX_FORMATS_PER_COLUMN: usize = 256;
const TEXT_EFFECT_LIMIT: usize = 512 * 1024;
const TERMINAL_EFFECT_LIMIT: usize = 256 * 1024;
// Admission charges reserved cells at the same rate as retained cells.
const CELL_QUOTA_BYTES: usize = 64;
pub const UNSUPPORTED: i32 = 2;
pub const RESOURCE: i32 = 3;

// Finish SSH DATA before stderr. Local echo remains usable after remote EOF.
const REMOTE_SOURCES: [usize; 2] = [0, 1];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Style {
    fg: u32,
    bg: u32,
    flags: u32,
}

// Rows about to disappear are consumed before the scroll. Their surviving
// suffix stays unwritten until the post-update threshold scope is known.
enum RetirementRemainder {
    RetainedPrefix(usize),
    BelowMargin { bottom: usize, wrap_line: i64, wrap_spacing: TerminalSpacing, first_suffix_line: Option<i64> },
}

impl Style {
    fn erase(self) -> Self {
        Self { bg: self.bg, ..Self::default() }
    }
}
impl CellView {
    const INHERITED_TAB_SLOT: u8 = 2;
    const INHERITED_POSITION: u8 = 4;
    const LOCAL_LEADING_SPACE: u8 = 8;
    const UNWRITTEN: u8 = 64;
    const RETIREMENT_CAPTURE: u8 = 128;

    fn inherited_tab_slot(&self) -> bool { self.glyph_flags & Self::INHERITED_TAB_SLOT != 0 }
    fn remember_inherited_tab_slot(&mut self) { self.glyph_flags |= Self::INHERITED_TAB_SLOT; }
    fn inherited_position(&self) -> bool { self.glyph_flags & Self::INHERITED_POSITION != 0 }
    fn remember_inherited_position(&mut self) { self.glyph_flags |= Self::INHERITED_POSITION; }
    fn local_leading_space(&self) -> bool { self.glyph_flags & Self::LOCAL_LEADING_SPACE != 0 }
    fn remember_local_leading_space(&mut self) { self.glyph_flags |= Self::LOCAL_LEADING_SPACE; }

    fn anchors_reflow(&self) -> bool {
        self.width != 0 || self.blank != Default::default() || self.origin != CellOrigin::Ordinary
    }

    fn contributes_gap(self) -> bool {
        self.width == 0 && !self.blank.erased_wrap_padding()
    }

    fn blank(s: Style) -> Self {
        Self {
            glyph_id: 0,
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
// Columns cover complete glyphs, even when only one cell was requested.
struct GlyphErase {
    columns: Range<usize>,
    style: Style,
    revision: i64,
    tab_glyph: Option<usize>,
}

#[derive(Clone, Copy)]
struct CellShift {
    start: usize,
    count: usize,
    columns: usize,
    insert: bool,
}

impl CellShift {
    fn shift_background(self, erased: &mut ColumnBits, cleared: Range<usize>) {
        let Self { start, count, columns, insert } = self;
        // The extra half of a split glyph survives the shift. Mark it in
        // source coordinates so its erase moves with the blank cell.
        erased.paint(cleared, true);
        if insert {
            erased.shift(start..start, count);
            erased.paint(columns..MAX_COLUMNS, false);
            erased.paint(start..start + count, true);
        } else {
            erased.shift(start..start + count, 0);
            erased.paint(columns - count..columns, true);
        }
    }

    fn project(self, column: usize) -> usize {
        if column < self.start { column }
        else if self.insert { (column + self.count).min(self.columns - 1) }
        else { column.saturating_sub(self.count).max(self.start) }
    }
}

#[derive(Clone, Copy, Default)]
struct DisplayBoundary {
    columns: i64,
    trailing_marks: i64,
    cell_marks: i64,
}

#[derive(Default)]
struct BoundaryDelta {
    columns: i64,
    trailing_marks: i64,
    cell_marks: i64,
}

#[derive(Clone, Copy)]
struct ReflowStart {
    line: i64,
    boundary: DisplayBoundary,
    removed: bool,
}

impl ReflowStart {
    fn delta_to(&self, current: DisplayBoundary) -> BoundaryDelta {
        BoundaryDelta {
            columns: current.columns - self.boundary.columns,
            trailing_marks: current.trailing_marks - self.boundary.trailing_marks,
            cell_marks: current.cell_marks - self.boundary.cell_marks,
        }
    }

    fn change(&self, destination: i64, delta: BoundaryDelta) -> crate::ReflowChange {
        crate::ReflowChange {
            line: self.line, start: self.boundary.columns, marks: self.boundary.trailing_marks,
            delta: delta.columns, mark_delta: delta.trailing_marks, cell_marks: self.boundary.cell_marks,
            cell_mark_delta: delta.cell_marks, destination,
        }
    }

    fn removed_change(&self) -> crate::ReflowChange {
        // Destination zero invalidates this fragment up to the next reported boundary.
        self.change(0, BoundaryDelta::default())
    }
}

#[derive(Clone, Copy)]
struct LogicalPosition {
    id: i64, utf16: i64, stored: i64, display_utf16: i64, display: DisplayBoundary,
}
#[derive(Clone, Copy)]
enum RowContinuation {
    HardBreak,
    SoftWrap(LogicalPosition),
}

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
    fn start(id: i64) -> Self {
        Self { id, utf16: 0, stored: 0, display_utf16: 0, display: DisplayBoundary::default() }
    }
}

struct StoredOffset {
    index: usize,
    boundary: bool,
}

struct RowEnds {
    text: usize,
    with_tabs: usize,
    with_wrap: usize,
}

struct Row {
    id: i64,
    logical: LogicalPosition,
    // The incoming boundary when this row was created by reflow. Unlike
    // logical, this does not move when a later edit is observed.
    reflow_start: Option<NonZeroUsize>,
    boundary_edited: bool,
    // Included only by ranges crossing into this logical line.
    entry_revision: i64,
    // A removed display break must not stamp the history of the joined
    // line. A reflow can remove this physical boundary altogether.
    join_revision: i64,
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
    // Spans that still display as spaces even without a soft wrap.
    displayed_tabs: u16,
    annotations: Option<Box<RowAnnotations>>,
    wrapped_columns: u16,
    // Physical extent of a reflowed fragment, including unrecorded margin cells.
    display_wrap_columns: u16,
    split_cut: u16,
    clip_columns: u16,
    clip_text_end: u16,
    clip_glyphs: Option<Box<ClipGlyphs>>,
    // A later write made the full erased wrap part of the recorded gap.
    restored_wrap: bool,
    recorded_wrap_padding: Range<u16>,
    promoted_padding: bool,
    archived_preceding_soft: u16,
    graphic_end: u16,
    sparse: Option<Box<RowColumns>>,
    positioned_wrap_anchors: PositionedWrapAnchors,
    positioned_graphic_query: std::cell::Cell<PositionedGraphicQuery>,
    positioned_space: PositionedSpace,
    soft: bool,
    tail: HistoryTail,
    state: u8,
}

const ROW_DIRTY: u8 = 1;
const ERASED_WRAP: u8 = 2;
// A wide glyph can wrap over an already occupied margin. The displayed
// width alone cannot distinguish this boundary after that cell is erased.
const WIDE_WRAP: u8 = 4;
// An erased gap split across rows. Its recorded width distinguishes a
// positioning gap from cursor padding without extending the display.
const SPLIT_RECORDING_GAP: u8 = 8;
const SHIFTED_CONTINUATION: u8 = 16;
// ED can paint the unused suffix of a page. These rows have a display
// identity, but no line to retain, reflow or scroll into history.
const UNUSED_PAGE_ROW: u8 = 32;
const PROJECTED_ERASE: u8 = 64;
// A reflow can leave only a default-background mask at this coordinate.
// Keep it for subsequent resizes without extending the exported page.
const PAGE_MASK_ONLY: u8 = 128;

#[derive(Clone, Copy, PartialEq, Eq)]
enum HistoryTail {
    End,
    // The gap positions a displayed tab but adds no history text.
    ExpandedTab,
    Graphic,
    Format,
}

const PRECEDING_FORMAT: u8 = 32;
// A received mark can anchor columns even if reflow moves it to column zero.
const POSITIONED_FORMAT: u8 = 16;
const PROJECTED_FORMAT_ANCHOR: u8 = 8;
const SHIFTED_FORMAT_ANCHOR: u8 = 4;
const UNWRITTEN_FORMAT: u8 = 1;

#[repr(u8)]
enum FormatPlacement {
    RowStart = 0,
    Preceding = PRECEDING_FORMAT,
    Positioned = POSITIONED_FORMAT,
}

enum FormatOrigin {
    Received,
    Shifted,
}

const RETIRING_FORMAT: u8 = 2;
const ANCHORS_EXPOSED_PADDING: u8 = 64;

#[derive(Default)]
struct RowAnnotations {
    // Alternate tabs can grow back for recording. Their restored columns
    // need fresh selection IDs without changing the original TAB span.
    alternate_tab_ids: Vec<u64>,
    views: Vec<FormatView>,
    flags: Vec<u8>,
    positioned: usize,
}

// A reader can skip any number of exports. Reading right to left, a
// glyph newer than one already seen cannot be the last original glyph
// in any such reader's row. Store the decreasing minima as inclusive
// runs, keeping the common consecutive case in the first pair.
struct ClipGlyphs {
    rightmost: [u64; 2],
    earlier: Box<[[u64; 2]]>,
}

impl ClipGlyphs {
    fn runs(cells: &[CellView], serial: u64) -> impl Iterator<Item = [u64; 2]> + '_ {
        let mut ceiling = serial;
        let mut candidates = cells.iter().rev().filter_map(move |cell| {
            let id = cell.glyph_id;
            if id == 0 || id > ceiling { return None; }
            ceiling = id - 1;
            Some(id)
        }).peekable();
        std::iter::from_fn(move || {
            let last = candidates.next()?;
            let mut first = last;
            while candidates.next_if_eq(&(first - 1)).is_some() { first -= 1; }
            Some([first, last])
        })
    }

    fn bytes(runs: usize) -> usize {
        if runs == 0 { 0 } else { size_of::<Self>() + (runs - 1) * size_of::<[u64; 2]>() }
    }

    fn capture(cells: &[CellView], serial: u64) -> Option<Box<Self>> {
        let mut runs = Self::runs(cells, serial);
        let rightmost = runs.next()?;
        let mut earlier = vec![[0; 2]; Self::runs(cells, serial).count() - 1].into_boxed_slice();
        for (slot, run) in earlier.iter_mut().zip(runs) { *slot = run; }
        Some(Box::new(Self { rightmost, earlier }))
    }
}

impl FormatView {
    fn column_index(&self) -> usize {
        #[cfg(test)]
        FORMAT_COLUMN_READS.set(FORMAT_COLUMN_READS.get() + 1);
        self.column as usize
    }
}

impl RowAnnotations {
    fn assign_tab_ids(&mut self, columns: Range<usize>, origin: u64) {
        let ids = &mut self.alternate_tab_ids;
        if ids.len() < columns.end { ids.resize(columns.end, 0); }
        for (offset, id) in ids[columns].iter_mut().enumerate() {
            *id = origin + offset as u64;
        }
    }

    fn shift_tab_ids(&mut self, shift: CellShift) {
        let CellShift { start, count, columns, insert } = shift;
        let ids = &mut self.alternate_tab_ids;
        let end = ids.len().min(columns);
        if start >= end { return; }
        if insert {
            let moved_end = end.min(columns - count);
            if moved_end <= start { return; }
            if ids.len() < moved_end + count { ids.resize(moved_end + count, 0); }
            ids.copy_within(start..moved_end, start + count);
        } else if start + count < end {
            ids.copy_within(start + count..end, start);
        }
    }

    fn insert(&mut self, index: usize, view: FormatView, flags: u8) {
        if flags != 0 || !self.flags.is_empty() {
            self.flags.resize(self.views.len(), 0);
            self.flags.insert(index, flags);
        }
        self.positioned += usize::from(flags & POSITIONED_FORMAT != 0);
        self.views.insert(index, view);
    }

    fn remove_formats(&mut self, removed: Range<usize>) {
        if removed.is_empty() { return; }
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
    }

    fn remove_columns_and_shift(
        &mut self, removed: Range<usize>, first: usize, shift: CellShift, revision: i64,
        row_start: FormatPlacement,
    ) {
        let CellShift { count, insert, .. } = shift;
        self.remove_formats(removed);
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
            if mark.column == 0 && *flags & PROJECTED_FORMAT_ANCHOR == 0
                && matches!(row_start, FormatPlacement::RowStart) {
                *flags &= !POSITIONED_FORMAT;
            } else if *flags & PRECEDING_FORMAT == 0 {
                *flags |= POSITIONED_FORMAT;
            }
            self.positioned += usize::from(*flags & POSITIONED_FORMAT != 0);
        }
    }

    fn bytes(&self) -> usize {
        size_of::<Self>() + self.views.capacity() * size_of::<FormatView>() + self.flags.capacity()
            + self.alternate_tab_ids.capacity() * size_of::<u64>()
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
    // A soft wrap exposed the tab's spaces as selectable text.
    expanded_at_wrap: bool,
    start: u16,
    end: u16,
    offset: u16,
    width: u16,
    // Original extent of an intact TAB clipped by alternate-screen resize.
    alternate_width: u16,
}

impl TabSpan {
    fn new(start: usize, end: usize, origin: u64) -> Self {
        Self {
            origin,
            terminal_flags: 0,
            expanded_at_wrap: false,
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

    fn displays_spaces(self) -> bool {
        #[cfg(test)]
        TAB_TAIL_VISITS.set(TAB_TAIL_VISITS.get() + 1);
        self.expanded_at_wrap || !self.intact()
    }

    fn retain_and_count_displayed(tabs: &mut Vec<Self>, mut keep: impl FnMut(&mut Self) -> bool) -> u16 {
        let mut displayed = 0;
        tabs.retain_mut(|tab| {
            if !keep(tab) { return false; }
            displayed += u16::from(tab.displays_spaces());
            true
        });
        displayed
    }

    fn extend_to(&mut self, end: u16, displayed: &mut u16) {
        *displayed -= u16::from(self.displays_spaces());
        self.end = end;
        *displayed += u16::from(self.displays_spaces());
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

struct GlyphWrite<'a> {
    text: &'a [u16],
    width: usize,
    style: Style,
    revision: i64,
    glyph_id: u64,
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
            self.column += 1;
            let cell = self.row.display_cell(column);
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
    fn used(&self) -> bool { self.state & UNUSED_PAGE_ROW == 0 }

    fn into_display_only(mut self) -> Self {
        self.state |= UNUSED_PAGE_ROW;
        self
    }

    fn into_page_mask(mut self) -> Self {
        self.state |= PAGE_MASK_ONLY;
        self.into_display_only()
    }

    fn mark_displayed(&mut self) { self.state &= !PAGE_MASK_ONLY; }

    fn mark_used(&mut self) { self.state &= !(UNUSED_PAGE_ROW | PAGE_MASK_ONLY); }

    fn displayed_rows(screen: &VecDeque<Row>) -> usize {
        screen.iter().rposition(|row| row.state & PAGE_MASK_ONLY == 0).map_or(0, |i| i + 1)
    }

    fn used_rows(screen: &VecDeque<Row>) -> usize {
        if screen.back().is_some_and(|row| !row.used()) {
            screen.partition_point(Row::used)
        } else {
            screen.len()
        }
    }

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
            reflow_start: None,
            boundary_edited: false,
            entry_revision: 0,
            join_revision: 0,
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
            displayed_tabs: 0,
            annotations: None,
            wrapped_columns: 0,
            display_wrap_columns: 0,
            split_cut: 0,
            clip_columns: 0,
            clip_text_end: 0,
            clip_glyphs: None,
            restored_wrap: false,
            recorded_wrap_padding: 0..0,
            promoted_padding: false,
            archived_preceding_soft: 0,
            graphic_end: 0,
            sparse: None,
            positioned_wrap_anchors: PositionedWrapAnchors::default(),
            positioned_graphic_query: Default::default(),
            positioned_space: PositionedSpace::default(),
            soft: false,
            tail: HistoryTail::End,
            state: ROW_DIRTY,
        }
    }
    fn into_spare(mut self) -> Self {
        self.cells.clear();
        self.arena.clear();
        self.plain.clear();
        self.tabs.clear();
        if let Some(formats) = &mut self.annotations {
            formats.alternate_tab_ids.clear();
            formats.views.clear();
            formats.flags.clear();
            formats.positioned = 0;
        }
        // Retain the reusable buffers, but release the position table.
        Self {
            cells: self.cells,
            arena: self.arena,
            plain: self.plain,
            tabs: self.tabs,
            annotations: self.annotations,
            ..Self::new(0, 0)
        }
    }
    fn dirty(&self) -> bool { self.state & ROW_DIRTY != 0 }
    fn bytes(&self) -> usize {
        self.cells.capacity() * size_of::<CellView>()
            + self.sparse.as_ref().map_or(0, |_| size_of::<RowColumns>())
            + self.arena.capacity() * 2
            + self.plain.capacity() * 2
            + self.positions.capacity() * size_of::<TextPosition>()
            + self.tabs.capacity() * size_of::<TabSpan>()
            + self.annotations.as_ref().map_or(0, |data| data.bytes())
            + self.clip_glyphs.as_ref().map_or(0, |glyphs| ClipGlyphs::bytes(1 + glyphs.earlier.len()))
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
        self.has_recording_cells() || self.annotations.as_ref().is_some_and(|formats| {
            // A mark on column zero can still consume padding exposed on
            // the preceding fragment. Reflow must retain that distance.
            formats.positioned != 0 || formats.views.last().is_some_and(|mark| mark.column != 0)
                || formats.flags.iter().any(|flags| flags & ANCHORS_EXPOSED_PADDING != 0)
        })
    }

    fn wide_wrap(&self) -> bool { self.state & WIDE_WRAP != 0 }

    fn wraps_wide_glyph(&self, columns: usize) -> bool {
        self.wide_wrap() || usize::from(self.display_wrap_columns) + 1 == columns
    }

    fn anchors_following_format(&self, origin: FormatOrigin, columns: usize) -> bool {
        if self.erased_wrap() || self.restored_wrap { return true; }
        if !self.soft { return false; }
        // A mark at the start of a continuation anchors the gap after
        // surviving input, even when an erase shortened that input.
        // An early wrap before a wide glyph establishes a gap even on
        // an empty fragment, whether the mark was received or shifted.
        let end = self.recording_end(false);
        self.wraps_wide_glyph(columns) && self.wrapped_columns > 0
            || self.has_recording_cells() && usize::from(self.display_wrap_columns) == end
            || usize::from(self.wrapped_columns) > end
                && (self.has_recording_cells() || matches!(origin, FormatOrigin::Shifted))
            // Reflow can put the whole interval between a glyph and a
            // newly addressed mark on otherwise empty wrapped fragments.
            || end == 0 && usize::from(self.wrapped_columns) == columns
                && (self.state & SPLIT_RECORDING_GAP != 0 || self.cells.iter()
                    .any(|cell| matches!(cell.origin, CellOrigin::EmptyWrapStart | CellOrigin::WideWrapStart)))
    }

    fn format_units(&self) -> usize {
        self.format_views().len() + self.last_format_column()
    }
    fn format_views(&self) -> &[FormatView] {
        self.annotations.as_ref().map_or(&[], |formats| formats.views.as_slice())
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
        self.annotations.as_ref().and_then(|formats| formats.flags.get(index)).copied().unwrap_or(0)
    }

    fn add_format(&mut self, column: usize, revision: i64, flags: u8, element_id: u64) -> Result<usize, i32> {
        let column = column as u32;
        let start = self.format_views().partition_point(|mark| mark.column < column);
        let end = self.format_views().partition_point(|mark| mark.column <= column);
        if end - start >= MAX_FORMATS_PER_COLUMN {
            return Err(RESOURCE);
        }
        let index = end;
        self.annotations.get_or_insert_with(Box::default).insert(
            index,
            FormatView {
                revision,
                column,
                scalar: 0xfeff,
                element_id,
            },
            flags,
        );
        self.invalidate();
        Ok(index)
    }

    fn receive_format(
        &mut self, column: usize, revision: i64, placement: FormatPlacement, recording: bool, element_id: u64,
    ) -> Result<(), i32> {
        // A received mark anchors the gap from the last graphic up to its
        // display address, including slots retained across earlier reflows.
        let fills_exposed_tail = self.fills_exposed_tab_tail(column);
        self.anchor_erased_gap(column);
        self.stamp_addressed_gap(column, revision);
        // The address can span both erased wrap padding and ordinary spaces,
        // or start at the margin just after a projected fragment.
        let anchors_padding = self.state & PROJECTED_ERASE != 0
            || self.cells[..column.min(self.cells.len())].last()
                .is_some_and(|cell| cell.blank.exposed_padding());
        let flags = placement as u8 | if anchors_padding { ANCHORS_EXPOSED_PADDING } else { 0 };
        let index = self.add_format(column, revision, flags, element_id)?;
        if recording {
            let formats = self.annotations.as_mut().unwrap();
            formats.flags.resize(formats.views.len(), 0);
            formats.flags[index] |= UNWRITTEN_FORMAT;
        }
        self.keep_interior_wrap_padding(column, 0, false);
        if fills_exposed_tail { self.shorten_exposed_tab_tail(); }
        Ok(())
    }

    fn format_range(&self, columns: Range<usize>) -> Range<usize> {
        let marks = self.format_views();
        let first = marks.partition_point(|mark| mark.column_index() < columns.start);
        let count = marks[first..].partition_point(|mark| mark.column_index() < columns.end);
        first..first + count
    }

    fn invalidate_display_text(&mut self) {
        self.revision += 1;
        self.state |= ROW_DIRTY;
    }
    fn invalidate(&mut self) {
        self.content_revision += 1;
        self.invalidate_display_text();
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
        if let Some(formats) = &self.annotations {
            items += formats.flags.iter().filter(|f| **f & (UNWRITTEN_FORMAT | RETIRING_FORMAT) != 0).count();
        }
        (cells, items)
    }
    fn splits_glyph_at(&self, column: usize) -> bool {
        self.cells.get(column).is_some_and(|cell| cell.width == -1)
    }

    fn glyph_columns(&self, start: usize, end: usize) -> Range<usize> {
        let first = start.saturating_sub(usize::from(self.splits_glyph_at(start)));
        let last = end + usize::from(self.splits_glyph_at(end));
        first..last
    }

    fn clear_cells(&mut self, start: usize, end: usize, revision: i64, erase: Style) -> bool {
        if start >= end { return false; }
        self.clear_glyph_cells(&GlyphErase {
            columns: self.glyph_columns(start, end), style: erase, revision, tab_glyph: None,
        })
    }

    fn clear_glyph_cells(&mut self, erase: &GlyphErase) -> bool {
        let changed = self.remove_glyphs(erase);
        let start = erase.columns.start;
        if changed { self.replace_graphics(erase.columns.clone(), start..start); }
        changed
    }

    // The caller either installs a replacement or resolves the surviving
    // prefix once, before any subsequent history or recording query.
    fn remove_glyphs(&mut self, erase: &GlyphErase) -> bool {
        let GlyphErase { columns: Range { start, end }, style, revision, tab_glyph } = *erase;
        self.invalidate_positioned_graphics(start..end);
        self.positioned_space.erase(start..end);
        self.erase_tab_columns(start as u16, end as u16);
        if start >= self.cells.len() || end <= start {
            return false;
        }
        let end = end.min(self.cells.len());
        let mut text_changed = false;
        let mut erased_tab_follower = false;
        for (column, cell) in (start..end).zip(&mut self.cells[start..end]) {
            let (revision, blank) = if cell.width != 0 {
                text_changed = true;
                if column != 0 && cell.width > 0 && cell.anchors_wrap_padding {
                    self.positioned_wrap_anchors.remove(1);
                }
                let mut blank = cell.blank.under_glyph();
                if cell.blank.after_tab() {
                    erased_tab_follower |= cell.width > 0;
                    blank.remember_tab_tail();
                }
                if cell.blank.replaced_tab_slot() {
                    blank.remember_replaced_tab_slot();
                }
                (revision, blank)
            } else {
                (cell.revision, cell.blank)
            };
            *cell = CellView { revision, blank, ..CellView::blank(style) };
        }
        // Keep the relationship on the surviving glyph if its follower was
        // erased first. Later erases can use it without rescanning the tail.
        if let Some(column) = tab_glyph.filter(|_| erased_tab_follower) {
            self.cells[column].blank.remember_erased_tab_follower();
        }
        self.refresh_retained_blanks(start..end);
        // Graphics are replaced by the caller. Keep the known suffix if it
        // survives this edit, otherwise keep everything before the edit.
        // A later fragment or mark can still own erased history spaces.
        let graphics = if self.graphic_end() > end { self.graphic_end() } else { start };
        let blanks = self.sparse.as_ref().map_or(0, |bits| bits.retained_blanks.end());
        let retain = graphics.max(usize::from(blanks)).max(self.history_gap_end()).max(self.last_format_column());
        self.cells.truncate(retain);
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
        // Count only the removed spans and their at most two surviving edges.
        let edges = left.into_iter().chain(right);
        self.displayed_tabs += edges.clone().filter(|tab| tab.displays_spaces()).count() as u16;
        self.displayed_tabs -= self.tabs.splice(first..after, edges)
            .filter(|tab| tab.displays_spaces()).count() as u16;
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
    fn write(&mut self, column: usize, write: &GlyphWrite<'_>) -> Result<bool, i32> {
        let GlyphWrite { text: value, width, style, revision, glyph_id } = *write;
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
        let glyph = self.glyph_columns(column, column + width);
        let changed = self.remove_glyphs(&GlyphErase {
            columns: glyph.clone(), style: Style::default(), revision, tab_glyph: None,
        });
        self.invalidate();
        if self.arena.len() > self.cells.len().max(128) * 8 {
            self.compact_arena();
        }
        if self.arena.len() + value.len() > 1024 * 1024 || value.len() > MAX_RETAINED_CLUSTER_UNITS {
            if changed { self.replace_graphics(glyph.clone(), glyph.start..glyph.start); }
            return Err(RESOURCE);
        }
        if self.cells.len() < column + width {
            self.cells
                .resize(column + width, CellView::blank(Style::default()));
        }
        let offset = self.arena.len() as u32;
        self.arena.extend_from_slice(value);
        self.cells[column] = CellView {
            glyph_id,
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
            blank: self.cells[column].blank.under_glyph(),
        };
        if width == 2 {
            self.cells[column + 1] = CellView {
                width: -1,
                blank: self.cells[column + 1].blank.under_glyph(),
                origin: if covered_input_space { CellOrigin::CoveredSpace } else { CellOrigin::Ordinary },
                ..CellView::blank(style)
            };
        }
        self.replace_graphics(glyph, column..column + width);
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

    // A new item can occupy the physical interval omitted before a
    // projected mark. Only the gap leading up to the item is now interior.
    fn anchor_erased_gap(&mut self, end: usize) {
        if self.state & PROJECTED_ERASE == 0 { return; }
        let marks = self.format_views();
        let before = marks.partition_point(|mark| mark.column as usize <= end);
        let first = self.graphic_end().max(marks[..before].last().map_or(0, |mark| mark.column as usize));
        let end = end.min(self.cells.len());
        if first >= end { return; }
        for cell in &mut self.cells[first..end] {
            if cell.blank.erased_wrap_padding() { cell.blank.anchor_erased_wrap_padding(); }
        }
        self.refresh_retained_blanks(first..end);
    }

    // A new glyph can anchor a gap on this row even when the glyph itself
    // wraps to the next row. Only expose the padding up to that position.
    fn anchor_display_gap(&mut self, column: usize) {
        let end = column.min(self.cells.len());
        // A painted blank occupies storage but does not delimit the gap.
        // Stop at the preceding input, including tabs and format marks.
        let first = self.recording_end(false);
        if first >= end { return; }
        for index in first..end {
            if self.cells[index].blank.display_only() {
                self.cells[index].blank.set_display_only(false);
                self.refresh_retained_blanks(index..index + 1);
            }
        }
    }

    fn write_received(&mut self, column: usize, glyph: &GlyphWrite<'_>) -> Result<(), i32> {
        let width = glyph.width;
        let is_space = glyph.text == [32];
        self.anchor_erased_gap(column);
        let fills_tab_tail = self.cells.get(column).map_or(false, |cell| cell.blank.after_tab());
        let fills_exposed_tail = self.fills_exposed_tab_tail(column);
        let tab = self.tabs.partition_point(|tab| usize::from(tab.end) <= column);
        // Original tab membership outlives the glyph that covered it. An
        // overlapping write can expose a blank half before a later write
        // occupies that same consumed slot.
        let base = column.saturating_sub(usize::from(self.cells.get(column).map_or(false, |cell| cell.width == -1)));
        let replaces_live_tab_slot = self.tabs.get(tab).map_or(false, |tab| usize::from(tab.start) <= column);
        let inherits_tab_slot = self.cells.get(base..(column + width).min(self.cells.len()))
            .map_or(false, |cells| cells.iter().any(|cell| cell.blank.replaced_tab_slot()));
        let replaces_tab_slot = replaces_live_tab_slot || inherits_tab_slot;
        let retains_position = self.cells.get(column).map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding)
            || !is_space && column.checked_sub(1).and_then(|column| self.cells.get(column))
                .map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding && self.text(*cell) != [32]);
        if self.soft && width != 0 && !is_space
            && column != 0 && self.tabs.is_empty() && self.wrapped_columns < self.display_wrap_columns && self.text_end() == 0 {
            // A new visible item needs the leading columns of its current
            // fragment, even if an intervening reflow saw only erased cells.
            self.anchor_display_gap(column);
        }
        self.stamp_addressed_gap(column, glyph.revision);
        if self.write(column, glyph)? {
            // Replacing the trailing cell leaves a position at the former
            // base, even if the replacement itself is subsequently erased.
            if base < column {
                self.cells[base].origin = CellOrigin::EditedGap;
                self.refresh_retained_blanks(base..column);
            }
            if self.erased_wrap() {
                // Keep the physical span. Its trailing blanks remain display
                // padding until a later fragment has content.
                self.wrapped_columns = self.display_wrap_columns;
            }
            if retains_position { self.set_wrap_anchor(column, true); }
            if fills_tab_tail { self.cells[column].blank.remember_tab_tail(); }
            if replaces_tab_slot { self.cells[column].blank.remember_replaced_tab_slot(); }
            if inherits_tab_slot && !replaces_live_tab_slot { self.cells[column].remember_inherited_tab_slot(); }
            // A received glyph anchors the physical interval after a tab.
            // Until that write, those slots only position the next screen row.
            self.anchor_tab_columns_before(column);
            self.keep_interior_wrap_padding(column, width, !is_space);
            if fills_exposed_tail {
                self.shorten_exposed_tab_tail();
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
        if self.recorded_wrap_padding.is_empty() || column < start && !replaces_left_content
        {
            return;
        }
        if column < start {
            self.recorded_wrap_padding = 0..0;
        } else {
            self.recorded_wrap_padding.start = ((column + width) as u16).min(self.recorded_wrap_padding.end);
        }
    }

    fn has_graphic_or_tab_in(&self, columns: Range<usize>) -> bool {
        self.cells[columns.start.min(self.cells.len())..columns.end.min(self.cells.len())].iter().any(|cell| cell.width != 0)
            || self.tabs.first().map_or(false, |first| usize::from(first.start) < columns.end
                && (usize::from(first.end) > columns.start || self.tabs.get(self.tabs.partition_point(|tab| usize::from(tab.end) <= columns.start))
                    .map_or(false, |tab| usize::from(tab.start) < columns.end)))
    }

    fn erase_page_columns(&mut self, range: Range<usize>, columns: usize, style: Style, revision: i64,
        erase_following: bool) {
        let glyphs = self.glyph_columns(range.start, range.end);
        let reaches_margin = glyphs.end == columns;
        // Only a whole-row page erase owns the mark received with wrap pending.
        let whole_row = glyphs.start == 0 && reaches_margin;
        let marks = self.format_range(glyphs.start..glyphs.end + usize::from(whole_row));
        self.explicit_erase(GlyphErase { columns: glyphs, style, revision, tab_glyph: None }, marks);
        if reaches_margin { self.erase_wrap_suffix(erase_following); }
    }

    fn explicit_erase(&mut self, erase: GlyphErase, marks: Range<usize>) {
        self.mark_displayed();
        self.sparse_columns().erased_background.paint(erase.columns.clone(), true);
        self.erase_glyphs(erase, marks);
    }

    fn erase_glyphs(&mut self, erase: GlyphErase, marks: Range<usize>) {
        let GlyphErase { columns: Range { start, end }, style, revision, .. } = erase;
        let tab_extent = if self.tabs.is_empty() { None } else { Some(self.recording_end(true)) };
        let old_tail = self.history_suffix_length();
        let text_changed = self.clear_glyph_cells(&erase);
        if style != Style::default() && self.cells.len() < end {
            // The gap before an erase beyond the stored cells stays unpainted.
            let from = self.cells.len().max(start);
            self.cells.extend((self.cells.len()..end).map(|column|
                CellView::blank(if column < start { Style::default() } else { style })));
            self.sparse_columns().retained_blanks.paint(from..end, true);
        }
        let removes_format = !marks.is_empty();
        if removes_format {
            // Removing a mark exposes the underlying history item even when
            // erasing the cell alone would have left a blank unchanged.
            let formats = self.annotations.as_mut().unwrap();
            let column = formats.views[marks.start].column_index();
            formats.remove_formats(marks);
            self.stamp_history_cells(column, end.min(self.history_columns()), revision);
        }
        let shortened_tab_tail = tab_extent.map_or(false, |end| end > self.recording_end(true));
        let content_changed = text_changed || removes_format || shortened_tab_tail;
        if content_changed {
            self.record_shortened_suffix(old_tail, revision);
            self.invalidate();
        } else {
            self.revision += 1;
        }
    }
    fn erase_line_columns(&mut self, erase: &RowErase, columns: usize, style: Style, stamp: i64) -> WrapAfterErase {
        let RowErase {
            requested: Range { start, end }, ref glyph, content_revision, tab_revision,
            extent, starts_line, next,
        } = *erase;
        let marks = self.format_range(glyph.clone());
        let erased_mark = !marks.is_empty();
        // If the glyph span extends beyond the request, the requested cells
        // already touch that wide glyph. Either way one mark lookup suffices.
        let empty = !erased_mark && !self.has_graphic_or_tab_in(start..end);
        let effective_end = glyph.end;
        let mut wrap_extent = extent;
        if self.cells.get(end - 1).map_or(false, |c| c.width > 0 && c.blank.after_tab()) {
            wrap_extent = wrap_extent.max(self.display_wrap_columns);
        }
        let unused_before_wide_wrap = self.soft && start + 1 == columns
            && self.cells.get(start).map_or(true, |cell| cell.width == 0)
            && next.starts_wide;
        let before_wide_wrap = self.soft && usize::from(self.display_wrap_columns) + 1 == columns
            && next.starts_wide;
        let continuation_at_margin = next.anchors_margin;
        let edited_continuation = !unused_before_wide_wrap && self.promoted_wrap_padding() && self.soft && next.has_text;
        let promoted = self.promoted_wrap_padding();
        // Erasing a submitted explicit space can shorten the current body
        // without extending the intrinsic wrap where that space was received.
        let space_before_margin_glyph = self.soft && end <= columns.saturating_sub(2)
            && self.cells.get(columns.saturating_sub(2)).map_or(false, |c| c.width == 2)
            && self.cells.get(start).map_or(false, |c| c.width == 1 && self.text(*c) == [32]);
        let wide_at_tab_end = self.cells.get(glyph.start).map_or(false, |c| c.width == 2)
            && self.tabs.last().map_or(false, |tab| usize::from(tab.end) == glyph.start);
        let short_recorded_wrap = space_before_margin_glyph || self.wrapped_columns < wrap_extent && wide_at_tab_end;
        // The glyph which clipped the tab determines the newly exposed span.
        // Empty cells included in the same ECH do not move its endpoint.
        let clips_tab_slot = wide_at_tab_end && self.cells[glyph.start].blank.replaced_tab_slot();
        let follower = glyph.start + 2;
        let next_glyph = self.cells.get(follower).copied().filter(|_| follower < effective_end);
        let clipped_wide = self.tabs.last().map(|tab| usize::from(tab.end)).filter(|&column| {
            self.cells.get(column).map_or(false, |cell| cell.width == 2 && cell.blank.replaced_tab_slot())
        });
        let clipped_prefix = clipped_wide.filter(|&column| !empty && column + 2 <= glyph.start
            && !self.cells[column].blank.erased_tab_follower());
        let cleared_tab_suffix = clips_tab_slot && next_glyph.map_or(false, |cell| cell.width == 2);
        let exposed_tail = (self.soft && self.display_wrap_columns > self.wrapped_columns && !next.has_mark).then(|| {
            let i = (glyph.start..effective_end.min(self.cells.len())).rev().find(|&i| self.cells[i].width > 0)?;
            let tail = i + self.cells[i].width as usize;
            let clipped_tab = (self.cells[i].width == 2
                || self.tabs.last().map_or(false, |tab| glyph.start >= usize::from(tab.end)
                    && i + 1 == tab.original_columns().end))
                && self.replaced_tab_cell_retains_projection(i)
                && self.tabs.last().map_or(false, |tab| usize::from(tab.start) < start && usize::from(tab.end) <= i);
            let outside_tab = self.cells[i].width == 2 && !self.cells[i].blank.replaced_tab_slot() && self.tabs.last().map_or(false, |tab|
                usize::from(tab.end) <= i && self.wrapped_columns >= tab.end);
            // A wide glyph beyond an untouched tab gap temporarily anchors
            // the display tail. Its erasure exposes that tail across reflow.
            let beyond_tab_gap = outside_tab && self.tabs.last().map_or(false, |tab|
                tab.end == self.wrapped_columns && usize::from(tab.end) < i && start >= usize::from(tab.end)
                && self.format_views().last().map_or(true, |mark| mark.column < u32::from(tab.end)));
            let restores_display_tail = !self.cells[i].inherited_tab_slot() && (!outside_tab || beyond_tab_gap) && self.cells[i].blank.after_tab()
                && self.cells.get(tail).map_or(false, |cell| cell.blank.after_tab() && cell.blank.display_only());
            ((restores_display_tail || clipped_tab && self.cells.get(tail).map_or(false, |cell| cell.blank.display_only() || cell.blank.beyond_wrap()))
                && self.last_format_column() < tail).then_some((tail, beyond_tab_gap))
        }).flatten();
        let mark_at_end = self.format_views().get(marks.end).is_some_and(|mark| mark.column_index() == effective_end);
        let promoted_suffix = promoted && start > usize::from(self.recorded_wrap_padding.start)
            && (start < usize::from(self.recorded_wrap_padding.end)
                || self.soft && end == columns && start == usize::from(self.recorded_wrap_padding.end) + 1)
            && !edited_continuation
            && !(mark_at_end
                && self.cells.get(start - 1).map_or(false, |cell| self.text(*cell) != [32])
                && self.cells.get(start..end).map_or(false, |cells| cells.iter().any(|cell| cell.width == 2)))
            && self.cells.get(start - 1).map_or(false, |cell| cell.width > 0 && (self.text(*cell) == [32] || self.text_end() <= end))
            && !self.cells.get(start).map_or(false, |cell| cell.width == -1)
            && (end == columns || self.cells.get(start).map_or(true, |cell| cell.width == 0));
        let projected_end = self.recorded_wrap_padding.end;
        let erased_tab_tail = promoted && self.tabs.last().map_or(false, |tab|
            start < usize::from(tab.end) && end >= usize::from(tab.end))
            && effective_end >= self.recording_end(false) && effective_end < columns;
        let tab_anchor_at_margin = continuation_at_margin && columns.checked_sub(2)
            .and_then(|column| self.cells.get(column))
            .map_or(false, |cell| cell.width == 2 && cell.blank.replaced_tab_slot());
        let clipped_slot = self.cells.get(glyph.start).map_or(false, |c| c.width == 1 && c.blank.replaced_tab_slot())
            && self.tabs.last().map_or(false, |tab| usize::from(tab.end) == glyph.start);
        let row_glyph_erased = self.cells.get(glyph.start).map_or(false, |cell| cell.width > 0);
        self.explicit_erase(GlyphErase {
            columns: glyph.clone(), style, revision: stamp, tab_glyph: clipped_prefix,
        }, marks);
        let tab_changed = tab_revision != self.tab_revision;
        let content_changed = content_revision != self.content_revision || tab_changed;
        let body_end = self.recording_end(false);
        let tab_ends_body = self.soft && self.tabs.last().map_or(false, |tab| usize::from(tab.end) == body_end);
        if let Some((tail, anchored_gap)) = exposed_tail {
            // Removing a glyph that clipped a tab exposes the remainder of
            // its display span up to the next received continuation.
            for cell in self.cells.iter_mut().skip(tail).take_while(|c| c.width == 0 && c.blank.after_tab()) {
                cell.blank.set_display_only(false);
            }
            let intrinsic_end = self.wrapped_columns;
            self.wrapped_columns = self.display_wrap_columns;
            self.recorded_wrap_padding = if anchored_gap { intrinsic_end } else { self.wrapped_columns }..self.wrapped_columns;
            self.set_promoted_wrap_padding(anchored_gap);
            return WrapAfterErase::Complete;
        }
        let cleared_mark_endpoint = erased_mark && body_end <= glyph.start && glyph.start > 0
            && self.cells.get(glyph.start - 1).map_or(false, |cell| {
                body_end == glyph.start
                    && (cell.width == -1 || cell.width > 0
                        && (cell.blank.replaced_tab_slot() || row_glyph_erased))
                    && self.tabs.last().map_or(false, |tab| usize::from(tab.end) < glyph.start)
            });
        let shortened_tab = tab_ends_body && (cleared_tab_suffix || erased_mark && body_end <= start && self.text_end() <= start)
            || body_end == glyph.start && clipped_slot && self.text_end() <= glyph.start;
        let removes_margin_anchor = tab_anchor_at_margin && effective_end == columns;
        if continuation_at_margin && self.soft && (projected_end == self.display_wrap_columns || removes_margin_anchor)
            && (erased_tab_tail || tab_ends_body || removes_margin_anchor
                || tab_changed && (self.tabs.is_empty() || tab_anchor_at_margin))
            && content_changed
        {
            let end = self.display_wrap_columns;
            return self.finish_erased_wrap(end, end..end);
        }
        if shortened_tab || cleared_mark_endpoint || erased_tab_tail
            && (self.tabs.is_empty() || !continuation_at_margin)
            && !mark_at_end {
            return self.finish_erased_wrap(wrap_extent, body_end as u16..wrap_extent);
        }
        if starts_line && (promoted || before_wide_wrap)
            && self.soft && start == 0 && end >= usize::from(wrap_extent)
            && (content_changed || start == 0 && end == columns) && !self.has_text_content() && self.tabs.is_empty()
        {
            return self.finish_erased_wrap(wrap_extent, 0..wrap_extent);
        }
        if promoted_suffix && content_changed {
            return self.finish_erased_wrap(wrap_extent, start as u16..projected_end.max(wrap_extent));
        }
        if promoted && !short_recorded_wrap && content_changed {
            WrapAfterErase::RestoreThenCheckMargin(wrap_extent)
        } else {
            WrapAfterErase::CheckMargin
        }
    }

    fn finish_erased_wrap(&mut self, wrap_extent: u16, padding: Range<u16>) -> WrapAfterErase {
        self.wrapped_columns = wrap_extent;
        self.recorded_wrap_padding = padding;
        self.set_promoted_wrap_padding(false);
        WrapAfterErase::Complete
    }

    fn preserve_erased_wrap_gap(&mut self, start: usize, wrap_extent: u16) {
        let body_end = self.recording_end(false);
        if body_end <= start && body_end <= usize::from(wrap_extent) {
            // Preserve the display slots at the wrap boundary. The gap
            // stays interior while the following row still has an edit.
            self.wrapped_columns = wrap_extent;
            self.recorded_wrap_padding = body_end as u16..wrap_extent;
        }
    }

    fn erase_allows_margin_restore(&self, end: usize, columns: usize) -> bool {
        !self.cells.get(columns.saturating_sub(2)).is_some_and(|cell| cell.width == 2)
            || end >= columns - 1
    }

    fn shift_cells(
        &mut self,
        shift: CellShift,
        content_end: usize,
        style: Style,
        revision: i64,
        unpositioned_tail: bool,
        row_start: FormatPlacement,
    ) {
        let CellShift { start, count, columns, insert } = shift;
        // Restoring an erased wrap establishes the physical distance to
        // later input. A shift changes its cells but not that distance.
        let moves_recording_extent = unpositioned_tail && self.soft && !self.restored_wrap
            && self.recorded_wrap_padding.is_empty() && usize::from(self.wrapped_columns) <= content_end;
        let shifts_text = self.shift_reaches_body(start, content_end);
        let old_tail = self.history_suffix_length();
        // Default backgrounds can extend past the last stored cell.
        self.mark_displayed();
        // An insertion removes no columns, but its boundary can split a glyph.
        let cleared = self.glyph_columns(start, if insert { start } else { start + count });
        shift.shift_background(&mut self.sparse_columns().erased_background, cleared.clone());
        if !shifts_text {
            if start >= self.cells.len() && style == Style::default() { return; }
            // At the right margin a lone blank cannot move. Repainting it
            // must preserve any position established by an earlier edit.
            if start + 1 == columns {
                if let Some(cell) = self.cells.get_mut(start).filter(|cell| cell.width == 0) {
                    if cell.style() != style {
                        cell.foreground = style.fg;
                        cell.background = style.bg;
                        cell.flags = style.flags;
                        self.refresh_retained_blanks(start..start + 1);
                        self.revision += 1;
                    }
                    return;
                }
            }
        }
        if start < usize::from(self.recorded_wrap_padding.end) {
            self.recorded_wrap_padding.end = self.recorded_wrap_padding.end.min(start as u16);
        }
        if !cleared.is_empty() {
            self.clear_glyph_cells(&GlyphErase { columns: cleared, style, revision, tab_glyph: None });
        }
        let mut clipped_wide = false;
        if insert {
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
            // An insertion in the body can displace the last glyph entirely.
            // The inserted columns still position the fragment during reflow.
            let mut inserted = CellView::blank(style);
            if shifts_text {
                // Record what the insertion displaced before clipping it.
                // Losing a glyph leaves the next wrap's gap independent.
                inserted.origin = if unpositioned_tail && self.cells.iter().skip(columns).any(|cell| cell.blank.display_only()) {
                    CellOrigin::DisplacedPadding
                } else { CellOrigin::EditedGap };
            }
            self.cells[start..start + count].fill(inserted);
            self.shift_column_index(start..start, count);
            clipped_wide = self.clip_cells(columns, style);
            if shifts_text || style != Style::default() {
                self.sparse_columns().retained_blanks.paint(start..start + count, true);
            }
        } else {
            if start < self.cells.len() {
                let end = (start + count).min(self.cells.len());
                if start == 0 && end != 0
                    && self.cells.get(end).map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding) {
                    self.positioned_wrap_anchors.remove(1);
                }
                self.positioned_wrap_anchors.move_suffix(start, end - start, 0);
                self.cells.drain(start..end);
                self.shift_column_index(start..end, 0);
            }
            if style != Style::default() {
                self.cells.resize(
                    self.cells.len().max(columns - count),
                    CellView::blank(Style::default()),
                );
                self.cells.resize(columns, CellView::blank(style));
                self.sparse_columns().retained_blanks.paint(columns - count..columns, true);
            }
        }
        if shifts_text { self.shift_tabs(shift); }
        if moves_recording_extent && (!insert || self.recording_end(false) > start && !clipped_wide) {
            // A reflowed extent is a column in the edited body, not a
            // permanent minimum width. Transport it with the surviving cells.
            let extent = usize::from(self.wrapped_columns);
            if start < extent {
                self.wrapped_columns = if insert { (extent + count).min(columns) }
                    else { extent.saturating_sub(count).max(start) } as u16;
            }
        }
        if let Some(formats) = self.annotations.as_mut().filter(|_| shifts_text) {
            let first = formats.views.partition_point(|mark| (mark.column as usize) < start);
            let delete_end = formats.views.partition_point(|mark| (mark.column as usize) < start + count);
            let retain_end = if insert {
                formats.views.partition_point(|mark| mark.column as usize <= columns - count)
            } else { formats.views.len() };
            let removed = if insert { retain_end..formats.views.len() } else { first..delete_end };
            formats.remove_columns_and_shift(removed, first, shift, revision, row_start);
        }
        // A deletion can bring display padding from beyond an early wrap
        // into the gap that positions the continuation, even if no text moved.
        if !insert && self.soft && start < usize::from(self.wrapped_columns) {
            self.anchor_display_gap(usize::from(self.wrapped_columns));
        }
        if !shifts_text {
            self.revision += 1;
            return;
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
        if let Some(data) = &mut self.annotations { data.shift_tab_ids(shift); }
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
            // Tab columns in the deleted interval have already been removed.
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
        self.displayed_tabs = TabSpan::retain_and_count_displayed(&mut self.tabs, |tab| tab.start < tab.end);
        self.tabs.dedup_by(|next, prior| {
            if prior.joins(*next) {
                self.displayed_tabs -= u16::from(next.displays_spaces());
                prior.extend_to(next.end, &mut self.displayed_tabs);
                true
            } else {
                false
            }
        });
    }
    fn resize_alternate_tabs(&mut self, columns: usize, element_serial: &mut u64) {
        self.displayed_tabs = TabSpan::retain_and_count_displayed(&mut self.tabs, |tab| {
            let old_end = tab.end;
            if !tab.resize_alternate(columns as u16) { return false; }
            if tab.end > old_end {
                // Only the restored suffix needs new IDs. The original TAB
                // already reserved the slots for these columns.
                let restored = usize::from(old_end)..usize::from(tab.end);
                self.annotations.as_mut().unwrap().assign_tab_ids(restored, *element_serial + 1);
                *element_serial += u64::from(tab.end - old_end);
            }
            true
        });
    }
    fn add_tab(&mut self, start: usize, end: usize, terminal_recording: bool, origin: u64, alternate: bool) -> bool {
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
        let old_extent = self.wrap_display_extent();
        let erased = self.erase_tab_columns(start as u16, end as u16);
        if erased {
            self.revision += 1;
        }
        let index = self.tabs.partition_point(|tab| usize::from(tab.start) < start);
        let span_count = self.tabs.len();
        let mut tab = TabSpan::new(start, end, origin);
        tab.expanded_at_wrap = self.soft;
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
        if alternate {
            self.annotations.get_or_insert_with(Box::default).assign_tab_ids(start..end, origin);
        }
        self.anchor_erased_gap(start);
        let added = self.tabs.len() - span_count;
        self.displayed_tabs += self.tabs[index..index + added].iter()
            .filter(|tab| tab.displays_spaces()).count() as u16;
        self.keep_interior_wrap_padding(usize::from(self.tabs[index].start), 0, false);
        self.keep_interior_wrap_padding(usize::from(self.tabs[index + added - 1].end) - 1, 1, false);
        // Even an intact tab can extend the gap before a continuation.
        // Refresh the cached text and its offsets together in that case.
        if old_extent != self.wrap_display_extent()
            || self.tabs[index..].first().map_or(false, |span| span.origin == tab.origin && !span.intact()) {
            self.invalidate_display_text();
        } else if !erased {
            // Filling an existing gap changes its element IDs even when
            // the displayed spaces and their positions stay the same.
            self.revision += 1;
        }
        self.change_tab_revision();
        true
    }

    fn append_tab_column(&mut self, source: TabSpan, column: usize, target: usize) {
        let offset = column as u16 - source.start + source.offset;
        let target = target as u16;
        // A split tab has already exposed its spaces. Rejoining the fragments
        // restores TAB for recording without shortening the displayed text.
        let next = TabSpan {
            start: target, end: target + 1, offset,
            expanded_at_wrap: source.expanded_at_wrap || !source.intact(),
            ..source
        };
        if let Some(previous) = self.tabs.last_mut().filter(|tab| tab.joins(next)) {
            previous.extend_to(next.end, &mut self.displayed_tabs);
        } else {
            self.displayed_tabs += u16::from(next.displays_spaces());
            self.tabs.push(next);
        }
    }

    fn tab_extent(&self) -> usize {
        self.tabs.last().map_or(0, |tab| usize::from(tab.end))
    }

    fn displayed_tab_extent(&self) -> usize {
        if self.soft { return self.tab_extent(); }
        if self.displayed_tabs == 0 { return 0; }
        self.tabs.iter().rfind(|tab| tab.displays_spaces()).map_or(0, |tab| usize::from(tab.end))
    }

    fn display_blank_extent(&self) -> usize {
        // A wrap still positions the cursor when only its continuation
        // was erased. Select the gap only if it positions later input.
        let extent = match self.history_tail() {
            HistoryTail::End if self.soft => 0,
            HistoryTail::Format | HistoryTail::ExpandedTab => self.wrapped_columns.max(self.display_wrap_columns),
            _ => self.wrapped_columns,
        };
        self.displayed_tab_extent().max(usize::from(extent))
    }

    // A hard break and a soft wrap with zero padding are distinct.
    fn wrap_display_extent(&self) -> Option<usize> {
        self.soft.then(|| self.display_blank_extent())
    }

    fn update_wrap_display(&mut self, previous: Option<usize>) -> usize {
        let current = self.wrap_display_extent();
        // Both the cached plain text and the managed snapshot depend on
        // this extent, even when a new glyph reuses the same soft wrap.
        if current != previous { self.invalidate_display_text(); }
        current.unwrap_or(0)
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
        else if self.history_tail() == HistoryTail::End && (self.displayed_tabs != 0 || self.soft && !self.tabs.is_empty()) {
            HistoryTail::ExpandedTab
        }
        else { self.history_tail() }
    }

    fn history_tail(&self) -> HistoryTail {
        if self.soft { self.tail } else { HistoryTail::End }
    }

    fn set_history_tail(&mut self, follows: HistoryTail, edit_stamp: Option<i64>) {
        if !self.soft || self.history_tail() == follows { return; }
        let old_extent = self.display_blank_extent();
        let was_interior = self.has_interior_wrap();
        self.tail = follows;
        let end = self.update_wrap_display(Some(old_extent));
        if let Some(stamp) = edit_stamp.filter(|_| self.has_interior_wrap()) {
            self.stamp_history_gap(if was_interior { old_extent } else { 0 }, end, stamp);
        }
    }

    // A resize between erasure and a later write can put the entire
    // interval on one row. It then has no wrap transition to stamp.
    fn stamp_addressed_gap(&mut self, column: usize, stamp: i64) {
        if column <= self.graphic_end() { return; }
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
        // A previously exposed gap can have outstanding proofs for any
        // subrange. Refresh each such revision, even for identical blanks.
        let stored = self.cells.len();
        if start < stored {
            let existing = &mut self.cells[start..end.min(stored)];
            #[cfg(test)]
            HISTORY_CELL_REWRITES.with(|n| n.set(n.get() + existing.len()));
            for cell in existing { cell.revision = stamp; }
        }
        if stored < end {
            self.cells.extend((stored..end).map(|column| CellView {
                revision: if column >= start { stamp } else { 0 },
                ..CellView::blank(Style::default())
            }));
        }
    }

    fn has_interior_wrap(&self) -> bool {
        matches!(self.history_tail(), HistoryTail::Graphic | HistoryTail::Format)
    }

    // Cells inside a wrap leave history spaces when erased. Beyond it,
    // removing a glyph or format shifts the next fragment or hard break.
    fn history_suffix_length(&self) -> usize {
        let end = self.history_gap_end();
        if self.graphic_end() <= end && self.format_views().is_empty() { return 0; }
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
        if let Some(mark) = self.annotations.as_mut().and_then(|f| f.views.first_mut()).filter(|m| m.column == 0) {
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

    fn ends(&self) -> RowEnds {
        let text = self.text_end();
        let with_tabs = text.max(self.tab_extent());
        RowEnds { text, with_tabs, with_wrap: with_tabs.max(usize::from(self.wrapped_columns)) }
    }

    fn recording_end(&self, continues: bool) -> usize {
        let ends = self.ends();
        if continues { ends.with_wrap } else { ends.with_tabs }
    }

    // When a margin retires only the suffix, count the intervening spaces
    // with the same rules as capture, skipping every occupied tab span.
    fn add_recording_gaps(&self, spacing: &mut TerminalSpacing) {
        let mut count = |start: usize, end: usize| {
            let cells = &self.cells[start.min(self.cells.len())..end.min(self.cells.len())];
            spacing.gap += end - start - cells.len();
            for &cell in cells {
                if cell.contributes_gap() { spacing.add_blank(cell.blank.exposed_padding()); }
            }
        };
        let mut start = 0;
        for tab in &self.tabs {
            count(start, usize::from(tab.start));
            start = usize::from(tab.end);
        }
        count(start, self.recording_end(true));
    }

    fn shift_reaches_body(&self, column: usize, content_end: usize) -> bool {
        column < content_end
            || self.format_views().last().map_or(false, |mark| mark.column as usize == column)
    }

    fn wide_tail_covers_input_space(&self, column: usize) -> bool {
        self.cells.get(column + 1).map_or(false, |cell| cell.width == -1 && cell.origin == CellOrigin::CoveredSpace)
    }

    fn reflow_cell_end(&self) -> usize {
        // Repainting can leave allocated blanks even after a color reset.
        // Keep received spaces and positions established by edits, tabs or wraps.
        self.cells.iter().rposition(CellView::anchors_reflow).map_or(0, |index| index + 1)
    }

    fn reflow_columns(&self) -> usize {
        self.reflow_cell_end().max(self.ends().with_wrap)
    }

    fn graphic_end(&self) -> usize { usize::from(self.graphic_end) }

    fn last_graphic(&self) -> Option<&CellView> {
        let last = self.graphic_end().checked_sub(1)?;
        let base = last - usize::from(self.cells[last].width == -1);
        Some(&self.cells[base])
    }

    fn set_wrap_anchor(&mut self, column: usize, anchored: bool) {
        let cell = self.cells[column];
        if cell.anchors_wrap_padding == anchored { return; }
        self.invalidate_positioned_graphics(column..column + 1);
        if cell.width > 0 && column != 0 {
            if anchored { self.positioned_wrap_anchors.add(column); }
            else { self.positioned_wrap_anchors.remove(1); }
        }
        if column <= usize::from(self.positioned_space.prefix) && cell.width > 0 && self.text(cell) == [32] {
            self.positioned_space.invalidate_from(column);
        }
        self.cells[column].anchors_wrap_padding = anchored;
    }

    // Reserve and capture the same whole glyphs before changing the row.
    // A repeated cut at the narrowest width replaces the previous evidence.
    fn alternate_clip_cells(&self, old_columns: usize, columns: usize) -> Option<&[CellView]> {
        if columns >= old_columns || self.clip_columns != 0 && columns > usize::from(self.clip_columns) {
            return None;
        }
        let end = columns - usize::from(self.splits_glyph_at(columns));
        Some(&self.cells[..self.graphic_end().min(end)])
    }

    fn clip_cells(&mut self, columns: usize, erase: Style) -> bool {
        if self.cells.len() <= columns { return false; }
        self.positioned_space.invalidate_from(columns);
        let clips_wide = self.splits_glyph_at(columns);
        if clips_wide {
            self.set_wrap_anchor(columns - 1, false);
            self.cells[columns - 1] = CellView::blank(erase);
        }
        let end = columns - usize::from(clips_wide);
        if self.graphic_end() > end {
            self.replace_graphics(end..self.graphic_end(), end..end);
        }
        if self.positioned_wrap_anchors.may_be_clipped(columns) {
            let clipped = self.cells[columns..].iter()
                .filter(|cell| cell.width > 0 && cell.anchors_wrap_padding).count() as u16;
            self.positioned_wrap_anchors.remove(clipped);
        }
        self.cells.truncate(columns);
        if let Some(bits) = &mut self.sparse {
            bits.retained_blanks.paint(columns..MAX_COLUMNS, false);
            // Cell shifts always have a paint index. Clipping the alternate
            // screen during resize must not allocate one.
            if clips_wide { bits.erased_background.paint(end..columns, true); }
        }
        if clips_wide { self.refresh_retained_blanks(end..columns); }
        clips_wide
    }

    fn has_live_graphic(&self) -> bool { self.graphic_end != 0 }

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
        let witness = self.graphic_bases(columns.start..end).find(|&column| owns_position(&self.cells[column]));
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
                && self.graphic_bases(usize::from(tab.end)..column)
                    .any(|i| self.cells[i].blank.replaced_tab_slot())))
    }

    fn preserves_preceding_columns(&self) -> bool {
        !self.positioned_wrap_anchors.is_empty() || self.cells.first()
            .map_or(false, |cell| cell.width > 0 && cell.anchors_wrap_padding)
    }

    fn has_positioned_space_before(&mut self, end: usize) -> bool {
        if self.positioned_wrap_anchors.is_empty() { return false; }
        let end = end.min(self.cells.len());
        let checked = usize::from(self.positioned_space.prefix);
        if checked >= end { return false; }
        if self.positioned_space.found { return true; }
        let is_space = |cell: &CellView| {
            #[cfg(test)]
            TEXT_CONTENT_COLUMN_VISITS.with(|n| n.set(n.get() + 1));
            cell.width > 0 && cell.anchors_wrap_padding && self.text(*cell) == [32]
        };
        let first = if let Some(column) = self.positioned_wrap_anchors.single_column() {
            // A shift can place an anchored space at the row head, which
            // is excluded from the count of anchors at later columns.
            [0, column].into_iter().find(|&i| (checked..end).contains(&i) && is_space(&self.cells[i]))
        } else {
            self.graphic_bases(checked..end).find(|&column| is_space(&self.cells[column]))
        };
        self.positioned_space = PositionedSpace { prefix: first.unwrap_or(end) as u16, found: first.is_some() };
        first.is_some()
    }

    fn retained_padding_end(&self) -> Option<usize> {
        let start = usize::from(self.recorded_wrap_padding.start);
        let end = usize::from(self.recorded_wrap_padding.end);
        // Only a positioned survivor beyond the interval owns its gap.
        // If one survives, it also extends past every interior graphic.
        if self.preserves_preceding_columns() {
            let mut before = self.graphic_end();
            while let Some(column) = self.last_graphic_base(end..before) {
                #[cfg(test)]
                TEXT_CONTENT_COLUMN_VISITS.set(TEXT_CONTENT_COLUMN_VISITS.get() + 1);
                let cell = &self.cells[column];
                if cell.anchors_wrap_padding { return Some(column + cell.width as usize); }
                before = column;
            }
        }
        let column = self.last_graphic_base(start..end)?;
        #[cfg(test)]
        TEXT_CONTENT_COLUMN_VISITS.set(TEXT_CONTENT_COLUMN_VISITS.get() + 1);
        Some(column + self.cells[column].width as usize)
    }

    fn promoted_wrap_padding(&self) -> bool { self.promoted_padding }

    fn set_promoted_wrap_padding(&mut self, promoted: bool) { self.promoted_padding = promoted; }

    fn omitted_wrap_padding(&self) -> Range<u16> {
        if self.promoted_wrap_padding() { 0..0 } else { self.recorded_wrap_padding.clone() }
    }

    fn display_cell(&self, column: usize) -> Option<CellView> {
        let cell = self.cells.get(column)?;
        #[cfg(test)]
        DISPLAY_CELL_READS.with_borrow_mut(|reads| {
            if let Some(reads) = reads { reads.push(column); }
        });
        Some(*cell)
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
        self.row_items(self.cells.len().max(self.display_blank_extent()).max(self.last_format_column()))
    }

    fn trimmed_items(&self, blank_end: usize) -> RowItems<'_> {
        self.row_items(blank_end.max(self.text_end()))
    }

    fn visit_history(&self, visit: impl FnMut(&[u16], usize, u16)) -> usize {
        let blank_end = self.history_gap_end();
        let items = self.trimmed_items(blank_end);
        let end = items.end;
        items.visit_display(blank_end, visit);
        end
    }

    fn history_text(&self) -> &[u16] {
        &self.plain[..self.plain.len() - self.history_padding()]
    }

    // An interior offset belongs to the character spanning it. Compact rows
    // have one stored character and one display cell per UTF-16 unit.
    fn stored_at(&self, offset: usize) -> StoredOffset {
        if self.positions.is_empty() { return StoredOffset { index: offset, boundary: true }; }
        let index = self.positions.partition_point(|pos| pos.end as usize <= offset);
        let boundary = self.positions.get(index).map_or(true, |pos| pos.start as usize == offset);
        StoredOffset { index, boundary }
    }

    fn stored_before(&self, offset: usize) -> usize {
        let at = self.stored_at(offset);
        at.index + usize::from(!at.boundary)
    }

    fn column_and_format(&self, offset: usize) -> (u16, Option<u16>) {
        let index = self.stored_at(offset).index;
        let Some(pos) = self.positions.get(index) else {
            let column = if self.positions.is_empty() { offset } else { self.history_columns() };
            return (column as u16, None);
        };
        let format = (pos.width == 0).then(|| {
            let first = self.positions[..index].partition_point(|item| item.column < pos.column);
            (index - first) as u16
        });
        (pos.column, format)
    }

    fn spans(&self, from: usize, to: usize) -> impl DoubleEndedIterator<Item = Range<usize>> + '_ {
        let first = self.stored_at(from).index;
        (first..self.stored_before(to)).map(move |index| {
            #[cfg(test)]
            history::SPAN_VISITS.set(history::SPAN_VISITS.get() + 1);
            let Some(pos) = self.positions.get(index) else { return index..index + 1; };
            from.max(pos.start as usize)..to.min(pos.end as usize)
        })
    }

    fn continuation(&self) -> RowContinuation {
        let stored = if self.positions.is_empty() { self.plain.len() } else { self.positions.len() };
        self.continuation_after(self.history_text().len(), stored - self.history_padding(), self.plain.len())
    }

    fn display_continuation(&self, prior: DisplayBoundary) -> DisplayBoundary {
        // A format mark inside the last wide glyph extends the trailing
        // run in the text, but belongs to a different cell from the wrap.
        let columns = self.text_end().max(self.display_blank_extent());
        let marks = self.format_views();
        if columns == 0 {
            return DisplayBoundary {
                columns: prior.columns,
                trailing_marks: prior.trailing_marks + marks.len() as i64,
                cell_marks: prior.cell_marks + marks.len() as i64,
            };
        }
        let count_from = |start| {
            (marks.len() - marks.partition_point(|mark| (mark.column as usize) < start)) as i64
        };
        let cell_marks = count_from(columns);
        let trailing_marks = if self.cells.get(columns - 1).is_some_and(|cell| cell.width < 0) {
            count_from(columns - 1)
        } else {
            cell_marks
        };
        DisplayBoundary { columns: prior.columns + columns as i64, trailing_marks, cell_marks }
    }

    fn continuation_after(&self, utf16: usize, stored: usize, display_utf16: usize) -> RowContinuation {
        if !self.soft { return RowContinuation::HardBreak; }
        RowContinuation::SoftWrap(LogicalPosition {
            id: self.logical.id,
            utf16: self.logical.utf16 + utf16 as i64,
            stored: self.logical.stored + stored as i64,
            display_utf16: self.logical.display_utf16 + display_utf16 as i64,
            display: self.display_continuation(self.logical.display),
        })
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
        // Retirement can precede materialization of the row's display text.
        // Count the selectable spaces beyond its history text without a copy.
        let padding = self.display_blank_extent().saturating_sub(blanks);
        self.continuation_after(utf16, stored, utf16 + padding)
    }

    fn start_after(&mut self, prior: RowContinuation) {
        self.logical = match prior {
            RowContinuation::HardBreak => LogicalPosition::start(self.id),
            RowContinuation::SoftWrap(position) => position,
        };
    }

    fn prepare_position(&mut self, previous: &mut Option<RowContinuation>) {
        // Without a predecessor, preserve any prefix lost to retention.
        if let Some(prior) = *previous { self.start_after(prior); }
        self.refresh_plain();
        *previous = Some(self.continuation());
    }

    fn expose_tabs_at_wrap(&mut self) {
        // A soft row displays every tab span, including those before the
        // margin. Erasing later input can leave any of them at the end.
        for tab in &mut self.tabs {
            tab.expanded_at_wrap = true;
        }
        self.displayed_tabs = self.tabs.len() as u16;
    }

    fn wrap(&mut self, column: usize, stamp: i64, wide: bool) -> RowAdvance {
        // A wide glyph can wrap before a write reaches the addressed cell.
        // It anchors the outgoing gap just as a write at that column would.
        self.anchor_erased_gap(column);
        self.anchor_display_gap(column);
        self.expose_tabs_at_wrap();
        let previous = self.history_gap_end();
        let transition = self.advance(true, column);
        if wide { self.state |= WIDE_WRAP; }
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
        let previous = self.wrap_display_extent();
        self.restored_wrap = false;
        self.tail = if soft { HistoryTail::Graphic } else { HistoryTail::End };
        self.state &= !(ERASED_WRAP | WIDE_WRAP | SPLIT_RECORDING_GAP);
        if self.soft && !soft { self.trim_recording_wrap(); }
        self.soft = soft;
        self.display_wrap_columns = if soft { column.max(self.recording_end(false)) as u16 } else { 0 };
        if soft {
            self.wrapped_columns = self.display_wrap_columns;
            let column = usize::from(self.display_wrap_columns);
            let keep_formats = self.format_views().last().map_or(false, |mark| mark.column as usize == column);
            if keep_formats {
                self.annotations.as_mut().unwrap().attach_wrap_boundary(column);
            }
        }
        self.update_wrap_display(previous);
        RowAdvance {
            row_id: self.id,
            continuation: self.retiring_continuation(),
        }
    }

    fn restore_erased_wrap(&mut self, stamp: i64) {
        // Reflow can split an erased interval across several rows. Restoring
        // its physical width can expose more spaces than the tail change did.
        let previous = self.history_gap_end();
        self.anchor_erased_gap(usize::from(self.display_wrap_columns));
        self.restored_wrap = true;
        self.wrapped_columns = self.display_wrap_columns;
        self.state &= !ERASED_WRAP;
        // Only the surviving input determines the history tail. A tab can
        // restore the recorded width without contributing history text.
        self.stamp_history_gap(previous, self.history_gap_end(), stamp);
        self.invalidate();
    }

    fn has_erased_margin(&self) -> bool { self.state & ERASED_WRAP != 0 }

    fn erased_wrap(&self) -> bool {
        self.soft && self.has_erased_margin()
    }

    fn erase_wrap_suffix(&mut self, erase_following: bool) {
        if self.soft {
            self.restored_wrap = false;
            // ED 1 can erase the whole row but leave its continuation in
            // place. Its recorded width still separates the surviving items.
            if erase_following && !self.has_text_content() { self.trim_recording_wrap(); }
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
        let mut positions = Vec::new();
        let blank_end = self.display_blank_extent();
        let items = self.trimmed_items(blank_end);
        let position_limit = items.end + self.format_views().len();
        plain.reserve(position_limit);
        self.display_padding = items.visit_display(blank_end, |text, column, width|
            append_display(&mut plain, &mut positions, position_limit, text, column, width));
        self.plain = plain;
        self.positions = positions;
        self.state &= !ROW_DIRTY;
    }

    fn last_format_column(&self) -> usize {
        self.format_views().last().map_or(0, |mark| mark.column as usize)
    }

    fn text_end(&self) -> usize {
        self.graphic_end().max(self.last_format_column())
    }
}

impl RowItems<'_> {
    fn visit_display(self, blank_end: usize, mut visit: impl FnMut(&[u16], usize, u16)) -> u16 {
        let mut column = 0;
        for item in self.filter(|item| !item.blank) {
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
}
fn append_display(
    plain: &mut Vec<u16>,
    positions: &mut Vec<TextPosition>,
    position_limit: usize,
    text: &[u16],
    column: usize,
    width: u16,
) {
    let start = plain.len() as u32;
    let needs_position = start as usize != column || width != 1 || text.len() != 1;
    if positions.is_empty() && needs_position {
        // At most one entry per display column plus each zero-width mark.
        // Avoid holding two growing position buffers during a moving realloc.
        positions.reserve_exact(position_limit);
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
    String(StringFamily),
    StringEscape(StringFamily),
    Intermediate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StringFamily {
    Osc,
    Dcs,
    Sos,
    Pm,
    Apc,
}

impl StringFamily {
    fn introduced_by(scalar: u32) -> Option<Self> {
        match scalar {
            93 => Some(Self::Osc),
            80 => Some(Self::Dcs),
            88 => Some(Self::Sos),
            94 => Some(Self::Pm),
            95 => Some(Self::Apc),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
enum StringEnd {
    Bel,
    St,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ControlParser {
    escape: ParserState,
    string_bytes: usize,
}

// A graphic's boundary and width use the scalar whose spelling Text and the
// display share. Non-graphic operations keep the scalar without encoding it.
#[derive(Clone, Copy)]
struct ResolvedScalar<'a> {
    scalar: u32,
    units: &'a [u16],
}

impl<'a> ResolvedScalar<'a> {
    fn encode(scalar: u32, buffer: &'a mut [u16; 2], #[cfg(test)] received: bool) -> Self {
        let units = char::from_u32(scalar).unwrap().encode_utf16(buffer);
        #[cfg(test)]
        if received {
            recording_work::GRAPHIC_UTF16.with(|count| {
                let (scalars, total) = count.get();
                count.set((scalars + 1, total + units.len()));
            });
        }
        Self { scalar, units }
    }
}

// Each source and its admission preview have independent REP state. A control
// ends the cluster but leaves its spelling available to the next REP.
#[derive(Clone, Copy)]
struct PreviousGraphic {
    prefix: [u16; MAX_RETAINED_CLUSTER_UNITS],
    len: usize,
    scalars: usize,
    breaks: GraphemeState,
}

impl Default for PreviousGraphic {
    fn default() -> Self {
        Self {
            prefix: [0; MAX_RETAINED_CLUSTER_UNITS],
            len: 0,
            scalars: 0,
            breaks: GraphemeState::default(),
        }
    }
}

impl PreviousGraphic {
    fn interrupt(&mut self) { self.breaks = GraphemeState::default(); }

    fn preview(&mut self, unicode: &Unicode, scalar: u32) {
        self.push(unicode, ResolvedScalar::encode(scalar, &mut [0; 2], #[cfg(test)] false));
    }

    fn push(&mut self, unicode: &Unicode, graphic: ResolvedScalar<'_>) {
        // Even an unstored suffix can determine the next boundary.
        if self.breaks.push(unicode, graphic.scalar) {
            self.len = 0;
            self.scalars = 0;
        }
        if self.scalars < MAX_RETAINED_CLUSTER_SCALARS {
            self.prefix[self.len..self.len + graphic.units.len()].copy_from_slice(graphic.units);
            self.len += graphic.units.len();
            self.scalars += 1;
        }
    }

    fn spelling(&self) -> &[u16] { &self.prefix[..self.len] }

    fn chars(&self) -> impl Iterator<Item = char> + '_ {
        char::decode_utf16(self.spelling().iter().copied()).map(|c| c.expect("complete REP scalar"))
    }

    // Take a copy before the first write can change this source's graphic.
    fn repeat(self, count: usize, mut write: impl FnMut(ResolvedScalar<'_>) -> Result<(), i32>) -> Result<(), i32> {
        if self.len == 0 { return Ok(()); }
        for _ in 0..count {
            let mut rest = self.spelling();
            for scalar in self.chars() {
                let (units, tail) = rest.split_at(scalar.len_utf16());
                write(ResolvedScalar { scalar: scalar as u32, units })?;
                rest = tail;
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Source {
    decoder: Decoder,
    stream: Stream,
}

#[derive(Default)]
struct Decoder {
    pending: SourceBytes,
    codec: Codec,
}

enum Codec {
    Utf8 { started: bool },
    #[cfg(windows)]
    Legacy(Receiver),
}

impl Default for Codec {
    fn default() -> Self { Self::Utf8 { started: false } }
}

#[derive(Default)]
struct Stream {
    parser: ControlParser,
    parameters: Vec<u8>,
    previous: PreviousGraphic,
    text_sequence: Vec<u8>,
    // Legacy string payloads need a second spelling in UTF-8.
    decoded_sequence: Option<Vec<u8>>,
    text_sequence_split: bool,
}

impl Stream {
    fn clear_text_sequence(&mut self, split: bool) {
        self.text_sequence.clear();
        if let Some(decoded) = &mut self.decoded_sequence { decoded.clear(); }
        self.text_sequence_split = split;
    }

    // A scalar other than backslash, an invalid unit or a codec operation
    // rules out ST. Keep the ESC only if it belongs to this recording interval.
    fn separate_string_escape(&mut self, log: &mut TextLog) {
        let recorded = self.text_sequence.last() == Some(&27);
        if recorded { self.text_sequence.pop(); }
        if !self.text_sequence.is_empty() {
            log.hex_marker(b"FRG", &[&self.text_sequence]);
        }
        self.clear_text_sequence(!recorded);
        if recorded {
            self.text_sequence.push(27);
            if let Some(decoded) = &mut self.decoded_sequence { decoded.push(27); }
        }
    }
}

impl Source {
    fn remote(encoding: Option<LegacyEncoding>, shift_kana: bool) -> Self {
        #[cfg(windows)]
        if let Some(encoding) = encoding {
            return Self {
                decoder: Decoder {
                    pending: SourceBytes::default(),
                    codec: Codec::Legacy(Receiver::new(encoding, shift_kana)),
                },
                stream: Stream { decoded_sequence: Some(Vec::new()), ..Stream::default() },
            };
        }
        #[cfg(not(windows))]
        let _ = (encoding, shift_kana);
        Self::default()
    }

    fn local_echo() -> Self {
        // A leading U+FEFF in confirmed local input is content, not a signature.
        Self {
            decoder: Decoder { pending: SourceBytes::default(), codec: Codec::Utf8 { started: true } },
            stream: Stream::default(),
        }
    }

    fn visit_text_fragments(&self, mut emit: impl FnMut(&[u8], &[u8])) {
        let pending = &self.decoder.pending;
        let suffix = pending.eligible();
        let mut sequence = self.stream.text_sequence.as_slice();
        // A multibyte lead following ESC already rules out the ASCII ST
        // terminator, even if no scalar has reached the parser at cutoff.
        if matches!(self.stream.parser.escape, ParserState::StringEscape(_)) && pending.len != 0 && sequence.len() > 1 && sequence.last() == Some(&27) {
            let (string, escape) = sequence.split_at(sequence.len() - 1);
            emit(string, &[]);
            sequence = escape;
        }
        // A pending JIS ESC starts a different operation. A bare ESC in a
        // string may still be the first byte of ST. Pending character bytes
        // otherwise continue the same unfinished unit as the parser prefix.
        let new_escape = pending.raw().starts_with(&[27]) && !(matches!(self.stream.parser.escape, ParserState::String(_)) && pending.len == 1);
        if new_escape && !sequence.is_empty() && !suffix.is_empty() {
            emit(sequence, &[]);
            emit(suffix, &[]);
        } else if !sequence.is_empty() || !suffix.is_empty() {
            emit(sequence, suffix);
        }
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

// No positioned space precedes the prefix boundary. At the boundary
// we either found the first one or stopped looking.
#[derive(Default)]
struct PositionedSpace {
    prefix: u16,
    found: bool,
}

impl PositionedSpace {
    fn invalidate_from(&mut self, start: usize) {
        if usize::from(self.prefix) >= start {
            self.prefix = start as u16;
            self.found = false;
        }
    }

    fn erase(&mut self, columns: Range<usize>) {
        if self.found && columns.contains(&usize::from(self.prefix)) {
            self.found = false;
            self.prefix = columns.end as u16;
        }
    }
}

// Only the erased row changes. The same continuation governs both the
// original padding and any restoration after the edit.
#[derive(Clone, Copy, Default)]
struct WrapContinuation {
    preserves_columns: bool,
    graphic_after_gap: bool,
    has_text: bool,
    starts_wide: bool,
    anchors_margin: bool,
    has_mark: bool,
}

impl WrapContinuation {
    fn from_row(row: Option<&Row>) -> Self {
        let Some(row) = row else { return Self::default() };
        let first = row.cells.first();
        Self {
            preserves_columns: row.preserves_preceding_columns(),
            graphic_after_gap: row.has_live_graphic() && first.map_or(true, |cell| cell.width == 0),
            has_text: row.has_text_content(),
            starts_wide: first.is_some_and(|cell| cell.width == 2),
            anchors_margin: first.is_some_and(|cell| cell.width > 0 && cell.anchors_wrap_padding),
            has_mark: !row.format_views().is_empty(),
        }
    }
}

enum WrapAfterErase {
    Complete,
    CheckMargin,
    RestoreThenCheckMargin(u16),
}

struct RowErase {
    requested: Range<usize>,
    glyph: Range<usize>,
    content_revision: i64,
    tab_revision: u64,
    extent: u16,
    starts_line: bool,
    next: WrapContinuation,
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

    fn insertion_column(self) -> usize {
        let trailing = matches!(self.affinity, CursorAffinity::AfterCell | CursorAffinity::WideMargin);
        self.column + usize::from(trailing)
    }

    fn visible_column(self, columns: usize) -> (usize, bool) {
        let position = self.insertion_column();
        (position.min(columns - 1), self.after_cell() && position == columns)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CellAnchor {
    row: usize,
    column: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClusterLocation {
    None,
    Screen(i64),
    Retained(usize),
}

#[derive(Clone, Copy, Default)]
enum SavedPosition {
    #[default]
    Unsaved,
    Visible(CursorAnchor),
    Retained { screen: CursorAnchor, anchor: CursorAnchor, row_id: i64 },
    Lost(CursorAnchor),
}

impl SavedPosition {
    fn screen(self) -> CursorAnchor {
        match self {
            Self::Unsaved => CursorAnchor::default(),
            Self::Visible(screen) | Self::Retained { screen, .. } | Self::Lost(screen) => screen,
        }
    }

    fn resolve(self, history: &history::Scrollback) -> Option<CursorAnchor> {
        match self {
            Self::Visible(screen) => Some(CursorAnchor { row: history.len() + screen.row, ..screen }),
            Self::Retained { anchor, row_id, .. } => history.get(anchor.row)
                .filter(|row| row.id == row_id).map(|_| anchor),
            Self::Unsaved | Self::Lost(_) => None,
        }
    }

    fn remap(&mut self, mapped: Option<CursorAnchor>, history: &history::Scrollback) {
        if matches!(self, Self::Unsaved | Self::Lost(_)) { return; }
        *self = match mapped {
            Some(anchor) if anchor.row < history.len() => Self::Retained {
                screen: self.screen(), anchor, row_id: history[anchor.row].id,
            },
            // A visible save uses a screen coordinate, even if the text scrolls.
            Some(anchor) => Self::Visible(CursorAnchor { row: anchor.row - history.len(), ..anchor }),
            None => Self::Lost(self.screen()),
        };
    }

    fn retire(&mut self, removed: RemovedRows) {
        if let Self::Retained { screen, anchor, row_id } = *self {
            *self = match removed.cursor(anchor) {
                Some(anchor) => Self::Retained { screen, anchor, row_id },
                None => Self::Lost(screen),
            };
        }
    }
}

#[derive(Clone, Copy)]
struct RemovedRows(usize);

impl RemovedRows {
    fn row(self, row: usize) -> Option<usize> { row.checked_sub(self.0) }

    fn cursor(self, cursor: CursorAnchor) -> Option<CursorAnchor> {
        Some(CursorAnchor { row: self.row(cursor.row)?, ..cursor })
    }

    fn cell(self, cell: CellAnchor) -> Option<CellAnchor> {
        Some(CellAnchor { row: self.row(cell.row)?, ..cell })
    }
}

struct Page {
    screen: VecDeque<Row>,
    cursor: CursorAnchor,
    columns: usize,
    rows: usize,
    projected_cursor: Option<CursorAnchor>,
}

const COLUMN_WORDS: usize = MAX_COLUMNS.div_ceil(64);
type TabStops = [u64; COLUMN_WORDS];
const DEFAULT_TABS: TabStops = {
    // Every eighth column after the first.
    let mut stops = [0x0101010101010101; COLUMN_WORDS];
    stops[0] &= !1;
    stops
};

#[derive(Clone, Copy)]
struct SavedCursor {
    position: SavedPosition,
    style: Style,
    origin: bool,
    auto_wrap: bool,
    charset: Charset,
}

impl Default for SavedCursor {
    fn default() -> Self {
        Self {
            position: SavedPosition::Unsaved,
            style: Style::default(),
            origin: false,
            auto_wrap: true,
            charset: Charset::default(),
        }
    }
}
struct PreparedOperation {
    valid: bool,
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
    page: ResizePage<reflow::Reflow>,
}

struct ResizeEstimate {
    rows: usize,
    required: u64,
    page: ResizePage<()>,
}

// Reflow storage is built only after the estimate fits the allowance.
enum ResizePage<R> {
    Unchanged,
    Alternate,
    HeightOnly(HeightPlacement),
    Reflow(R),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NormalResize {
    Unchanged,
    HeightOnly(HeightPlacement),
    Reflow,
}

impl NormalResize {
    fn between((old_columns, old_rows): (usize, usize), (columns, rows): (usize, usize),
        history: usize, screen: usize) -> Self
    {
        if columns != old_columns {
            Self::Reflow
        } else if rows != old_rows {
            Self::HeightOnly(HeightPlacement::new(history, screen, rows))
        } else {
            // An unfilled page does not pull in history without a resize.
            Self::Unchanged
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeightPlacement {
    visible: usize,
    archived: usize,
    into_history: usize,
    returned: usize,
}

impl HeightPlacement {
    fn new(history: usize, screen: usize, height: usize) -> Self {
        let total = history + screen;
        let visible = total.min(height);
        Self {
            visible,
            archived: total - visible,
            into_history: screen.saturating_sub(visible),
            returned: visible.saturating_sub(screen),
        }
    }

    fn moves_rows(self) -> bool { self.into_history != 0 || self.returned != 0 }
}
impl Default for PreparedOperation {
    fn default() -> Self {
        Self {
            valid: false,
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

#[derive(Default)]
struct MouseReporting {
    tracking: u32,
    sgr: bool,
    generation: i32,
}

impl MouseReporting {
    // A repeated setting invalidates the previous press just like a change.
    fn update(&mut self, tracking: u32, sgr: bool) {
        self.tracking = tracking;
        self.sgr = sgr;
        self.generation = self.generation.wrapping_add(1);
    }

    fn packed(&self) -> u32 {
        self.tracking | ((self.sgr as u32) << 31)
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
    // A row deletion must not erase the origin of the removed cells.
    // Allocate once per reflow, in original continuation order.
    reflow_starts: Vec<ReflowStart>,
    archived_during_operation: usize,
    screen: VecDeque<Row>,
    spares: Vec<Row>,
    cursor_row: usize,
    column: usize,
    wrap_pending: bool,
    // Keep retained positions outside the viewport until input replaces them.
    projected_cursor: Option<CursorAnchor>,
    style: Style,
    cluster: Vec<u32>,
    cluster_breaks: GraphemeState,
    layout_epoch: i64,
    cluster_location: ClusterLocation,
    cluster_column: usize,
    cluster_width: usize,
    cluster_style: Style,
    sources: [Source; 3],
    charsets: [Charset; 2],
    // The part owns the selected formats. Each source tracks split sequences and eligible bytes.
    part: Option<RecordingPart>,
    finished: bool,
    failed: bool,
    auto_wrap: bool,
    origin: bool,
    insert: bool,
    application_cursor: bool,
    application_keypad: bool,
    mouse: MouseReporting,
    margin_top: usize,
    margin_bottom: usize,
    tab_stops: TabStops,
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
    normal_reflowed: bool,
    alternate_clipped: bool,
    alternate_export_serial: u64,
    narrowest_alternate: u16,
    alternate_clip_serial: u64,
    terminal_log: TerminalLog,
    text_log: TextLog,
    terminal_previous_cr: bool,
    pub(crate) terminal_threshold: u64,
    terminal_pending_bound: u64,
    terminal_threshold_deferred: bool,
    terminal_threshold_checked: bool,
    retirement_capture: bool,
    terminal_retirement: Option<RetirementRemainder>,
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
    element_serial: u64,
    prepared: PreparedOperation,

}
fn row_ring_bytes(rows: &VecDeque<Row>) -> usize {
    // Reserve one extra slot per ring independently of allocator rounding.
    (rows.capacity() + 1) * size_of::<Row>()
}

impl Model {
    #[cfg(test)]
    pub fn new(columns: usize, rows: usize, retained: usize, ambiguous: usize) -> Self {
        Self::with_encoding(columns, rows, retained, ambiguous, None, false)
    }

    pub fn with_encoding(
        columns: usize, rows: usize, retained: usize, ambiguous: usize,
        encoding: Option<LegacyEncoding>, shift_kana: bool,
    ) -> Self {
        let mut screen = VecDeque::with_capacity(rows);
        screen.push_back(Row::new(next_row_id(), columns));
        let mut result = Self {
            id: screen[0].id,
            unicode: Unicode::new(),
            columns,
            screen_rows: rows,
            retained,
            ambiguous,
            decoder_workspace: encoding.map_or(0, LegacyEncoding::workspace_bytes),
            history: history::Scrollback::new(retained),
            reflow_starts: Vec::new(),
            archived_during_operation: 0,
            screen,
            spares: Vec::with_capacity(2),
            cursor_row: 0,
            column: 0,
            wrap_pending: false,
            projected_cursor: None,
            style: Style::default(),
            cluster: Vec::with_capacity(MAX_RETAINED_CLUSTER_SCALARS),
            cluster_breaks: GraphemeState::default(),
            layout_epoch: 0,
            cluster_location: ClusterLocation::None,
            cluster_column: 0,
            cluster_width: 0,
            cluster_style: Style::default(),
            charsets: [Charset::default(); 2],
            sources: [
                Source::remote(encoding, shift_kana),
                Source::remote(encoding, shift_kana),
                Source::local_echo(),
            ],
            part: None,
            finished: false,
            failed: false,
            auto_wrap: true,
            origin: false,
            insert: false,
            application_cursor: false,
            application_keypad: false,
            mouse: MouseReporting::default(),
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
            normal_reflowed: false,
            alternate_clipped: false,
            alternate_export_serial: 0,
            narrowest_alternate: u16::MAX,
            alternate_clip_serial: 0,
            terminal_log: TerminalLog::new(),
            text_log: TextLog::new(),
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
            element_serial: 0,
            prepared: PreparedOperation::default(),
        };
        LIVE_MODELS.fetch_add(1, Ordering::Relaxed);
        result.update_accounting();
        result
    }
    #[cfg(test)]
    fn owned(&self) -> u64 { self.storage().0 }

    fn storage(&self) -> (u64, u64) {
        let pages = [&self.parked, &self.alternate].into_iter().flatten();
        let mut cells = self.history.cell_capacity();
        let mut buffers = 0;
        for row in self.screen.iter().chain(&self.spares).chain(pages.clone().flat_map(|page| &page.screen)) {
            buffers += row.bytes();
            cells += row.cells.capacity() as u64;
        }
        let owned = (size_of::<Self>()
            + self.reflow_starts.capacity() * size_of::<ReflowStart>()
            + row_ring_bytes(&self.screen)
            + self.spares.capacity() * size_of::<Row>()
            + buffers
            + pages.map(|page| row_ring_bytes(&page.screen)).sum::<usize>()
            + self.cluster.capacity() * 4
            + self
                .sources
                .iter()
                .map(|s| &s.stream)
                .map(|s| s.parameters.capacity() + s.text_sequence.capacity() + s.decoded_sequence.as_ref().map_or(0, Vec::capacity))
                .sum::<usize>()
            + self.terminal_log.bytes.capacity()
            + self.text_log.bytes.capacity()
            + self.observations.capacity() * size_of::<ReceiveObservation>()
            + self.replies.capacity()
            + self.view_rows.capacity() * size_of::<RowView>()) as u64
            + self.decoder_workspace
            + self.history.owned_bytes(self.retained);
        (owned, cells)
    }

    fn update_accounting(&mut self) {
        self.invalidate_prepared();
        let (owned, cells) = self.storage();
        self.set_accounting(owned, cells * (CELL_QUOTA_BYTES - size_of::<CellView>()) as u64);
    }
    fn set_accounting(&mut self, owned: u64, cell_overhead: u64) {
        account(self.accounted, owned);
        self.accounted = owned;
        self.peak_owned = self.peak_owned.max(owned);
        self.quota = owned + cell_overhead;
    }
    pub fn stats(&mut self) -> Stats {
        Stats {
            feed_bytes: self.feed_bytes,
            feed_batches: self.feed_batches,
            snapshot_exports: self.snapshots,
            unsupported: self.unsupported,
            owned_bytes: self.accounted,
            peak_owned_bytes: self.peak_owned,
            rows: (self.history.len() + Row::displayed_rows(&self.screen)) as u64,
        }
    }
    pub fn effects(&self) -> Effects {
        Effects {
            text: self.text_log.bytes.as_ptr(),
            text_length: self.text_log.bytes.len() as u32,
            reserved0: (self.normal_reflowed as u32)
                | ((self.alternate_clipped as u32) << 1)
                | ((self.bracketed_paste as u32) << 4)
                | ((self.application_cursor as u32) << 5)
                | ((self.application_keypad as u32) << 6)
                | ((self.parked.is_some() as u32) << 7)
                | (self.bells << 8),
            terminal: self.terminal_log.bytes.as_ptr(),
            terminal_length: self.terminal_log.bytes.len() as u32,
            reply_length: self.replies.len() as u32,
            replies: self.replies.as_ptr(),
            mouse_tracking: self.mouse.packed(),
            mouse_generation: self.mouse.generation,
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
        if self.recording_text() { self.text_log.finish_text_prefix(); }
        for index in REMOTE_SOURCES {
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

    pub(super) const RECORD_TERMINAL: u32 = 1;
    pub(super) const RECORD_TEXT: u32 = 2;
    const RECORD_RAW: u32 = 8;

    pub(super) const RECORDING_FORMATS: u32 = Self::RECORD_TERMINAL | Self::RECORD_TEXT | Self::RECORD_RAW;

    fn recording_terminal(&self) -> bool {
        self.part.is_some_and(|part| part.formats & Self::RECORD_TERMINAL != 0)
    }

    fn recording_text(&self) -> bool {
        self.part.is_some_and(|part| part.formats & Self::RECORD_TEXT != 0)
    }

    fn check_operation_flags(flags: u32) -> Result<(), i32> {
        if flags & 0xf8 != 0 || flags >> 8 > MAX_REPLIES as u32 { return Err(1); }
        Ok(())
    }

    // Only Begin selects Text. Receive callers supply the current Terminal
    // bit and may request observations, but cannot change the part's formats.
    pub fn check_receive(&self, flags: u32) -> Result<u32, i32> {
        Self::check_operation_flags(flags)?;
        if flags & Self::RECORD_TEXT != 0 || (flags & Self::RECORD_TERMINAL != 0) != self.recording_terminal() {
            return Err(1);
        }
        Ok(self.part.filter(|part| part.formats & Self::RECORD_RAW != 0)
            .map_or(0, |part| part.owner))
    }

    pub fn begin_part(&mut self, formats: u32, owner: u32) -> Result<(), i32> {
        if self.finished || self.failed || self.part.is_some() {
            return Err(1);
        }
        self.part = Some(RecordingPart::new(formats, owner)?);
        self.terminal_log.reset_state();
        self.terminal_previous_cr = false;
        // Decoding and parsing continue between parts. Any open unit at
        // activation has a prefix outside this part.
        if self.recording_text() { self.interrupt_text_sequences(None, false); }
        self.update_accounting();
        Ok(())
    }

    fn check_part_end(&self, formats: u32, owner: u32) -> Result<Option<RecordingPart>, i32> {
        let requested = RecordingPart::new(formats, owner)?;
        match self.part {
            Some(active) if active != requested => Err(1),
            part => Ok(part),
        }
    }

    pub fn part_end_required(&self, formats: u32, owner: u32) -> Result<Option<u64>, i32> {
        self.check_part_end(formats, owner)?.map(|part| self.cutoff_required(part)).transpose()
    }

    fn cutoff_required(&self, part: RecordingPart) -> Result<u64, i32> {
        if part.formats == Self::RECORD_RAW { return Ok(0); }
        if self.failed { return Err(UNSUPPORTED); }
        let terminal = if self.recording_terminal() {
            self.terminal_log.peak_growth(TERMINAL_EFFECT_LIMIT)
        } else { 0 };
        let text = if self.recording_text() {
            self.text_log.cutoff_growth(&self.sources[..2])
        } else { 0 };
        Ok(self.quota + terminal + text)
    }

    pub fn end_part(&mut self, formats: u32, owner: u32, abort: bool) -> Result<bool, i32> {
        let Some(part) = self.check_part_end(formats, owner)? else { return Ok(false) };
        if abort || part.formats == Self::RECORD_RAW {
            self.clear_effects();
            self.text_log.reset_state();
        } else {
            if self.cutoff_required(part)? > self.limit { return Err(UNSUPPORTED); }
            self.start_call(part.formats & Self::RECORD_TERMINAL)?;
            if self.recording_text() { self.text_log.finish_text_prefix(); }
        }
        if self.recording_text() { self.interrupt_text_sequences(None, !abort); }
        if self.recording_terminal() && (!abort || self.parked.is_none()) {
            self.capture_terminal(!abort);
        }
        self.part = None;
        self.update_accounting();
        Ok(true)
    }

    pub fn prepare_resize(&self, columns: usize, rows: usize) -> Result<PreparedResize, i32> {
        let ResizeEstimate { rows, required, page } = self.resize_estimate(columns, rows);
        if required > self.limit {
            return Err(5);
        }
        let page = match page {
            ResizePage::Unchanged => ResizePage::Unchanged,
            ResizePage::Alternate => ResizePage::Alternate,
            ResizePage::HeightOnly(placement) => ResizePage::HeightOnly(placement),
            ResizePage::Reflow(()) => ResizePage::Reflow(reflow::normal(
                self, &self.screen, self.reflow_cluster(), columns,
            )?),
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
            ResizePage::HeightOnly(placement) => placement.moves_rows(),
            ResizePage::Reflow(reflow) => {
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
            ResizePage::Alternate => self.clip_alternate(self.columns, plan.columns, plan.rows)?,
            ResizePage::HeightOnly(placement) => self.resize_normal_height(plan.rows, placement),
            ResizePage::Reflow(reflow) => { self.apply_reflow(reflow, plan.columns, plan.rows); }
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
        self.resize_estimate(columns, rows).required
    }

    fn resize_estimate(&self, columns: usize, rows: usize) -> ResizeEstimate {
        let rows = rows.min(self.retained);
        let staged = self.quota + size_of::<crate::ResizePlan>() as u64;
        let resize = NormalResize::between((self.columns, self.screen_rows), (columns, rows),
            self.history.len(), Row::used_rows(&self.screen));
        let (required, page) = match resize {
            NormalResize::Unchanged => (staged, ResizePage::Unchanged),
            _ if self.parked.is_some() => {
                let clips = self.screen.iter().take(rows)
                    .filter_map(|row| row.alternate_clip_cells(self.columns, columns))
                    .map(|cells| ClipGlyphs::bytes(ClipGlyphs::runs(cells, self.alternate_export_serial).count()) as u64)
                    .sum::<u64>();
                (staged + clips, ResizePage::Alternate)
            }
            NormalResize::HeightOnly(placement) => {
                let can_capture = self.recording_terminal() && self.terminal_threshold != 0
                    && self.terminal_pending_bound > self.terminal_threshold
                    && (!self.terminal_threshold_deferred || placement.moves_rows());
                let effect = if can_capture { self.height_resize_terminal_growth() } else { 0 };
                let required = staged + self.normal_height_growth(&self.screen, placement) + effect;
                (required, ResizePage::HeightOnly(placement))
            }
            NormalResize::Reflow => {
                let delivery = if self.recording_terminal() && (self.history.terminal_pending().1 != 0
                    || self.screen.iter().any(|row| row.terminal_pending().1 != 0)) {
                    self.terminal_log.peak_growth(TERMINAL_EFFECT_LIMIT)
                } else { 0 };
                let required = self.reflow_required(&self.screen, columns) + size_of::<crate::ResizePlan>() as u64 + delivery;
                (required, ResizePage::Reflow(()))
            }
        };
        ResizeEstimate { rows, required, page }
    }

    fn height_resize_terminal_growth(&self) -> u64 {
        // A height change only moves existing rows. With no pending history,
        // all output comes from the original screen, including line separators.
        let limit = TERMINAL_EFFECT_LIMIT as u64;
        let bytes = if self.history.terminal_pending().1 == 0 {
            self.screen.iter().map(|row| 2 * (row.potential_units() + 2)).sum::<u64>().min(limit)
        } else { limit };
        self.terminal_log.peak_growth(bytes as usize)
    }

    fn normal_height_growth(&self, screen: &VecDeque<Row>, placement: HeightPlacement) -> u64 {
        let growth = |needed: usize, capacity: usize| {
            if needed > capacity {
                (needed + 1).next_power_of_two().max(capacity * 2) * size_of::<Row>()
            } else {
                0
            }
        };
        let transferred = screen.iter().take(placement.into_history);
        let index_growth = if self.history.index_is_current() {
            transferred
                .filter(|row| row.dirty())
                .map(Row::plain_growth_bound)
                .sum()
        } else {
            0
        };
        growth(screen.len() + placement.returned, screen.capacity()) as u64
            + reflow::height_background_growth(screen, placement)
            + growth(placement.archived, self.history.capacity()) as u64 + index_growth
    }

    fn resize_normal_height(&mut self, rows: usize, placement: HeightPlacement) {
        let cursor = self.reflow_cursor();
        let cluster = self.reflow_cluster();
        let saved_cursor = self.saved.normal.position.resolve(&self.history);
        let HeightPlacement { into_history, returned, visible, .. } = placement;
        // Keep the original page paint until the incoming rows are in place.
        self.screen.truncate(rows.max(Row::used_rows(&self.screen)));
        let index_is_current = self.history.index_is_current();
        // Reserve the final destination while its old buffer is still
        // charged. Intermediate growth can exceed the resize reservation.
        if into_history != 0 { Row::mark_history_tails(&mut self.screen); }
        self.screen.reserve(returned);
        self.history.reserve_rows(into_history);
        for _ in 0..returned {
            self.screen.push_front(self.history.pop_back().unwrap());
        }
        if placement.moves_rows() {
            reflow::retain_height_background(&mut self.screen, placement, self.columns);
        }
        for _ in 0..into_history {
            self.history.push(self.screen.pop_front().unwrap());
        }
        // Display-only rows that still fit stay at their page coordinates.
        if returned != 0 {
            self.screen.drain(visible..(visible + returned).min(self.screen.len()));
        }
        if index_is_current {
            self.history.index_rows(into_history);
        }
        self.screen_rows = rows;
        self.place_reflow_cursor(cursor, true);
        self.place_reflow_cluster(cluster);
        self.saved.normal.position.remap(saved_cursor, &self.history);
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

    fn cluster_screen_row(&self, id: i64) -> Option<usize> {
        if self.screen.get(self.cursor_row).is_some_and(|row| row.id == id) {
            Some(self.cursor_row)
        } else {
            self.screen.iter().position(|row| row.id == id)
        }
    }

    fn reflow_cluster(&self) -> Option<CellAnchor> {
        let row = match self.cluster_location {
            ClusterLocation::None => return None,
            ClusterLocation::Screen(id) => self.history.len() + self.cluster_screen_row(id)?,
            ClusterLocation::Retained(index) => index,
        };
        Some(CellAnchor { row, column: self.cluster_column })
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
        self.cluster_location = match cluster {
            None => ClusterLocation::None,
            Some(anchor) => {
                self.cluster_column = anchor.column;
                match anchor.row.checked_sub(self.history.len()) {
                    None => ClusterLocation::Retained(anchor.row),
                    Some(index) => self.screen.get(index)
                        .map_or(ClusterLocation::None, |row| ClusterLocation::Screen(row.id)),
                }
            }
        };
    }

    fn clear_cluster_and_projected_cursor(&mut self) {
        self.projected_cursor = None;
        self.cluster_location = ClusterLocation::None;
    }

    fn reflow_required(&self, screen: &VecDeque<Row>, columns: usize) -> u64 {
        let (mut content, mut copy) = (0, 0);
        for row in self.history.iter().chain(screen) {
            content += row.reflow_columns() + row.format_units();
            copy += row.bytes();
        }
        let fragments = (self.history.len() + screen.len() + 2 + content / (columns - 1))
            .min(self.retained + 1);
        self.quota
            + (copy as u64 * 6)
            + (fragments as u64 * (columns as u64 * 96 + 512
                + size_of::<RowColumns>() as u64 + size_of::<ReflowStart>() as u64))
            + 2 * 1024 * 1024
    }

    fn clear_effects(&mut self) {
        self.text_log.clear();
        self.terminal_log.clear();
        self.replies.clear();
        self.observations.clear();
        self.bells = 0;
        self.normal_reflowed = false;
        self.alternate_clipped = false;
    }

    fn apply_reflow(&mut self, mut planned: reflow::Reflow, columns: usize, rows: usize) {
        self.normal_reflowed = true;
        self.reflow_starts = planned.starts;
        let first = planned.rows.len().saturating_sub(rows);
        self.history.reflow_joins(&self.screen, &planned.rows);
        let mut screen = planned.rows.split_off(first);
        reflow::retain_page_background(&self.screen, &mut screen, columns, rows);
        self.screen = screen;
        self.history.replace(planned.rows);
        if planned.terminal.refused {
            self.terminal_log.refuse();
        } else if planned.terminal.has_capture() {
            self.terminal_log = planned.terminal;
            self.terminal_retirement = Some(RetirementRemainder::RetainedPrefix(self.history.len()));
        }
        self.columns = columns;
        self.screen_rows = rows;
        self.place_reflow_cursor(planned.cursor, planned.cursor_retained);
        self.place_reflow_cluster(planned.cluster);
        self.saved.normal.position.remap(planned.saved_cursor, &self.history);
    }

    fn clip_alternate(&mut self, old_columns: usize, columns: usize, rows: usize) -> Result<(), i32> {
        // An intact tab can regain at most the newly exposed columns.
        // Its ID slots were reserved on input, before resizing.
        let exposed = columns.saturating_sub(old_columns) * self.screen.len().min(rows);
        self.element_serial.checked_add(exposed as u64).ok_or(RESOURCE)?;
        // One receive may switch pages several times at the same width.
        self.alternate_clipped |= columns < old_columns;
        if columns < old_columns && columns <= usize::from(self.narrowest_alternate) {
            // All rows share this cut. A mark added at its column later
            // has a higher ID, even if there was no intervening export.
            self.narrowest_alternate = columns as u16;
            self.alternate_clip_serial = self.element_serial;
        }
        let truncated = self.screen.len() > rows;
        self.screen.truncate(rows);
        for (index, row) in self.screen.iter_mut().enumerate() {
            if old_columns == columns && !(truncated && index + 1 == rows && row.soft) { continue; }
            // Only a successor present in the previous export proves
            // that an earlier glyph was overwritten before this cut.
            let capture = row.alternate_clip_cells(old_columns, columns)
                .map(|cells| ClipGlyphs::capture(cells, self.alternate_export_serial));
            // The glyph may have appeared and disappeared between snapshots.
            // Only the narrowest cut can bound cells in the older snapshot.
            if row.clip_cells(columns, Style::default())
                && (row.split_cut == 0 || columns < usize::from(row.split_cut))
            {
                row.split_cut = columns as u16;
            }
            row.resize_alternate_tabs(columns, &mut self.element_serial);
            if let Some(formats) = &mut row.annotations {
                let first = formats.views.partition_point(|mark| mark.column_index() <= columns);
                formats.remove_formats(first..formats.views.len());
            }
            row.soft = false;
            row.wrapped_columns = 0;
            // An intact trailing tab no longer contributes display spaces
            // once the glyph it positioned has been clipped.
            if let Some(glyphs) = capture {
                row.clip_columns = columns as u16;
                row.clip_text_end = row.text_end().max(row.displayed_tab_extent()).min(columns) as u16;
                row.clip_glyphs = glyphs;
            }
            row.invalidate();
        }
        let cursor_clipped = self.cursor_row >= rows || self.column >= columns;
        if old_columns != columns || cursor_clipped {
            self.wrap_pending = false;
        }
        if let ClusterLocation::Screen(id) = self.cluster_location {
            let adjacent = self.cluster_column + self.cluster_width == self.column
                && self.screen.get(self.cursor_row).is_some_and(|row| row.id == id);
            if cursor_clipped || old_columns != columns && !adjacent
                || truncated && self.cluster_screen_row(id).is_none()
            {
                self.cluster_location = ClusterLocation::None;
            }
        }
        self.cursor_row = self.cursor_row.min(rows - 1);
        self.column = self.column.min(columns - 1);
        self.columns = columns;
        self.screen_rows = rows;
        Ok(())
    }
    fn decode(&mut self, source: &mut Source, payload: &[u8], flush: bool) -> Result<(), i32> {
        let recording = self.active_source < 2 && self.recording_text();
        if flush && recording {
            // An incomplete character and the unfinished control containing it
            // form one fragment. The display still processes its own EOF.
            Self::interrupt_text_source(source, &mut self.text_log, recording);
        }
        let Source { decoder, stream: source } = source;
        let Decoder { pending, codec } = decoder;
        let started = match codec {
            Codec::Utf8 { started } => started,
            #[cfg(windows)]
            Codec::Legacy(receiver) => return LegacyBatch::Live(receiver, pending, recording)
                .decode(payload, flush, source.parser.escape, |event, offset| {
                    match event {
                        Event::Character(unit) => self.apply_scalar(source, unit, &payload[..offset])?,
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
                }),
        };
        for (offset, &byte) in payload.iter().enumerate() {
            for unit in pending.utf8_byte(byte, recording) {
                let signature = suppress_initial_bom(started, unit.scalar());
                if signature {
                    // Earlier bytes may already have been submitted as fragments.
                    if recording && unit.bytes.skipped != 0 && !unit.bytes.eligible().is_empty() {
                        self.text_log.release_text_prefix();
                        self.text_log.hex_marker(b"FRG", &[unit.bytes.eligible()]);
                    }
                } else {
                    self.apply_scalar(source, unit, &payload[..offset])?;
                }
            }
        }
        if flush && pending.len != 0 {
            let bytes = std::mem::take(pending);
            self.apply_scalar(source, DecodedUnit { value: None, bytes }, &[])?;
        }
        Ok(())
    }

    #[cfg(windows)]
    fn apply_codec_operation(&mut self, source: &mut Stream, bytes: SourceBytes, interrupted: bool) -> Result<(), i32> {
        let raw = bytes.eligible();
        if !raw.is_empty() {
            self.text_log.release_text_prefix();
            if matches!(source.parser.escape, ParserState::StringEscape(_)) { source.separate_string_escape(&mut self.text_log); }
        }
        if source.parser.escape != ParserState::Ground {
            apply_codec_control(bytes, &mut source.parser.escape, Parameters::Live(&mut source.parameters));
            // This event interrupts the parser only. A JIS designation can still be in progress.
            if !raw.is_empty() { self.text_log.fragment(&source.text_sequence, &[]); }
            source.clear_text_sequence(source.parser.escape != ParserState::Ground);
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
        let (history_rows, screen_rows) = match self.terminal_retirement.take() {
            Some(RetirementRemainder::RetainedPrefix(end)) => {
                let end = end.max(threshold_end);
                (end.min(archived), 0..end.saturating_sub(archived))
            }
            Some(RetirementRemainder::BelowMargin { bottom, wrap_line, wrap_spacing, first_suffix_line }) => {
                if threshold_end > archived {
                    // Insert the newly selected write in content order. The
                    // old suffix keeps its pre-retirement line and spacing.
                    *self.terminal_log.spacing() = wrap_spacing;
                    self.terminal_log.collect_columns(&mut self.screen[bottom], wrap_line, TerminalCapture::SUBMIT, 0..usize::MAX);
                }
                first_line = first_suffix_line;
                (0, bottom + 1..self.screen.len())
            }
            None if threshold_end == 0 => return,
            None => (archived, 0..threshold_end - archived),
        };
        if self.terminal_threshold_deferred && !screen_rows.is_empty() {
            self.terminal_pending_bound = self.screen.iter().skip(screen_rows.end).map(|row| row.terminal_pending().0).sum();
            self.terminal_threshold_deferred = self.terminal_pending_bound > self.terminal_threshold;
        }
        let end_of_scope = if screen_rows.is_empty() { history_rows } else { archived + screen_rows.end };
        self.collect_terminal_rows(CaptureAction::Submit, history_rows, screen_rows, first_line);
        self.finish_capture(end_of_scope, false);
    }

    fn capture_terminal_rows(&mut self, action: CaptureAction, screen_rows: Range<usize>) {
        let end = self.history.len() + screen_rows.end;
        self.collect_terminal_rows(action, self.history.len(), screen_rows, None);
        self.finish_capture(end, matches!(action, CaptureAction::Retire));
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
        first_line: Option<i64>) {
        let alternate = self.parked.is_some();
        let capture = TerminalCapture { alternate, action };
        let retiring = matches!(action, CaptureAction::Retire);
        let spacing_continues = self.terminal_log.has_pending_spacing();
        if !alternate {
            let buffer = &mut self.terminal_log;
            self.history.edit_terminal_pending(history_rows, spacing_continues, |row, line| {
                buffer.collect_row(row, line, capture)
            });
        }
        if !screen_rows.is_empty() {
            // Insertions and margin scrolls can split a logical line between
            // snapshots. Use the current soft wraps, including the history edge.
            let first_line = first_line.unwrap_or_else(|| self.terminal_screen_line(screen_rows.start));
            if retiring && screen_rows.start != 0 && !alternate {
                // A margin can retire a middle fragment with other pending rows
                // still in history. Finish each selected interval in content order.
                self.collect_intact_tab_suffix(history_rows, retiring);
                self.terminal_log.finish_terminal_tab();
                let spacing = self.terminal_log.spacing();
                if spacing.line == Some(first_line) && self.screen.range(..screen_rows.start).all(|row| row.soft) {
                    for row in self.screen.range(..screen_rows.start) {
                        row.add_recording_gaps(spacing);
                    }
                }
                self.collect_tab_before_margin(self.history.len() + screen_rows.start, first_line);
            }
            let mut continuation = Some(first_line);
            for row in self.screen.range_mut(screen_rows) {
                let line = continuation.unwrap_or(row.id);
                self.terminal_log.collect_row(row, line, capture);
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

    fn collect_tab_fragment(&mut self, index: usize, tab: TabSpan, line: i64, retiring: bool) {
        let buffer = &mut self.terminal_log;
        let mut collect = |row: &mut Row| buffer.collect_columns(row, line,
            if retiring { TerminalCapture::RETIRE } else { TerminalCapture::SUBMIT },
            usize::from(tab.start)..usize::from(tab.end));
        let archived = self.history.len();
        if index < archived { self.history.edit(index, collect); }
        else { collect(&mut self.screen[index - archived]); }
    }

    fn finish_capture(&mut self, next: usize, retiring: bool) {
        self.collect_intact_tab_suffix(next, retiring);
        self.terminal_log.finish_terminal_tab();
        *self.terminal_log.spacing() = TerminalSpacing::default();
    }

    fn collect_intact_tab_suffix(&mut self, next: usize, retiring: bool) {
        if let Some((line, tab)) = self.terminal_log.pending_tab_suffix() {
            if let Some(end) = self.intact_tab_suffix_end(next, tab.origin, tab.columns) {
                for index in next..end {
                    self.collect_tab_fragment(index, self.normal_row(index).tabs[0], line, retiring);
                }
                // The post-scroll scope decision counts even the surviving cells
                // of a TAB already emitted by this retirement.
                self.retirement_capture |= retiring;
            }
        }
    }

    fn collect_tab_before_margin(&mut self, start: usize, line: i64) {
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
            self.collect_tab_fragment(index, *self.normal_row(index).tabs.last().unwrap(), line, true);
        }
    }

}

impl Model {

    fn before_terminal_displacement(&mut self, displaced: Range<usize>, archives_rows: bool, wrapping_margin: Option<usize>) {
        let has_unwritten = |row: &Row| row.cells.iter().any(|cell| cell.glyph_flags & CellView::UNWRITTEN != 0)
            || row.tabs.iter().any(|tab| tab.terminal_flags & CellView::UNWRITTEN != 0)
            || row.annotations.as_ref().map_or(false, |marks| marks.flags.iter().any(|flags| flags & UNWRITTEN_FORMAT != 0));
        if !displaced.clone().any(|i| has_unwritten(self.normal_row(i))) { return; }
        let archived = self.history.len();
        let has_outside = self.history.terminal_pending().1 != 0;
        if archives_rows && self.terminal_threshold != 0 {
            // Both scopes are prefixes of retained content. Consume only the
            // expiring prefix here. A gap or part of a TAB may reach into
            // either scope after the scroll, even across the history edge.
            let selected_end = if has_outside { archived.max(displaced.end) } else { archived + self.screen.len() };
            self.collect_terminal_rows(CaptureAction::Submit, displaced.end.min(archived), 0..displaced.end.saturating_sub(archived), None);
            self.collect_intact_tab_suffix(displaced.end, true);
            self.terminal_retirement = Some(RetirementRemainder::RetainedPrefix(selected_end - displaced.end));
            return;
        }
        if let Some(bottom) = wrapping_margin.filter(|_| !has_outside && self.terminal_threshold != 0) {
            // The glyph that caused this wrap will be written above the
            // unaffected rows below the margin. Serialize those rows last.
            let wrap_line = self.terminal_screen_line(bottom);
            let first_suffix_line = self.screen.get(bottom + 1).map(|row| if self.screen[bottom].soft { wrap_line } else { row.id });
            self.collect_terminal_rows(CaptureAction::Retire, archived, 0..bottom, None);
            let row = &mut self.screen[bottom];
            self.terminal_log.collect_columns(row, wrap_line, TerminalCapture::RETIRE, 0..usize::MAX);
            // Only the post-update selection can join the new glyph at the
            // wrap position. Keep the pre-scroll suffix's original boundary.
            let RowEnds { with_tabs: content_end, with_wrap, .. } = row.ends();
            let old_end = if row.soft { with_wrap } else { content_end };
            let new_end = content_end.max(self.column);
            let spacing = self.terminal_log.spacing();
            let wrap_spacing = TerminalSpacing { line: spacing.line, exposed: spacing.exposed,
                gap: spacing.gap.saturating_sub(old_end.saturating_sub(new_end)) + new_end.saturating_sub(old_end) };
            if !row.soft { *spacing = TerminalSpacing::default(); }
            self.collect_intact_tab_suffix(archived + bottom + 1, true);
            self.retirement_capture = true;
            self.terminal_retirement = Some(RetirementRemainder::BelowMargin { bottom, wrap_line, wrap_spacing, first_suffix_line });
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

    fn interrupt_text_sequences(&mut self, keep: Option<usize>, submit: bool) {
        if submit && keep.is_some() && self.sources[..2].iter().enumerate().any(|(i, source)| {
            keep != Some(i) && (!source.stream.text_sequence.is_empty() || !source.decoder.pending.eligible().is_empty())
        }) {
            self.text_log.release_text_prefix();
        }
        for (index, source) in self.sources[..2].iter_mut().enumerate() {
            if keep == Some(index) { continue; }
            Self::interrupt_text_source(source, &mut self.text_log, submit);
        }
    }

    fn interrupt_text_source(source: &mut Source, log: &mut TextLog, submit: bool) {
        if submit {
            source.visit_text_fragments(|first, second| log.fragment(first, second));
        }
        source.stream.clear_text_sequence(source.stream.parser.escape != ParserState::Ground);
        source.decoder.pending.skip_recorded();
    }

    fn clear_terminal_retirement_flags(&mut self) {
        if self.retirement_capture {
            let clear = |row: &mut Row| {
                for cell in &mut row.cells { cell.glyph_flags &= !CellView::RETIREMENT_CAPTURE; }
                for tab in &mut row.tabs { tab.terminal_flags &= !CellView::RETIREMENT_CAPTURE; }
                if let Some(marks) = &mut row.annotations {
                    for flags in &mut marks.flags { *flags &= !RETIRING_FORMAT; }
                }
            };
            self.history.edit_terminal_pending(self.history.len(), false, |row, _| clear(row));
            self.screen.iter_mut().for_each(clear);
            self.retirement_capture = false;
        }
    }

    fn record_received_unit(&mut self, source: &mut Stream, unit: &Unit, decoded: &DecodedUnit,
        prior_escape: ParserState, graphic: &[u16]) -> Result<(), i32>
    {
        use ParserState::{Csi, Escape, Ground, Intermediate, String, StringEscape};
        let c = decoded.scalar();
        let prior_escape = if matches!(prior_escape, StringEscape(_)) && !matches!(unit, Unit::StringEnd(..)) {
            source.separate_string_escape(&mut self.text_log);
            Escape
        } else { prior_escape };
        if decoded.value.is_none() || decoded.bytes.skipped != 0 {
            self.text_log.release_text_prefix();
            let suffix = decoded.bytes.eligible();
            if matches!(source.parser.escape, String(_)) && decoded.value.is_some() {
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
        let in_string = matches!(prior_escape, String(_) | StringEscape(_));
        let interrupted = prior_escape != Ground && (matches!(unit, Unit::Cancel | Unit::InterruptedGraphic)
            || !in_string && is_control(c));
        if interrupted {
            if !source.text_sequence.is_empty() {
                self.text_log.hex_marker(b"FRG", &[&source.text_sequence]);
            }
            source.clear_text_sequence(source.parser.escape != Ground && c != 27);
        }
        let sequence_byte = in_sequence && (!interrupted || c == 27);
        if sequence_byte {
            source.text_sequence.extend_from_slice(decoded.bytes.eligible());
            if let (Some(sequence), false) = (&mut source.decoded_sequence, source.text_sequence_split) {
                let mut bytes = [0; 4];
                sequence.extend_from_slice(char::from_u32(c).unwrap().encode_utf8(&mut bytes).as_bytes());
            }
        }
        if !matches!(unit, Unit::Graphic) || (0x80..=0x9f).contains(&c) {
            self.text_log.release_text_prefix();
        }
        match unit {
            _ if sequence_byte && source.text_sequence_split => {
                if source.parser.escape == Ground && !source.text_sequence.is_empty() {
                    self.text_log.hex_marker(b"FRG", &[&source.text_sequence]);
                }
            }
            _ if (!in_string || interrupted) && (0x80..=0x9f).contains(&c) => {
                self.text_log.hex_marker(b"CTL", &[decoded.bytes.eligible()]);
            }
            Unit::InterruptedGraphic | Unit::Graphic => self.text_log.ordinary_text(graphic),
            Unit::StringEnd(family, end) => {
                let sequence = source.decoded_sequence.as_ref().unwrap_or(&source.text_sequence);
                self.text_log.string_marker(sequence, *family, *end);
            }
            Unit::Escape(_) | Unit::Modes(_, _, None) if prior_escape != Csi => {
                self.text_log.escape_marker(&source.text_sequence)?;
            }
            Unit::Ignored if sequence_byte && source.parser.escape == Ground && matches!(prior_escape, Escape | Intermediate) => {
                self.text_log.hex_marker(b"UNK", &[&source.text_sequence]);
            }
            _ if (!in_string || interrupted) && (c < 32 && c != 27 || c == 127) => {
                self.text_log.single_control(c);
            }
            Unit::Csi(_, marker) | Unit::Modes(_, _, Some(marker)) => {
                self.text_log.csi_marker(marker, &source.parameters, c as u8);
            }
            _ => {}
        }
        if source.parser.escape == Ground { source.clear_text_sequence(false); }
        Ok(())
    }

    fn current_charset(&mut self) -> &mut Charset {
        &mut self.charsets[charset_slot(self.active_source)]
    }

    fn apply_scalar(&mut self, source: &mut Stream, decoded: DecodedUnit, preceding: &[u8]) -> Result<(), i32> {
        let c = decoded.scalar();
        if is_control(c) {
            source.previous.interrupt();
        }
        let prior_escape = source.parser.escape;
        let unit = interpret_scalar(
            c,
            &mut source.parser,
            Parameters::Live(&mut source.parameters),
            self.style,
        )?;
        if self.observe && self.active_source < 2 {
            // ESC may have cancelled a control string. Only the parser knows
            // whether this delimiter executed or belonged to the payload.
            let visible = prior_escape == ParserState::Ground
                || matches!(unit, Unit::Control) && matches!(c, 9 | 10 | 13);
            self.observations.push(ReceiveObservation {
                scalar: c,
                flags: self.active_source as u32 | ((visible as u32) << 1),
            });
        }
        // Resolve graphics once, while the current source still owns the
        // pre-edit character set. Macro observations use the decoded scalar.
        let mut text = [0; 2];
        let resolved = if matches!(unit, Unit::Graphic | Unit::InterruptedGraphic) {
            let scalar = if matches!(unit, Unit::Graphic) { self.current_charset().graphic(c) } else { c };
            ResolvedScalar::encode(scalar, &mut text, #[cfg(test)] { self.active_source < 2 && decoded.value.is_some() })
        } else {
            ResolvedScalar { scalar: c, units: &[] }
        };
        if self.active_source < 2 && self.recording_text() {
            self.record_received_unit(source, &unit, &decoded, prior_escape, resolved.units)?;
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
                !self.row_before_cursor().is_some_and(|row| row.soft)
                    || matches!(unit, Unit::Csi(Csi::Edit(Edit::ShiftCells { .. }), _))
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

    fn apply_display_unit(&mut self, source: &mut Stream, unit: Unit,
        resolved: ResolvedScalar<'_>, previous_cr: bool) -> Result<(), i32>
    {
        match unit {
            Unit::Ignored | Unit::StringEnd(..) | Unit::Cancel | Unit::InterruptedGraphic => {
                return Ok(());
            }
            Unit::Bell => {
                self.bells += 1;
                return Ok(());
            }
            Unit::Escape(command) => return self.escape(command),
            Unit::Modes(modes, set, _) => return self.apply_modes(modes, set),
            Unit::Csi(Csi::Repeat(count), _) => {
                return source.previous.repeat(count, |graphic| {
                    self.print(source, graphic)?;
                    self.clear_terminal_retirement_flags();
                    Ok(())
                });
            }
            Unit::Csi(command, _) => {
                return self.csi(command);
            }
            Unit::Control => {}
            Unit::Graphic => return self.print(source, resolved),
        }
        let c = resolved.scalar;
        if matches!(c, 8 | 9 | 13) {
            self.clear_cluster_and_projected_cursor();
            self.wrap_pending = false;
        }
        match c {
            13 => self.column = 0,
            8 => self.column = self.column.saturating_sub(1),
            9 => {
                let next = next_tab_stop(self.column, self.columns, &self.tab_stops);
                if next == self.column { return Ok(()); }
                self.ensure_cursor();
                let recording = self.recording_terminal() && self.parked.is_none();
                let origin = self.allocate_elements(next - self.column)?;
                let wrote_tab = self.screen[self.cursor_row].add_tab(self.column, next, recording, origin, self.parked.is_some());
                if wrote_tab {
                    self.restore_projected_prefix();
                    self.mark_preceding_gap_interior();
                }
                if recording && wrote_tab { self.check_terminal_threshold(next - self.column); }
                self.column = next;
            }
            10 | 11 | 12 => {
                if c == 10 && self.recording_terminal() && self.parked.is_none() {
                    self.capture_terminal(true);
                    self.terminal_log.line_feed(previous_cr);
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
    fn format_placement(&self, column: usize) -> FormatPlacement {
        let row = &self.screen[self.cursor_row];
        if self.wrap_pending || column != 0 && row.soft && column == usize::from(row.wrapped_columns) {
            return FormatPlacement::Preceding;
        }
        if column != 0 { return FormatPlacement::Positioned; }
        self.format_at_row_start(FormatOrigin::Received)
    }

    fn row_before_cursor(&self) -> Option<&Row> {
        match self.cursor_row {
            0 if self.parked.is_some() => None,
            0 => self.history.back(),
            index => self.screen.get(index - 1),
        }
    }

    fn format_at_row_start(&self, origin: FormatOrigin) -> FormatPlacement {
        let preserves_gap = self.row_before_cursor().is_some_and(|row| row.anchors_following_format(origin, self.columns));
        if self.screen[self.cursor_row].erased_wrap() || preserves_gap {
            FormatPlacement::Positioned
        } else {
            FormatPlacement::RowStart
        }
    }

    // IDs are local to a terminal. A tab reserves one per original column
    // so its fragments keep their identities when split or shifted.
    fn allocate_elements(&mut self, count: usize) -> Result<u64, i32> {
        let previous = self.element_serial;
        self.element_serial = previous.checked_add(count as u64).ok_or(RESOURCE)?;
        Ok(previous + 1)
    }

    fn print(&mut self, source: &mut Stream, graphic: ResolvedScalar<'_>) -> Result<(), i32> {
        source.previous.push(&self.unicode, graphic);
        let c = graphic.scalar;
        if c == 0xfeff {
            self.clear_cluster_and_projected_cursor();
            self.ensure_cursor();
            let recording = self.recording_terminal() && self.parked.is_none();
            let column = self.column + self.wrap_pending as usize;
            let placement = self.format_placement(column);
            let element_id = self.allocate_elements(1)?;
            let row = &mut self.screen[self.cursor_row];
            let first_item = !row.has_history_content();
            row.receive_format(column, self.content_stamp, placement, recording, element_id)?;
            if first_item { self.mark_preceding_gap_interior(); }
            self.restore_projected_prefix();
            if recording { self.check_terminal_threshold(0); }
            return Ok(());
        }
        if self.cluster_location == ClusterLocation::None {
            self.cluster_breaks = GraphemeState::default();
        }
        if !self.cluster_breaks.push(&self.unicode, c) {
            if self.cluster.len() == MAX_RETAINED_CLUSTER_SCALARS {
                return Ok(());
            }
            self.cluster.push(c);
            let mut buffer = [0; MAX_RETAINED_CLUSTER_UNITS];
            return match self.cluster_location {
                ClusterLocation::None => Err(RESOURCE),
                ClusterLocation::Screen(id) => {
                    self.projected_cursor = None;
                    let index = self.cluster_screen_row(id).ok_or(RESOURCE)?;
                    let glyph = self.prepare_cluster_extension(&self.screen[index], graphic.units, &mut buffer);
                    self.extend_screen_cluster(index, &glyph)
                }
                ClusterLocation::Retained(row) => {
                    let anchor = CellAnchor { row, column: self.cluster_column };
                    let glyph = self.prepare_cluster_extension(&self.history[row], graphic.units, &mut buffer);
                    self.extend_archived_cluster(anchor, &glyph)
                }
            };
        }
        self.clear_cluster_and_projected_cursor();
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
        self.cluster_location = ClusterLocation::Screen(self.screen[self.cursor_row].id);
        self.cluster_column = self.column;
        self.cluster_width = width;
        self.cluster_style = self.style;
        let revision = self.screen[self.cursor_row].content_revision;

        if self.insert {
            self.shift_cursor_cells(width, true);
        }
        let first_item = !self.screen[self.cursor_row].has_history_content();
        let glyph_id = self.allocate_elements(1)?;
        self.screen[self.cursor_row].write_received(self.column, &GlyphWrite {
            text: graphic.units, width, style: self.style, revision: self.content_stamp, glyph_id,
        })?;
        if self.recording_terminal() && self.parked.is_none() {
            self.screen[self.cursor_row].cells[self.column].glyph_flags |= CellView::UNWRITTEN;
        }

        if first_item { self.mark_preceding_gap_interior(); }
        self.restore_interior_wraps(self.screen[self.cursor_row].content_revision != revision);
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

    fn restore_projected_prefix(&mut self) {
        // A new tab or mark can occupy padding once reserved for a different
        // mark. Its addressed gap can begin several fragments earlier.
        if self.screen[self.cursor_row].state & PROJECTED_ERASE != 0 {
            self.restore_preceding_wraps(self.history.len() + self.cursor_row);
        }
    }

    fn restore_preceding_wraps(&mut self, current: usize) {
        if self.parked.is_none() {
            let first = if self.history.has_erased_wraps() { 0 } else { self.history.len() };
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
    }

    fn can_restore_preceding_wrap(&self) -> bool {
        self.cursor_row > 0 || self.parked.is_none() && self.history.has_erased_wraps()
    }

    fn restore_interior_wraps(&mut self, changed: bool) {
        if !changed || !self.can_restore_preceding_wrap() { return; }
        self.restore_preceding_wraps(self.history.len() + self.cursor_row);
        // Every newly received continuation item owns the preceding projection,
        // even if another item already promoted it. Erasing that other item
        // must not release the columns still needed by this one.
        if self.screen[self.cursor_row].preserves_preceding_columns()
            && !self.screen[self.cursor_row].cells.first().map_or(false, |cell|
                cell.width > 0 && self.screen[self.cursor_row].text(*cell) == [32])
            && self.row_before_cursor().is_some_and(|row| row.soft && row.promoted_wrap_padding()) {
            self.screen[self.cursor_row].set_wrap_anchor(self.cluster_column, true);
        }
    }

    fn prepare_cluster_extension<'a>(&self, row: &Row, suffix: &[u16], buffer: &'a mut [u16]) -> GlyphWrite<'a> {
        // An identical redraw can retain the existing cell, even across
        // a wrap. Take both its spelling and its ID before moving it.
        let cell = row.cells[self.cluster_column];
        let prefix = row.text(cell);
        let text = &mut buffer[..prefix.len() + suffix.len()];
        text[..prefix.len()].copy_from_slice(prefix);
        text[prefix.len()..].copy_from_slice(suffix);
        GlyphWrite {
            text,
            width: self.unicode.width(&self.cluster, self.ambiguous),
            style: self.cluster_style,
            revision: self.content_stamp,
            glyph_id: cell.glyph_id,
        }
    }

    fn extend_screen_cluster(&mut self, index: usize, glyph: &GlyphWrite<'_>) -> Result<(), i32> {
        // Reflow can map the cursor after an occupied cell into the following row.
        // Resizing the open grapheme still starts at its own row and column.
        self.cursor_row = index;
        self.column = self.cluster_column;
        let width = glyph.width;
        let covered_input_space = self.screen[index].wide_tail_covers_input_space(self.cluster_column);
        self.screen[index].invalidate();
        self.screen[index].clear_cells(
            self.cluster_column,
            self.cluster_column + self.cluster_width,
            self.content_stamp,
            Style::default(),
        );
        let crosses_margin = self.cluster_column + width > self.columns;
        if crosses_margin {
            if self.auto_wrap {
                self.advance(true);
                self.cluster_location = ClusterLocation::Screen(self.screen[self.cursor_row].id);
                self.cluster_column = 0;
            } else {
                self.cluster_column = self.columns - width;
            }
        }
        let anchor = CellAnchor { row: self.history.len() + self.cursor_row, column: self.cluster_column };
        let wraps = crosses_margin && self.auto_wrap;
        self.write_extended_cluster(anchor, !crosses_margin && covered_input_space, glyph)?;
        if wraps {
            self.mark_preceding_gap_interior();
            self.restore_interior_wraps(true);
        }
        self.after_cluster();
        Ok(())
    }

    fn extend_archived_cluster(&mut self, mut anchor: CellAnchor, glyph: &GlyphWrite<'_>) -> Result<(), i32> {
        let width = glyph.width;
        let wrap = self.auto_wrap && anchor.column + width > self.columns;
        let covered_input_space = self.history[anchor.row].wide_tail_covers_input_space(anchor.column);
        let previous_end = anchor.column + self.cluster_width;
        let stamp = self.content_stamp;
        self.history.edit_content(anchor.row, |row| {
            row.invalidate();
            row.clear_cells(anchor.column, previous_end, stamp, Style::default());
        });
        if wrap {
            let transition = self.wrap_row(anchor.row, anchor.column, true, false);
            anchor.row += 1;
            anchor.column = 0;
            self.apply_row_advance(anchor.row, transition);
        } else {
            anchor.column = anchor.column.min(self.columns - width);
        }
        self.write_extended_cluster(anchor, !wrap && covered_input_space, glyph)?;
        self.place_reflow_cluster(Some(anchor));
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

    fn write_extended_cluster(
        &mut self, anchor: CellAnchor, covered_input_space: bool, glyph: &GlyphWrite<'_>,
    ) -> Result<(), i32> {
        let width = glyph.width;
        self.cluster_width = width;
        let record_terminal = self.recording_terminal() && self.parked.is_none();
        self.edit_retained_row(anchor.row, |row| -> Result<(), i32> {
            // Extending a grapheme preserves the slot consumed by its base.
            // A later independent write obtains ownership from the current tabs.
            let replaced_tab_slot = row.cells.get(anchor.column).map_or(false, |cell| cell.blank.replaced_tab_slot());
            row.write_received(anchor.column, glyph)?;
            if record_terminal { row.cells[anchor.column].glyph_flags |= CellView::UNWRITTEN; }
            if replaced_tab_slot { row.cells[anchor.column].blank.remember_replaced_tab_slot(); }
            if width == 2 && covered_input_space {
                row.cells[anchor.column + 1].origin = CellOrigin::CoveredSpace;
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
            row.id = id;
            row.logical = LogicalPosition::start(id);
            row.reflow_start = None;
            row.boundary_edited = false;
            row
        } else {
            Row::new(id, self.columns)
        }
    }
    fn ensure_cursor(&mut self) {
        if self.screen.get(self.cursor_row).is_some_and(Row::used) { return; }
        self.use_rows_through(self.cursor_row);
        self.retire();
    }

    // Editing an unused part of the page can change its paint without
    // producing a line of text or displacing a row of retained history.
    fn ensure_page_rows(&mut self, count: usize) {
        while self.screen.len() < count {
            let row = self.new_row().into_display_only();
            self.screen.push_back(row);
        }
    }

    fn use_rows_through(&mut self, index: usize) {
        for row in self.screen.iter_mut().take(index + 1).rev() {
            if row.used() { break; }
            row.mark_used();
        }
        while self.screen.len() <= index {
            let row = self.new_row();
            self.screen.push_back(row);
        }
    }
    fn advance(&mut self, soft: bool) {
        self.ensure_cursor();
        let scroll = self.cursor_row == self.margin_bottom;
        let at_edge = self.cursor_row + 1 == self.screen_rows;
        if soft && !scroll && at_edge {
            // The write resumes at column zero of the same physical row.
            // Keep its recorded text and boundary attached to that row.
            return;
        }
        let shift = if soft { RowShift::Wrap } else { RowShift::Scroll };
        if soft && scroll && self.parked.is_none() && self.recording_terminal()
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
        let cut = !soft && self.screen[self.cursor_row].soft;
        let transition = if soft {
            self.wrap_row(self.history.len() + self.cursor_row, self.column, !self.wrap_pending, scroll)
        } else {
            self.hard_break_before(self.cursor_row + 1)
        };
        if soft && empty_fragment { self.mark_preceding_gap_interior(); }
        else if cut {
            // The following fragment becomes a separate line again. Its
            // former range must not revive even if the glyphs are identical.
            Row::stamp_following_item(&mut self.screen, self.cursor_row + 1, self.content_stamp);
            self.update_history_tails(self.cursor_row..self.cursor_row);
        }
        if scroll {
            self.scroll_region(self.margin_top, self.margin_bottom, 1, false, shift);
            transition.apply(&mut self.screen[self.cursor_row]);
        } else {
            if !at_edge {
                self.cursor_row += 1;
                self.ensure_cursor();
            }
            self.apply_row_advance(self.history.len() + self.cursor_row, transition);
        }
    }

    // Widening a glyph can wrap from scrollback onto another retained row.
    // Scrolling or appending a new row has no existing line head to join.
    fn wrap_row(&mut self, index: usize, column: usize, wide: bool, scroll: bool) -> RowAdvance {
        let stamp = self.content_stamp;
        let (was_soft, transition) = self.edit_retained_row(index, |row| {
            (row.soft, row.wrap(column, stamp, wide))
        });
        if !was_soft && !scroll && index + 1 < self.history.len() + self.screen.len() {
            let normal = self.parked.is_none();
            let joined = self.edit_retained_row(index + 1, |next| {
                // A later LF or alternate-page resize can restore a hard
                // break between these same two rows before the next snapshot.
                next.join_revision = stamp;
                if normal { next.boundary_edited = true; }
                next.id
            });
            if normal { self.history.record_join(joined); }
        }
        transition
    }

    fn apply_row_advance(&mut self, index: usize, transition: RowAdvance) {
        self.edit_retained_row(index, |row| transition.apply(row));
    }

    // Keep the incoming boundary on the row that survives the cut, even
    // when a scroll moves that row before the next snapshot.
    fn hard_break_before(&mut self, next: usize) -> RowAdvance {
        let stamp = self.content_stamp;
        let (cut, transition) = self.edit_retained_row(self.history.len() + next - 1, |row| {
            (row.soft, row.hard_break(stamp))
        });
        if cut && self.parked.is_none() {
            if let Some(row) = self.screen.get_mut(next) { row.boundary_edited = true; }
        }
        transition
    }

    fn scroll_region(&mut self, top: usize, bottom: usize, count: usize, down: bool, shift: RowShift) {
        let normal = self.parked.is_none();
        let archives_rows = normal && shift.archives(top, bottom, self.screen_rows, down);
        if matches!(self.cluster_location, ClusterLocation::Screen(_)) {
            self.cluster_location = ClusterLocation::None;
        }
        self.use_rows_through(bottom);
        let count = count.min(bottom - top + 1);
        let removed = displaced_rows(top, bottom, count, down);
        if normal && (shift == RowShift::Scroll || archives_rows) && self.recording_terminal() {
            let archived = self.history.len();
            let displaced = if archives_rows {
                0..(archived + Row::used_rows(&self.screen) + count).saturating_sub(self.retained)
            } else {
                archived + removed.start..archived + removed.end
            };
            self.before_terminal_displacement(displaced, archives_rows, None);
        }
        // A removed block may end in a wrap. Check the surviving fragment
        // against its new predecessor after the shift.
        let incoming_wrap = normal && !archives_rows && self.screen[removed.end - 1].soft;
        if !archives_rows {
            let edges = RowShiftEdges::before_shift(top, bottom, removed, down, shift, |row| self.screen[row].soft);
            if edges.cut_above && (top != 0 || normal && !self.history.is_empty()) {
                self.hard_break_before(top);
                if top == 0 {
                    let preceding = self.history.len() - 1;
                    if !self.history[preceding].has_history_content() {
                        let follows = self.history[preceding].history_start();
                        self.history.update_tail(preceding, follows, self.content_stamp);
                    }
                }
            }
            if let Some(row) = edges.cut_inside { self.hard_break_before(row + 1); }
        }
        for _ in 0..count {
            let old = self.screen.remove(if down { bottom } else { top }).unwrap();
            if archives_rows {
                self.history.push(old);
                self.archived_during_operation += 1;
            } else if let Some(index) = old.reflow_start {
                self.reflow_starts[index.get() - 1].removed = true;
            }
            let mut row = self.new_row();
            // A scroll exposes fresh space without an explicit page erase.
            row.erase_glyphs(GlyphErase {
                columns: 0..self.columns, style: self.style.erase(), revision: self.content_stamp, tab_glyph: None,
            }, 0..0);
            self.screen.insert(if down { top } else { bottom }, row);
            self.retire();
        }
        if !archives_rows {
            if incoming_wrap {
                let next = if down { bottom + 1 } else { top };
                let preceding = self.history.len() + next;
                if next < self.screen.len() && preceding > 0 && !self.normal_row(preceding - 1).soft {
                    self.screen[next].boundary_edited = true;
                }
            }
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
        self.clear_cluster_and_projected_cursor();
        self.advance(false);
        if left {
            self.column = 0;
        }
        self.wrap_pending = false;
    }

    fn adjust_retained_positions(&mut self, removed: RemovedRows) {
        self.projected_cursor = self.projected_cursor.and_then(|cursor| removed.cursor(cursor));
        if let ClusterLocation::Retained(index) = self.cluster_location {
            self.cluster_location = removed.row(index).map_or(ClusterLocation::None, ClusterLocation::Retained);
        }
        self.saved.normal.position.retire(removed);
    }

    fn retire(&mut self) {
        if self.parked.is_some() {
            return;
        }
        while self.history.len() + Row::used_rows(&self.screen) > self.retained {
            if self.history.is_empty() {
                break;
            }
            let old = self.history.pop_front(self.screen.front_mut()).unwrap();
            self.adjust_retained_positions(RemovedRows(1));
            if self.spares.len() < 2 {
                self.spares.push(old.into_spare());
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

    fn capture_position(&self) -> SavedPosition {
        let mut saved = SavedPosition::Visible(self.screen_cursor());
        if self.parked.is_none() {
            saved.remap(Some(self.reflow_cursor()), &self.history);
        }
        saved
    }

    fn restore_position(&mut self, saved: SavedPosition) {
        self.clear_cluster_and_projected_cursor();
        let screen = saved.screen();
        if self.parked.is_none() {
            let resolved = saved.resolve(&self.history);
            let cursor = resolved.unwrap_or(CursorAnchor { row: self.history.len() + screen.row, ..screen });
            self.place_reflow_cursor(cursor, resolved.is_some());
        } else {
            self.cursor_row = screen.row.min(self.screen_rows - 1);
            self.column = screen.column.min(self.columns - 1);
            self.wrap_pending = screen.after_cell() && self.column == self.columns - 1;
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
        self.layout_epoch = self.layout_epoch.wrapping_add(1);
    }

    fn reset(&mut self, hard: bool) {
        self.clear_cluster_and_projected_cursor();
        self.invalidate_layout();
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
            self.mouse.update(0, false);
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
                self.clear_cluster_and_projected_cursor();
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

    fn csi(&mut self, command: Csi) -> Result<(), i32> {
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
        } else if let Csi::Rendition(style) = command {
            self.style = style;
        } else if matches!(command, Csi::Reset) {
            self.reset(false);
        } else if let Csi::Edit(edit) = command {
            self.apply_edit(edit);
        }
        Ok(())
    }
    fn apply_edit(&mut self, edit: Edit) {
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
                self.clear_cluster_and_projected_cursor();
                self.ensure_page_rows(self.cursor_row + 1);
                let (start, end) = range.bounds(self.column, self.columns);
                self.erase_cursor_row(start, end);
                return;
            }
            Edit::EraseScreen(range) => {
                let (first, last) = range.bounds(self.cursor_row, self.screen_rows);
                let style = self.style.erase();
                self.ensure_page_rows(last);
                for index in first..last {
                    let (start, end) = if index == self.cursor_row {
                        range.bounds(self.column, self.columns)
                    } else {
                        (0, self.columns)
                    };
                    let row = &mut self.screen[index];
                    row.erase_page_columns(start..end, self.columns, style, self.content_stamp,
                        range != EraseRange::Before);
                }
                self.update_history_tails(first..last);
            }
            Edit::ClearScrollback => {
                if self.parked.is_none() {
                    self.adjust_retained_positions(RemovedRows(self.history.len()));
                    self.history.clear(self.screen.front_mut());
                }
                return;
            }
            Edit::EraseCells(count) => {
                self.ensure_page_rows(self.cursor_row + 1);
                let end = self.column + count.min(self.columns - self.column);
                self.erase_cursor_row(self.column, end);
            }
            Edit::ShiftCells { count, insert } => {
                self.ensure_page_rows(self.cursor_row + 1);
                let row = &self.screen[self.cursor_row];
                let wrap_extent = row.wrapped_columns.max(row.recorded_wrap_padding.end);
                let shifts_promoted_gap = row.soft && row.promoted_wrap_padding() && self.column < row.text_end()
                    && (row.recorded_wrap_padding.contains(&(self.column as u16))
                        || self.column < usize::from(row.recorded_wrap_padding.start));
                let moves_content = self.column < row.text_end() || row.has_graphic_or_tab_in(self.column..self.columns)
                    || !row.format_range(self.column..self.columns).is_empty();
                let shifts_tab = row.soft && row.promoted_wrap_padding()
                    && self.column < row.tab_extent() && wrap_extent as usize == self.columns;
                self.shift_cursor_cells(count.min(self.columns - self.column), insert);
                if shifts_promoted_gap || shifts_tab {
                    let row = &mut self.screen[self.cursor_row];
                    row.wrapped_columns = wrap_extent;
                    let live = row.recording_end(false) as u16;
                    // The mark precedes the cell at its column. Preserve that
                    // slot when moving the omitted suffix behind the live body.
                    let edge_mark = row.format_views().last().map_or(false, |mark| mark.column == u32::from(live));
                    let omitted = live + u16::from(shifts_promoted_gap && edge_mark && live < wrap_extent);
                    row.recorded_wrap_padding = omitted..wrap_extent;
                    row.set_promoted_wrap_padding(false);
                }
                if !insert && moves_content {
                    self.restore_promoted_wrap_padding(WrapContinuation::from_row(self.screen.get(self.cursor_row + 1)));
                }
                self.update_history_tails(self.cursor_row..self.cursor_row + 1);
            }
            Edit::ShiftRows { count, shift, down } => {
                let top = if shift == RowShift::LineEdit { self.cursor_row } else { self.margin_top };
                if !(self.margin_top..=self.margin_bottom).contains(&top) {
                    return;
                }
                self.scroll_region(top, self.margin_bottom, count, down, shift);
            }
            Edit::Margins { top, bottom } => {
                let Some(bottom) = scroll_margin_bottom(top, bottom, self.screen_rows) else { return };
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
                return;
            }
            Edit::ClearTabs => {
                self.tab_stops = [0; COLUMN_WORDS];
                return;
            }
        }
        self.clear_cluster_and_projected_cursor();
        self.wrap_pending = false;
    }

    pub fn screen_state(&self) -> ScreenState {
        let flags = (self.cursor_visible as u32)
            | ((self.parked.is_some() as u32) << 1)
            | ((self.application_cursor as u32) << 2)
            | ((self.application_keypad as u32) << 3)
            | ((self.bracketed_paste as u32) << 4);
        let mouse_tracking = self.mouse.packed();
        let mut hash = DefaultHasher::new();
        (
            self.layout_epoch,
            self.cursor_row,
            self.column,
            flags,
            self.cursor_shape,
            mouse_tracking,
            self.mouse.generation,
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
            mouse_generation: self.mouse.generation,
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

    fn snapshot_history_len(&self) -> usize {
        if self.parked.is_none() { self.history.len() } else { 0 }
    }

    fn snapshot_extent(&self) -> (usize, usize) {
        let history = self.snapshot_history_len();
        let displayed = Row::displayed_rows(&self.screen);
        let empty = history == 0
            && displayed == 1
            && self.screen[0].cells.is_empty()
            && !self.screen[0].contains_recordable_text();
        (history, if empty { 0 } else { displayed })
    }

    fn snapshot_rows(&self) -> impl Iterator<Item = &Row> {
        let (history, screen) = self.snapshot_extent();
        self.history.iter().take(history).chain(self.screen.iter().take(screen))
    }

    // A coalesced edit can move a wrap in either direction. Read the live
    // rows before reflow replaces them, without materializing a snapshot.
    pub fn visit_reflow_origins(&self,
        mut visit: impl FnMut(Option<crate::ReflowOrigin>, Option<crate::ReflowChange>, bool),
    ) {
        // Resizing on the alternate page defers normal reflow until return.
        let screen = self.parked.as_ref().map_or(&self.screen, |page| &page.screen);
        let normal = self.history.iter().chain(screen.iter().take(Row::displayed_rows(screen)));
        let mut prior = None;
        let mut shift = 0;
        let mut joined = None;
        let mut removed = self.reflow_starts.iter().enumerate().filter(|(_, start)| start.removed).peekable();
        let mut line = 0;
        for (index, row) in normal.enumerate() {
            if index == 0 { line = row.logical.id; }
            else if prior.is_none() { line = row.id; }
            if index == 0 && row.logical.display_utf16 != 0 {
                prior = Some(row.logical.display);
            }
            if prior.is_none() {
                shift = 0;
                joined = None;
            }
            // A former continuation can now be the head of a separate line.
            // Publish its zero origin even before the first reflow.
            if prior.is_some() || row.boundary_edited || row.reflow_start.is_some() {
                let current = prior.unwrap_or_default();
                let joins = prior.is_some() && row.boundary_edited && row.id != line;
                if joins {
                    joined = Some((row.id, current));
                    shift = 0;
                }
                let change = row.reflow_start.and_then(|index| {
                    let index = index.get() - 1;
                    let start = self.reflow_starts[index];
                    // Row shifts preserve the order of surviving fragments.
                    // A removed interval ends at the next original boundary.
                    while let Some((_, lost)) = removed.next_if(|(i, _)| *i < index) {
                        visit(None, Some(lost.removed_change()), false);
                    }
                    let follows_removal = index > 0 && self.reflow_starts[index - 1].removed
                        && self.reflow_starts[index - 1].line == start.line;
                    // Apply edits within the former line before adding its
                    // new origin. Only marks at that origin share its prefix.
                    let mut local = current;
                    let mut destination = line;
                    if let Some((_, base)) = joined.filter(|(source, _)| *source == start.line) {
                        destination = start.line;
                        local.columns -= base.columns;
                        if local.columns == 0 {
                            local.trailing_marks -= base.trailing_marks;
                            local.cell_marks -= base.cell_marks;
                        }
                    }
                    let delta = start.delta_to(local);
                    let changed = delta.columns != shift || delta.trailing_marks != 0 || delta.cell_marks != 0
                        || destination != start.line || follows_removal;
                    shift = delta.columns;
                    changed.then(|| start.change(destination, delta))
                });
                visit(Some(crate::ReflowOrigin {
                    row_id: row.id, columns: current.columns, trailing_marks: current.trailing_marks,
                    cell_marks: current.cell_marks, line,
                }), change, joins);
            }
            prior = row.soft.then(|| row.display_continuation(prior.unwrap_or_default()));
        }
        for (_, lost) in removed {
            visit(None, Some(lost.removed_change()), false);
        }
    }

    // The preflight and the managed copy use the same row list and charge.
    // A parked alternate page contributes nothing to a normal export.
    pub fn snapshot_clip_plan(&self, mut emit: impl FnMut(u16)) -> (u16, u64, u64) {
        let width = self.narrowest_alternate;
        if self.parked.is_none() || width == u16::MAX { return (0, 0, 0); }
        let mut bytes = 0;
        for (index, row) in self.snapshot_rows().enumerate() {
            // A row created after the narrowest cut or a split at a wider
            // margin does not require an entry for this cut.
            if row.clip_columns != width || (row.clip_glyphs.is_none() &&
                row.split_cut != width && row.clip_text_end >= width) { continue; }
            emit(index as u16);
            bytes += 112; // Dictionary entry including the rightmost run.
            if let Some(glyphs) = &row.clip_glyphs {
                if !glyphs.earlier.is_empty() {
                    bytes += 24 + size_of_val(&*glyphs.earlier) as u64;
                }
            }
        }
        // Charge the element ID limit once per cut, including a cut
        // that needs no dictionary or backing arrays.
        let charge = size_of::<u64>() as u64 + if bytes == 0 { 128 } else { 320 + bytes };
        (width, self.alternate_clip_serial, charge)
    }

    pub fn snapshot_copy_required(&self) -> u64 {
        let (_, _, clip_bytes) = self.snapshot_clip_plan(|_| {});
        // Per row: snapshot slot and string headers, compact and expanded cell
        // slots, and UTF-16 units in the arena, row text and expanded strings.
        256 + clip_bytes + self.snapshot_rows()
            .map(|row| {
                let columns = row.cells.len().max(row.display_blank_extent()) as u64;
                let format_units = row.format_units() as u64;
                // MaterializeRow owns a separate managed array for nontrivial
                // text positions. Include its header even for a single grapheme.
                let positions = if row.dirty() {
                    columns + format_units
                } else {
                    row.positions.len() as u64
                };
                432 + columns * 166
                    + row.arena.len() as u64 * 6
                    + format_units * 14
                    + if positions != 0 {
                        24 + positions * size_of::<TextPosition>() as u64
                    } else { 0 }
            })
            .sum::<u64>()
    }

    fn exported_row(&self, index: usize) -> Result<(&RowView, &Row), i32> {
        let view = self.view_rows.get(index).ok_or(1)?;
        let history = self.snapshot_history_len();
        let row = if index < history { &self.history[index] } else { self.screen.get(index - history).ok_or(1)? };
        if row.id != view.id || row.revision != view.display_revision || row.dirty() {
            return Err(1);
        }
        Ok((view, row))
    }

    // The snapshot consumes the pending cut. Its row view identifies
    // which saved glyphs belong to this export.
    pub fn snapshot_clip_glyphs(&self, count: usize, mut emit: impl FnMut(usize, u64)) -> Result<(), i32> {
        if self.parked.is_none() || count != self.view_rows.len() || count > self.screen.len() {
            return Err(1);
        }
        for i in 0..count {
            let (view, row) = self.exported_row(i)?;
            emit(i, if view.clip_columns == 0 { 0 } else {
                row.clip_glyphs.as_ref().map_or(0, |g| g.rightmost[1])
            });
        }
        Ok(())
    }

    pub fn snapshot_clip_runs(&self, index: usize, mut emit: impl FnMut([u64; 2])) -> Result<(), i32> {
        if self.parked.is_none() { return Err(1); }
        let (view, row) = self.exported_row(index)?;
        if view.clip_columns == 0 { return Ok(()); }
        let Some(glyphs) = &row.clip_glyphs else { return Ok(()) };
        emit(glyphs.rightmost);
        for &run in glyphs.earlier.iter() { emit(run); }
        Ok(())
    }

    // Enumerate the same entries as the exported text positions. Plain
    // single-unit text omits positions and has one entry per column.
    pub fn snapshot_element_ids(&self, index: usize, count: usize, mut emit: impl FnMut(usize, u64)) -> Result<(), i32> {
        let (_, row) = self.exported_row(index)?;
        let length = if row.positions.is_empty() { row.plain.len() } else { row.positions.len() };
        if count != length { return Err(1); }
        let mut marks = row.format_views().iter();
        let mut tabs = row.tabs.iter().peekable();
        for i in 0..count {
            let column = match row.positions.get(i) {
                Some(span) if span.width == 0 => {
                    emit(i, marks.next().ok_or(1)?.element_id);
                    continue;
                }
                Some(span) => usize::from(span.column),
                None => i,
            };
            while tabs.next_if(|tab| usize::from(tab.end) <= column).is_some() {}
            let glyph = row.cells.get(column).map_or(0, |cell| cell.glyph_id);
            let id = if glyph != 0 { glyph }
                else if let Some(tab) = tabs.peek().filter(|tab| usize::from(tab.start) <= column) {
                    row.annotations.as_ref().and_then(|data| data.alternate_tab_ids.get(column)).copied()
                        .unwrap_or_else(|| tab.origin + u64::from(tab.offset) + (column - usize::from(tab.start)) as u64)
                } else { 0 };
            emit(i, id);
        }
        Ok(())
    }

    pub fn snapshot(&mut self) -> Result<SnapshotView, i32> {
        self.invalidate_prepared();
        self.snapshots += 1;
        if self.parked.is_some() {
            self.alternate_export_serial = self.element_serial;
            self.narrowest_alternate = u16::MAX;
        }
        self.view_rows.clear();
        // Only view slots and the selected rows' display buffers can change.
        // Keep the existing charge for cells and all hidden pages.
        let mut owned = self.accounted - (self.view_rows.capacity() * size_of::<RowView>()) as u64;
        let (history_size, screen_size) = self.snapshot_extent();
        self.view_rows.reserve(history_size + screen_size);
        let mut previous = self.parked.is_some().then_some(RowContinuation::HardBreak);
        if history_size != 0 {
            owned -= self.history.owned_bytes(self.retained);
            self.history.edit_rows(|row| {
                row.prepare_position(&mut previous);
                self.view_rows.push(view(row));
            });
            owned += self.history.owned_bytes(self.retained);
        }
        for row in self.screen.iter_mut().take(screen_size) {
            owned -= row.bytes() as u64;
            if row.clip_columns == 0 { row.clip_glyphs = None; }
            row.prepare_position(&mut previous);
            self.view_rows.push(view(row));
            row.split_cut = 0;
            row.clip_columns = 0;
            row.clip_text_end = 0;
            owned += row.bytes() as u64;
        }
        owned += (self.view_rows.capacity() * size_of::<RowView>()) as u64;
        self.set_accounting(owned, self.quota - self.accounted);
        // A pending wrap or an off-margin projection can paint the cursor
        // on the last cell while the text insertion point is beyond it.
        let caret_after_margin = self.wrap_pending || self.projected_cursor.is_some_and(|cursor|
            cursor.row == history_size + self.cursor_row && cursor.insertion_column() >= self.columns);
        let prefix = (self.parked.is_none() && !self.view_rows.is_empty()).then(|| self.normal_row(0).logical);
        Ok(SnapshotView {
            rows: self.view_rows.as_ptr(),
            row_count: self.view_rows.len() as u32,
            retired_display_units: prefix.map_or(0, |line| line.display_utf16),
            retired_display_columns: prefix.map_or(0, |line| line.display.columns),
            retired_trailing_marks: prefix.map_or(0, |line| line.display.trailing_marks),
            retired_cell_marks: prefix.map_or(0, |line| line.display.cell_marks),
            cursor_row: (history_size + self.cursor_row) as i32,
            cursor_column: self.column as i32,
            columns: self.columns as i32,
            screen_rows: self.screen_rows as i32,
            screen_start: history_size as i32,
            flags: (if self.cursor_visible { 1 } else { 0 })
                | (if self.cursor_blink { 2 } else { 0 })
                | (if self.parked.is_some() { 4 } else { 0 })
                | (if caret_after_margin { 8 } else { 0 }),
            cursor_shape: self.cursor_shape,
            mouse_tracking: self.mouse.packed(),
            mouse_generation: self.mouse.generation,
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

    fn restore_promoted_wrap_padding(&mut self, next: WrapContinuation) -> bool {
        if self.screen[self.cursor_row].positioned_wrap_anchors.retains_following()
            && self.screen[self.cursor_row].soft
            && next.preserves_columns {
            return false;
        }
        let preceding = self.row_before_cursor().filter(|row|
            self.can_restore_preceding_wrap() && row.promoted_wrap_padding());
        let current = &self.screen[self.cursor_row];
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
            && !(current.soft && next.preserves_columns)
            && current.has_positioned_graphic(0..usize::from(current.recorded_wrap_padding.start))
            && !current.has_positioned_graphic(usize::from(current.recorded_wrap_padding.start)..current.cells.len())
        {
            self.screen[self.cursor_row].set_promoted_wrap_padding(false);
            return true;
        }
        // A surviving received item retains the preceding logical columns.
        // A glyph replacing a tab slot retains that tab's projection instead;
        // erasing the final such anchor must still release the obsolete gap.
        if preceding.is_some() && current.preserves_preceding_columns()
            && current.last_graphic().is_some_and(|cell| !cell.blank.replaced_tab_slot()) {
            return false;
        }
        if self.screen[self.cursor_row].promoted_wrap_padding() && self.screen[self.cursor_row].soft
            && next.has_text { return false; }
        if preceding.is_none() && !current.promoted_wrap_padding() { return false; }
        // Geometry is independent of whether the removed continuation was
        // already submitted. An empty continuation or an unpositioned leading
        // glyph no longer needs the temporary projection of the previous gap.
        let has_text = current.has_text_content();
        if has_text {
            let head = if current.recorded_wrap_padding.start == 0 {
                usize::from(current.recorded_wrap_padding.end)
            } else { 0 };
            let unpositioned_head = !current.preserves_preceding_columns()
                && (current.graphic_end() == 0 || current.graphics_are_empty_before(head)
                    && current.graphic_end() == head + 1 && current.cells[head].width == 1
                    && !current.cells[head].blank.replaced_tab_slot());
            if !unpositioned_head { return false; }
        }
        // Only a continuation that can release the projection needs to
        // locate the surviving anchors on the preceding row.
        let interval_end = preceding.and_then(Row::retained_padding_end);
        if has_text && interval_end.is_none() && !preceding.is_some_and(|prior| {
            prior.preserves_preceding_columns()
                && prior.last_graphic().is_some_and(|cell| prior.text(*cell) != [32])
        }) { return false; }
        let preceding = preceding.is_some();
        self.screen[self.cursor_row].set_promoted_wrap_padding(false);
        if preceding {
            let index = self.history.len() + self.cursor_row - 1;
            let columns = self.columns as u16;
            // A glyph beyond the interval does not own the gap inside it.
            if let Some(end) = interval_end {
                self.edit_retained_row(index, |prior| {
                    // Restoring the continuation ends its temporary promotion.
                    // The surviving anchors determine the interval again.
                    if end > usize::from(prior.recorded_wrap_padding.end) {
                        prior.recorded_wrap_padding.end = columns;
                    }
                    prior.recorded_wrap_padding.start = end as u16;
                    prior.set_promoted_wrap_padding(false);
                });
                return true;
            }
            self.edit_retained_row(index, |prior| {
                prior.set_promoted_wrap_padding(false);
                if prior.text_end() > usize::from(prior.recorded_wrap_padding.end) {
                    prior.set_promoted_wrap_padding(prior.has_positioned_graphic(usize::from(prior.recorded_wrap_padding.start)..prior.cells.len()));
                }
            });
        }
        true
    }

    // EL and ECH edit the active row and preserve wrap positions even when
    // Terminal recording is disabled.
    fn erase_cursor_row(&mut self, requested_start: usize, requested_end: usize) {
        let starts_line = !self.row_before_cursor().is_some_and(|previous| previous.soft);
        let next = WrapContinuation::from_row(self.screen.get(self.cursor_row + 1));
        let row = &mut self.screen[self.cursor_row];
        let extent = row.wrapped_columns.max(row.recorded_wrap_padding.end);
        let erase = RowErase {
            requested: requested_start..requested_end,
            glyph: row.glyph_columns(requested_start, requested_end),
            content_revision: row.content_revision,
            tab_revision: row.tab_revision,
            extent,
            starts_line,
            next,
        };
        let glyph = &erase.glyph;
        let promoted_position = (erase.next.preserves_columns || erase.next.graphic_after_gap)
            && row.promoted_wrap_padding() && row.has_positioned_space_before(glyph.end);
        let following_position = erase.next.preserves_columns || promoted_position && erase.next.graphic_after_gap;
        let inherited_position = following_position && (promoted_position || row.positioned_wrap_anchors.retains_following());
        let retained_following_position = inherited_position || following_position
            && row.text_end() < usize::from(extent) && !row.positioned_wrap_anchors.is_empty();
        let retained_space = retained_following_position && row.has_positioned_space_before(glyph.start);
        let interior_graphic = !retained_space && retained_following_position && row.promoted_wrap_padding()
            && row.graphic_end() > usize::from(row.recorded_wrap_padding.start)
            && row.graphic_bases(usize::from(row.recorded_wrap_padding.start)..glyph.start).next().is_some();
        row.positioned_wrap_anchors.set_retains_following(inherited_position);
        self.apply_row_erase(&erase);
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
        self.update_history_tails(self.cursor_row..self.cursor_row + 1);
    }

    fn shift_cursor_cells(&mut self, width: usize, insert: bool) {
        let row = &self.screen[self.cursor_row];
        let content_end = row.recording_end(false);
        let unpositioned_tail = if row.soft && row.shift_reaches_body(self.column, content_end) {
            let mut mark = false;
            let mut positioned = false;
            for next in through_end(self.screen.iter().skip(self.cursor_row + 1),
                |next| next.soft) {
                mark |= !next.format_views().is_empty();
                // A pending-wrap mark belongs to the preceding cell even
                // after that cell is erased or the mark shifts left.
                positioned |= next.has_recording_cells()
                    || next.annotations.as_ref().is_some_and(|formats| formats.positioned != 0
                        || formats.flags.iter().any(|flags| flags & PRECEDING_FORMAT != 0));
                if positioned { break; }
            }
            mark && !positioned
        } else { false };
        let shift = CellShift { start: self.column, count: width, columns: self.columns, insert };
        self.history.shift_joins(row, shift);
        let row_start = self.format_at_row_start(FormatOrigin::Shifted);
        self.screen[self.cursor_row].shift_cells(
            shift,
            content_end,
            self.style.erase(),
            self.content_stamp,
            unpositioned_tail,
            row_start,
        );
    }

    fn apply_row_erase(&mut self, erase: &RowErase) {
        let action = self.screen[self.cursor_row].erase_line_columns(
            erase, self.columns, self.style.erase(), self.content_stamp,
        );
        match action {
            WrapAfterErase::Complete => return,
            WrapAfterErase::RestoreThenCheckMargin(extent) => {
                let restored = self.restore_promoted_wrap_padding(erase.next);
                self.screen[self.cursor_row].preserve_erased_wrap_gap(erase.requested.start, extent);
                if restored { return; }
            }
            WrapAfterErase::CheckMargin => {}
        }
        if self.screen[self.cursor_row].erase_allows_margin_restore(erase.glyph.end, self.columns) {
            self.restore_promoted_wrap_padding(erase.next);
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
            self.prepared.operation = operation;
            self.prepared.source = source;
            self.prepared.flags = flags;
            self.prepared.length = payload.len();
            self.prepared.required = required;
            self.prepared.valid = true;
        }
        Ok(required)
    }
    fn parked_resize(&self, page: &Page) -> NormalResize {
        NormalResize::between((page.columns, page.rows), (self.columns, self.screen_rows),
            self.history.len(), Row::used_rows(&page.screen))
    }

    // Only the selected page can receive a mark. A parked normal page
    // catches up with a resize on its first return, before the next write.
    fn format_capacity(&self, alternate: bool, parked_resize: NormalResize) -> usize {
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
            let (skip, returned) = match parked_resize {
                NormalResize::HeightOnly(placement) => (placement.into_history, placement.returned),
                NormalResize::Unchanged => (0, 0),
                NormalResize::Reflow => unreachable!(),
            };
            page.screen.iter().skip(skip)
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
        if self.failed && operation <= 1 {
            return Err(UNSUPPORTED);
        }
        let pending_replies = (flags >> 8) as usize;
        if !matches!(operation, 0 | 1 | 3) || source > 2 { return Err(1); }
        if operation <= 1 {
            self.check_receive(flags)?;
        } else {
            Self::check_operation_flags(flags)?;
        }
        let observe = flags & 4 != 0;
        let mut row_moves = 0;
        let mut repeated_bytes = 0;
        let mut screen_changes = 0;
        let mut parked_resize = NormalResize::Unchanged;
        if operation == 0 {
            crate::check_receive_length(payload.len())?;
            if self.finished && source != 2 {
                return Err(UNSUPPORTED);
            }
            let mut probe = Probe::new(self);
            probe.decode_source(source, payload, false)?;
            if probe.reply_count + pending_replies > MAX_REPLIES {
                return Err(4);
            }
            row_moves = probe.row_moves.min(self.retained) as u64;
            repeated_bytes = probe.repeated_bytes as u64;
            screen_changes = probe.screen_changes as u64;
            parked_resize = probe.parked_resize;
        } else if operation == 1 {
            let mut probe = Probe::new(self);
            for index in REMOTE_SOURCES {
                probe.decode_source(index, &[], true)?;
            }
            parked_resize = probe.parked_resize;
            screen_changes = probe.screen_changes as u64;
        }
        let owned = self.quota;
        let required = if operation <= 1 {
            let bytes = if operation == 0 {
                payload.len() as u64 + repeated_bytes
            } else if operation == 1 && !self.finished {
                16
            } else {
                0
            };
            // One byte can settle a large pending control string. Charge each
            // input byte up to 32 UTF-16 units for marker syntax and hex, with
            // one parameter buffer of headroom for carried parser state.
            // REP contributes one marker regardless of its display expansion.
            let text_effect = if self.recording_text() && (operation != 0 || source < 2) {
                let pending: usize = self.sources[..2].iter().map(|source| {
                    let stream = &source.stream;
                    stream.text_sequence.len().max(stream.decoded_sequence.as_ref().map_or(0, Vec::len))
                }).sum();
                ((payload.len() + pending + 4096) * 64).min(TEXT_EFFECT_LIMIT) as u64
            } else { 0 };
            let terminal_effect = if self.recording_terminal() { bytes * 3 + 8192 } else { 0 };
            let recording = text_effect + terminal_effect.min(TERMINAL_EFFECT_LIMIT as u64);
            let observations = if observe {
                // A decoded scalar or a silent codec operation consumes at
                // least one byte. Allow another event for screen changes,
                // plus carried prefixes and up to 32 modes from a prior CSI.
                (2 * payload.len() as u64 + 64) * 32
            } else {
                0
            };
            // ED can paint the entire viewport, including unopened rows.
            // Also cover partial scrolls and rows added to retained history.
            let extra_rows = bytes + row_moves + screen_changes + 1;
            let row_growth = (self.screen_rows as u64 + extra_rows)
                * (self.columns as u64 * 80 + size_of::<Row>() as u64 + 128 + size_of::<RowColumns>() as u64) * 2;
            let resize_growth = self.parked.as_ref().map_or(0, |page| match parked_resize {
                NormalResize::Reflow => self.reflow_required(&page.screen, self.columns) - owned,
                NormalResize::HeightOnly(placement) => self.normal_height_growth(&page.screen, placement),
                NormalResize::Unchanged => 0,
            });
            owned * 5
                + row_growth
                + resize_growth
                + bytes * 8192
                + recording * 4
                + observations
                + 128 * 1024
        } else {
            let growth = self.snapshot_rows().map(|row| {
                let text = if row.dirty() { row.plain_growth_bound() } else { 0 };
                text + size_of::<RowView>() as u64 * 2
            }).sum::<u64>();
            owned + growth + 128 * 1024
        };
        Ok(required)
    }

    pub fn receive(&mut self, source: usize, payload: &[u8], flags: u32) -> Result<Effects, i32> {
        self.admit(0, source, payload, flags)?;
        self.feed(source, payload, flags)?;
        Ok(self.effects())
    }

    pub fn end_input(&mut self, flags: u32) -> Result<Effects, i32> {
        self.admit(1, 0, &[], flags)?;
        self.complete(flags)?;
        Ok(self.effects())
    }

    pub fn export_snapshot(&mut self) -> Result<SnapshotView, i32> {
        self.admit(3, 0, &[], 0)?;
        self.snapshot()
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
fn view(r: &Row) -> RowView {
    const _: () = assert!(MAX_COLUMNS <= u16::MAX as usize);
    RowView {
        id: r.id,
        logical_id: r.logical.id,
        logical_offset: r.logical.utf16,
        display_revision: r.revision,
        entry_revision: r.entry_revision.max(r.join_revision),
        cells: r.cells.as_ptr(),
        text: r.plain.as_ptr(),
        cell_text: r.arena.as_ptr(),
        positions: r.positions.as_ptr(),
        position_count: r.positions.len() as u32,
        cell_count: r.cells.len() as u16,
        text_length: r.plain.len() as u32,
        cell_text_length: r.arena.len() as u32,
        soft_wrap: u8::from(r.soft),
        split_cut: r.split_cut,
        clip_columns: r.clip_columns,
        clip_text_end: r.clip_text_end,
        display_only: u8::from(!r.used()),
        display_wrap_columns: r.display_wrap_columns,
    }
}

fn is_control(scalar: u32) -> bool {
    scalar < 32 || (127..=159).contains(&scalar)
}

enum Unit {
    Ignored,
    StringEnd(StringFamily, StringEnd),
    Cancel,
    InterruptedGraphic,
    Bell,
    Graphic,
    Control,
    Escape(Escape),
    Modes([Option<Mode>; 32], bool, Option<csi::Marker>),
    Csi(Csi, csi::Marker),
}

impl Unit {
    fn cursor_save_restore(save: bool, marker: Option<csi::Marker>) -> Self {
        let mut modes = [None; 32];
        modes[0] = Some(Mode::ScreenCursor(CursorMode::SaveRestore));
        Self::Modes(modes, save, marker)
    }

    fn edits_row_columns(&self) -> bool {
        matches!(self, Self::Csi(Csi::Edit(Edit::EraseRow(_) | Edit::EraseCells(_) | Edit::ShiftCells { .. }), _))
    }

    fn may_edit_terminal_layout(&self, scalar: u32) -> bool {
        self.edits_row_columns() || matches!(self, Self::Escape(Escape::Index(_) | Escape::ReverseIndex | Escape::Reset)
            | Self::Csi(Csi::Edit(Edit::EraseScreen(_) | Edit::ClearScrollback | Edit::ShiftRows { .. }), _))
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
    style: Style,
) -> Result<Unit, i32> {
    let ControlParser { escape, string_bytes } = parser;
    if let ParserState::StringEscape(family) = *escape {
        parameters.clear();
        if scalar == 92 {
            *escape = ParserState::Ground;
            return Ok(Unit::StringEnd(family, StringEnd::St));
        }
        // A non-ST escape starts a new command using the same ESC.
        *escape = ParserState::Escape;
    }
    if matches!(scalar, 24 | 26) {
        *escape = ParserState::Ground;
        return Ok(Unit::Cancel);
    }
    if let ParserState::String(family) = *escape {
        match scalar {
            7 if family == StringFamily::Osc => {
                *escape = ParserState::Ground;
                return Ok(Unit::StringEnd(family, StringEnd::Bel));
            }
            27 => *escape = ParserState::StringEscape(family),
            _ => {
                *string_bytes += char::from_u32(scalar).unwrap_or(char::REPLACEMENT_CHARACTER).len_utf8();
                if *string_bytes > 1024 * 1024 {
                    return Err(RESOURCE);
                }
            }
        }
        return Ok(Unit::Ignored);
    }
    match scalar {
        27 => {
            *escape = ParserState::Escape;
            parameters.clear();
            return Ok(Unit::Ignored);
        }
        7 => return Ok(Unit::Bell),
        8..=15 => return Ok(Unit::Control),
        _ if is_control(scalar) => return Ok(Unit::Ignored),
        _ => {}
    }
    match *escape {
        ParserState::Ground => return Ok(Unit::Graphic),
        // A decoded non-ASCII graphic cannot complete a seven-bit control.
        // Consume it once, keeping its spelling for Text and its observation.
        ParserState::Escape | ParserState::Intermediate | ParserState::Csi if scalar >= 0xa0 => {
            *escape = ParserState::Ground;
            return Ok(Unit::InterruptedGraphic);
        }
        ParserState::Escape => {
            if let Some(family) = StringFamily::introduced_by(scalar) {
                *escape = ParserState::String(family);
                *string_bytes = 0;
                return Ok(Unit::Ignored);
            }
            *escape = ParserState::Ground;
            match scalar {
                91 => *escape = ParserState::Csi,
                92 => {}
                68 | 69 => return Ok(Unit::Escape(Escape::Index(scalar == 69))),
                77 => return Ok(Unit::Escape(Escape::ReverseIndex)),
                55 | 56 => return Ok(Unit::cursor_save_restore(scalar == 55, None)),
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
        _ if (0x40..=0x7e).contains(&scalar) => {
            *escape = ParserState::Ground;
            return csi::parse(parameters.as_slice(), scalar as u8, style);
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
    Live(&'a mut Receiver, &'a mut SourceBytes, bool),
    Estimate(&'a Receiver, SourceBytes),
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
            Self::Estimate(receiver, ..) => receiver.requires_apartment(),
        };
        let batch = || {
            // Clone and release the preview inside the same ICU apartment.
            let mut preview;
            let mut prefix;
            let (mut receiver, recording) = match self {
                Self::Live(receiver, pending, recording) => (receiver.with_pending(pending), recording),
                Self::Estimate(receiver, pending) => {
                    prefix = pending;
                    preview = receiver.clone_state()?;
                    (preview.with_pending(&mut prefix), false)
                }
            };
            let mut converter = BatchConverter::default();
            let escape = std::cell::Cell::new(escape);
            for (offset, byte) in payload.iter().copied().map(Some).chain(flush.then_some(None)).enumerate() {
                let input = crate::legacy_receive::DecodeInput {
                    byte,
                    in_vt: || legacy_vt_byte(escape.get(), byte),
                    recording,
                };
                receiver.decode_byte(&mut converter, input, |event| {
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
        ParserState::String(_) => b < 0x20,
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
    parked_resize: NormalResize,
    formats_remaining: PerScreen<Option<usize>>,
    previous: PreviousGraphic,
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
    fn new(model: &'a Model) -> Self {
        Self {
            model,
            alternate_active: model.parked.is_some(),
            screen_changes: 0,
            parked_resize: NormalResize::Unchanged,
            formats_remaining: PerScreen::default(),
            previous: PreviousGraphic::default(),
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
        }
    }

    fn select_source(&mut self, index: usize) -> &'a Source {
        let source = &self.model.sources[index];
        self.pending = source.decoder.pending;
        self.started = !matches!(source.decoder.codec, Codec::Utf8 { started: false });
        self.parser = source.stream.parser;
        self.parameter_count = source.stream.parameters.len();
        self.parameters[..self.parameter_count].copy_from_slice(&source.stream.parameters);
        self.previous = source.stream.previous;
        self.charset = self.model.charsets[charset_slot(index)];
        source
    }

    fn graphic(&mut self, graphic: ResolvedScalar<'_>) -> Result<(), i32> {
        self.previous.push(&self.model.unicode, graphic);
        if graphic.scalar == 0xfeff {
            // Charge each page's marks to its busiest starting cell.
            let remaining = self.formats_remaining.active(self.alternate_active)
                .get_or_insert_with(|| self.model.format_capacity(self.alternate_active, self.parked_resize));
            *remaining = remaining.checked_sub(1).ok_or(RESOURCE)?;
        }
        Ok(())
    }

    fn decode_source(&mut self, index: usize, payload: &[u8], flush: bool) -> Result<(), i32> {
        let source = self.select_source(index);
        #[cfg(all(test, windows))]
        if flush {
            check_eof_converter(source, EofConverterWalk::Estimate(index))?;
        }
        #[cfg(not(windows))]
        let _ = source;
        #[cfg(windows)]
        if let Codec::Legacy(legacy) = &source.decoder.codec {
            return LegacyBatch::Estimate(legacy, self.pending).decode(payload, flush, self.parser.escape, |event, _| {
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
                    self.previous.preview(&self.model.unicode, last);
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
            self.previous.interrupt();
        }
        let unit = interpret_scalar(
            c,
            &mut self.parser,
            Parameters::Preview(&mut self.parameters, &mut self.parameter_count),
            self.model.style,
        )
        .map_err(|_| UNSUPPORTED)?;
        match unit {
            Unit::Escape(Escape::Designate(slot, graphics)) => self.charset.designate(slot, graphics),
            Unit::Modes(modes, set, _) => self.apply_modes(modes, set)?,
            Unit::Escape(Escape::Reset) => {
                self.charset = Charset::default();
                self.saved = PerScreen::default();
                self.formats_remaining = PerScreen {
                    normal: Some(MAX_FORMATS_PER_COLUMN),
                    alternate: Some(MAX_FORMATS_PER_COLUMN),
                };
                self.alternate_active = false;
            }
            Unit::Csi(Csi::Reset, _) => {
                self.charset = Charset::default();
                *self.saved.active(self.alternate_active) = Charset::default();
            }
            Unit::Csi(Csi::Reply(_), _) => self.reply_count += 1,
            Unit::Csi(Csi::Edit(Edit::ShiftRows { count, .. }), _) => {
                // No single command can move more than the visible rows.
                self.row_moves = self.row_moves.saturating_add(count.min(self.model.screen_rows));
            }
            Unit::Csi(Csi::Repeat(count), _) => {
                let bytes: usize = self.previous.chars().map(char::len_utf8).sum();
                self.repeated_bytes += bytes * count;
                if self.repeated_bytes > 1024 * 1024 {
                    return Err(RESOURCE);
                }
                return self.previous.repeat(count, |graphic| self.graphic(graphic));
            }
            Unit::Graphic => return self.graphic(ResolvedScalar::encode(
                self.charset.graphic(c), &mut [0; 2], #[cfg(test)] false,
            )),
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
    fn set_display_mode(&mut self, mode: DisplayMode, set: bool);
    fn save_cursor(&mut self);
    fn restore_cursor(&mut self);
    fn switch_screen(&mut self, enable: bool, clear_alternate: bool) -> Result<(), i32>;

    fn apply_modes(&mut self, modes: [Option<Mode>; 32], set: bool) -> Result<(), i32> {
        for mode in modes.into_iter().flatten() {
            match mode {
                Mode::ScreenCursor(mode) => self.set_cursor_mode(mode, set)?,
                Mode::Display(mode) => self.set_display_mode(mode, set),
            }
        }
        Ok(())
    }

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
    fn set_display_mode(&mut self, mode: DisplayMode, set: bool) {
        match mode {
            DisplayMode::Wrap => {
                self.auto_wrap = set;
                self.reconcile_cursor_modes();
            }
            DisplayMode::Cursor => self.cursor_visible = set,
            DisplayMode::Paste => self.bracketed_paste = set,
            DisplayMode::Newline => self.line_feed_returns = set,
            DisplayMode::Insert => self.insert = set,
            DisplayMode::ApplicationCursor => self.application_cursor = set,
            DisplayMode::Mouse(tracking) => {
                self.mouse.update(if set { tracking } else { 0 }, self.mouse.sgr);
            }
            DisplayMode::MouseCoordinates => {
                self.mouse.update(self.mouse.tracking, set);
            }
            DisplayMode::Origin => {
                self.clear_cluster_and_projected_cursor();
                self.origin = set;
                self.cursor_row = if set { self.margin_top } else { 0 };
                self.column = 0;
                self.wrap_pending = false;
            }
        }
    }

    fn save_cursor(&mut self) {
        *self.saved.active(self.parked.is_some()) = SavedCursor {
            position: self.capture_position(),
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
        self.restore_position(saved.position);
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
        self.cluster_location = ClusterLocation::None;
        if enable {
            if clear_alternate { self.alternate = None; }
            self.parked = Some(self.take_page());
            if let Some(alternate) = self.alternate.take() {
                let old_columns = alternate.columns;
                let changed =
                    alternate.columns != self.columns || alternate.rows != self.screen_rows;
                self.use_page(alternate);
                if changed {
                    self.clip_alternate(old_columns, self.columns, self.screen_rows)?;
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
            let resize = self.parked_resize(parked);
            let planned = if resize == NormalResize::Reflow {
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
            } else if let NormalResize::HeightOnly(placement) = resize {
                self.resize_normal_height(self.screen_rows, placement);
            }
        }
        self.reconcile_cursor_modes();
        self.invalidate_layout();
        Ok(())
    }
}

impl CursorCommands for Probe<'_> {
    fn set_display_mode(&mut self, _: DisplayMode, _: bool) {}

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
                if let Some(page) = &self.model.parked {
                    self.parked_resize = self.model.parked_resize(page);
                    if self.parked_resize == NormalResize::Reflow {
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
    ScreenCursor(CursorMode),
    Display(DisplayMode),
}

#[derive(Clone, Copy)]
enum DisplayMode {
    Wrap,
    Cursor,
    Paste,
    Newline,
    Origin,
    Insert,
    ApplicationCursor,
    Mouse(u32),
    MouseCoordinates,
}
enum Csi {
    Ignored,
    Rendition(Style),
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
    fn bounds(self, cursor: usize, limit: usize) -> (usize, usize) {
        match self {
            Self::After => (cursor, limit),
            Self::Before => (0, cursor + 1),
            Self::All => (0, limit),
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

fn next_tab_stop(column: usize, columns: usize, stops: &TabStops) -> usize {
    ((column + 1)..columns)
        .find(|&stop| stops[stop / 64] & (1 << (stop % 64)) != 0)
        .unwrap_or(columns - 1)
}

fn move_tab_stops(mut column: usize, count: usize, forward: bool, columns: usize, stops: &TabStops) -> usize {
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
    fn before_shift(top: usize, bottom: usize, removed: Range<usize>, down: bool, shift: RowShift,
        soft: impl FnMut(usize) -> bool) -> Self
    {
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

const MAX_REPLIES: usize = 128;

enum Reply {
    Status,
    Position(bool),
    Attributes,
}

#[inline]
fn suppress_initial_bom(started: &mut bool, scalar: u32) -> bool {
    !std::mem::replace(started, true) && scalar == 0xfeff
}

#[cfg(test)]
#[path = "recording_work.rs"]
pub(crate) mod recording_work;
