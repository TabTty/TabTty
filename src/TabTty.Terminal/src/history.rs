use super::{Model, RecordingLineComparison, Row, RowContinuation};
use std::num::NonZeroUsize;
use std::collections::{HashMap, VecDeque};
use std::ops::Index;
use std::mem::size_of;
use std::time::{Duration, Instant};

const BUILD_ROWS: usize = 2048;
pub(super) const BUSY: i32 = 6;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HistoryProof {
    pub first: u64,
    pub second: u64,
    pub first_power: u64,
    pub second_power: u64,
    pub length: i64,
    pub revision: i64,
}

const RANGE_EVICTED: i32 = 7;
const RANGE_CHANGED: i32 = 8;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HistoryPoint {
    pub line: i64,
    pub offset: i64,
}

impl HistoryPoint {
    fn at(row: &Row, offset: usize) -> Self {
        Self { line: row.logical.id, offset: row.logical.utf16 + offset as i64 }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct HistoryRange {
    pub start: HistoryPoint,
    pub end: HistoryPoint,
    pub proof: HistoryProof,
    pub end_boundary: u32,
}

#[repr(C)]
pub struct HistoryFragmentView {
    pub position: HistoryPoint,
    pub cluster_offset: i64,
    pub text: *const u16,
    pub length: u32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct HistoryPageView {
    pub range: HistoryRange,
    pub earlier: HistoryRange,
    pub next: HistoryPoint,
    pub count: u32,
    pub flags: u32,
}

// Keep these bit assignments in sync with NativeTerminalCore.History.cs.
const FRAGMENT_LINE_END: u32 = 1 << 0;
const FRAGMENT_CONTINUES_BEFORE: u32 = 1 << 1;
const FRAGMENT_CONTINUES_AFTER: u32 = 1 << 2;
const FRAGMENT_PREFIX_MISSING: u32 = 1 << 3;
const FRAGMENT_SUFFIX_MISSING: u32 = 1 << 4;
const PAGE_HAS_RANGE: u32 = 1 << 0;
const PAGE_HAS_EARLIER: u32 = 1 << 1;
const PAGE_HAS_NEXT: u32 = 1 << 2;
const SEARCH_HAS_COVERAGE: u32 = 1 << 0;
const SEARCH_HAS_SCANNED: u32 = 1 << 1;
const SEARCH_HAS_NEXT: u32 = 1 << 2;

const PREFIX: u32 = 0;
const SUFFIX: u32 = 1;
const OVERLAP: u32 = 2;
const FRAGMENT_COST: u32 = 640;
const RESOURCE: i32 = 5;
const SEARCH_BYTES: u32 = 256 * 1024;
const SEARCH_ROWS: usize = 1024;
const MATCH_COST: u32 = 512;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HistorySearchCheckpoint {
    pub position: HistoryPoint,
    pub end: HistoryPoint,
    pub remaining: HistoryProof,
}

#[repr(C)]
pub struct HistoryMatchView {
    pub position: HistoryPoint,
    pub context: HistoryRange,
    pub text: *const u16,
    pub length: u32,
}

#[repr(C)]
pub struct HistorySearchPageView {
    pub start: HistorySearchCheckpoint,
    pub next: HistorySearchCheckpoint,
    pub covered: HistoryRange,
    pub scanned: HistoryRange,
    pub count: u32,
    pub flags: u32,
}

#[derive(Default)]
struct SearchPart {
    text: Vec<u16>,
    boundaries: Vec<usize>,
    start: HistoryPoint,
    next: HistoryPoint,
    owned: usize,
}

impl SearchPart {
    fn push(&mut self, row: &Row, from: usize, to: usize) {
        let offset = self.text.len();
        self.text.extend_from_slice(&row.plain[from..to]);
        if self.boundaries.is_empty() { self.boundaries.push(0); }
        row.spans(|_, end| {
            if end <= from { return true; }
            if end > to { return false; }
            self.boundaries.push(offset + end - from);
            true
        });
    }

    fn position(&self, offset: usize) -> HistoryPoint {
        HistoryPoint { offset: self.start.offset + offset as i64, ..self.start }
    }
}

struct LocatedMatch { part: usize, offset: usize }

pub struct HistorySearchWindow {
    start: HistorySearchCheckpoint,
    covered: Option<HistoryRange>,
    context_prefix: Option<HistoryRange>,
    parts: Vec<SearchPart>,
    progress: HistoryPoint,
    matches: Vec<LocatedMatch>,
    query_length: usize,
}

pub type OrdinalEquals = extern "C" fn(*const u16, *const u16, u32) -> i32;

impl HistorySearchWindow {
    pub fn scan(&mut self, query: &[u16], case_sensitive: bool, limit: usize, output_budget: u32,
        milliseconds: u32, unicode_equals: OrdinalEquals) -> Result<(), i32>
    {
        if milliseconds == 0 { return Err(BUSY); }
        if query.len() != self.query_length { return Err(1); }
        let slice = Instant::now() + Duration::from_millis(u64::from(milliseconds.min(20)));
        self.matches.clear();
        self.progress = self.start.position;
        let mut result_bytes = 0;
        for (part_index, part) in self.parts.iter().enumerate() {
            for (index, &offset) in part.boundaries.iter().enumerate().take_while(|(_, at)| **at < part.owned) {
                if index % 64 == 0 && Instant::now() >= slice {
                    self.progress = part.position(offset);
                    return Ok(());
                }
                let end = offset + query.len();
                if end > part.text.len() { break; }
                if part.boundaries.binary_search(&end).is_err() { continue; }
                let candidate = &part.text[offset..end];
                let same = if case_sensitive { candidate == query }
                    else { ordinal_case_equal(candidate, query, unicode_equals) };
                if !same { continue; }
                let size = json_cost(candidate) + MATCH_COST;
                if self.matches.len() == limit || result_bytes + size > output_budget {
                    self.progress = part.position(offset);
                    return Ok(());
                }
                self.matches.push(LocatedMatch { part: part_index, offset });
                result_bytes += size;
            }
            self.progress = part.next;
            if Instant::now() >= slice { break; }
        }
        Ok(())
    }
}

fn ordinal_case_equal(candidate: &[u16], query: &[u16], unicode_equals: OrdinalEquals) -> bool {
    for (&a, &b) in candidate.iter().zip(query) {
        if a == b { continue; }
        if a > 127 || b > 127 {
            // The Windows application supplies the runtime's ordinal equality primitive.
            // Search order, boundaries and checkpoints remain with the terminal model.
            return unicode_equals(candidate.as_ptr(), query.as_ptr(), query.len() as u32) != 0;
        }
        if !(a as u8).eq_ignore_ascii_case(&(b as u8)) { return false; }
    }
    true
}

impl HistoryProof {
    const EMPTY: Self = Self {
        first: 0,
        second: 0,
        first_power: 1,
        second_power: 1,
        length: 0,
        revision: 0,
    };

    pub(super) fn append(self, suffix: Self) -> Self {
        Self {
            first: self
                .first
                .wrapping_mul(suffix.first_power)
                .wrapping_add(suffix.first),
            second: self
                .second
                .wrapping_mul(suffix.second_power)
                .wrapping_add(suffix.second),
            first_power: self.first_power.wrapping_mul(suffix.first_power),
            second_power: self.second_power.wrapping_mul(suffix.second_power),
            length: self.length + suffix.length,
            revision: self.revision.max(suffix.revision),
        }
    }

    fn text(bases: [u64; 2], text: &[u16], revision: i64) -> Self {
        let mut proof = Self::EMPTY;
        for &unit in text {
            let value = u64::from(unit) + 1;
            proof.first = proof.first.wrapping_mul(bases[0]).wrapping_add(value);
            proof.second = proof.second.wrapping_mul(bases[1]).wrapping_add(value);
            proof.first_power = proof.first_power.wrapping_mul(bases[0]);
            proof.second_power = proof.second_power.wrapping_mul(bases[1]);
        }
        proof.length = text.len() as i64;
        proof.revision = revision;
        proof
    }
}

#[repr(C)]
#[cfg(test)]
pub struct HistoryRowView {
    pub logical_id: i64,
    pub offset: i64,
    pub cluster_offset: i64,
    pub text: *const u16,
    pub length: i32,
    pub soft_wrap: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct HistorySlice {
    pub start: u32,
    pub end: u32,
    pub bytes: u32,
    pub json: u32,
    pub clusters: u32,
}

// Visit the part of each stored unit within the requested UTF-16 range.
fn clusters(row: &Row, from: usize, to: usize, mut visit: impl FnMut(usize, usize, u32) -> bool) {
    row.spans(|start, end| {
        if start >= to { return false; }
        if end <= from { return true; }
        let start = start.max(from);
        let end = end.min(to);
        let bytes = char::decode_utf16(row.plain[start..end].iter().copied())
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER).len_utf8() as u32)
            .sum();
        visit(start - from, end - from, bytes)
    });
}

fn json_cost(text: &[u16]) -> u32 {
    text.iter()
        .map(|&unit| match unit {
            92 => 6,
            34 => 12,
            32..=126 if !matches!(unit, 60 | 62 | 38 | 39 | 43 | 96) => 2,
            _ => 16,
        })
        .sum()
}

pub(super) struct Scrollback {
    rows: VecDeque<Row>,
    charge: RowCharge,
    index: Option<Archive>,
    open_recording_line: Option<OpenRecordingLine>,
    // Summary immediately before the last archived row. A cut at the
    // screen boundary can revise that row without revisiting the prefix.
    before_recording_tail: Option<OpenRecordingLine>,
    // Earliest prefix length with the same summary as the current tail.
    unchanged_from: usize,
    before_tail_unchanged_from: usize,
    // A height reduction can temporarily bury the open line under hard rows.
    screen_boundary: Option<RecordingBoundary>,
    // Completed soft lines rebuilt by a width change, ordered by archive end.
    reflow_boundaries: Vec<RecordingBoundary>,
    // Use stable positions so retiring a row does not renumber the index.
    recording_origin: usize,
    recording_ends: RecordingEnds,
    #[cfg(test)]
    indexed_rows: usize,
    #[cfg(test)]
    row_visits: std::cell::Cell<usize>,
}

// The leaves are a ring of archived rows. Each parent stores the largest
// occupied leaf in its subtree (one-based, with zero meaning no end).
struct RecordingEnds {
    tree: Box<[u32]>,
}

impl RecordingEnds {
    fn slots(retained: usize) -> usize { (retained + 1).next_power_of_two() }
    fn required(retained: usize) -> usize { 2 * Self::slots(retained) * size_of::<u32>() }

    fn new(retained: usize) -> Self {
        Self { tree: vec![0; 2 * Self::slots(retained)].into_boxed_slice() }
    }

    fn slot(&self, position: usize) -> usize { position & (self.tree.len() / 2 - 1) }

    fn set(&mut self, position: usize, ends: bool) {
        let slot = self.slot(position);
        let mut node = self.tree.len() / 2 + slot;
        self.tree[node] = if ends { (slot + 1) as u32 } else { 0 };
        while node > 1 {
            node /= 2;
            let last = self.tree[node * 2].max(self.tree[node * 2 + 1]);
            if last == self.tree[node] { break; }
            self.tree[node] = last;
        }
    }

    fn last_before(&self, position: usize) -> Option<usize> {
        let slot = self.slot(position);
        let mut node = self.tree.len() / 2 + slot;
        let mut prefix = 0;
        while node > 1 {
            if node % 2 != 0 {
                prefix = prefix.max(self.tree[node - 1]);
                if prefix != 0 { break; }
            }
            node /= 2;
        }
        let last = if prefix == 0 { self.tree[1] } else { prefix };
        if last == 0 { return None; }
        let distance = self.slot(slot.wrapping_sub(last as usize));
        Some(position - 1 - distance)
    }
}

#[derive(Clone, Copy)]
pub(super) struct RecordingBoundary {
    len: usize,
    line: OpenRecordingLine,
    unchanged_from: usize,
    before_tail: Option<OpenRecordingLine>,
    before_tail_unchanged_from: usize,
}

impl RecordingBoundary {
    // A boundary inside the evicted line is reusable if folding the first
    // two rows yields the same state as folding the survivor alone. All
    // later rows then see the same comparison and ending state.
    fn evict_front(mut self, removed: &Row, next: Option<&Row>) -> Option<Self> {
        if self.line.first != 0 { return self.after_eviction(1); }
        let next = next.filter(|_| self.len >= 3 && removed.soft)?;
        let mut both = OpenRecordingLine::default();
        both.include(0, removed);
        both.include(1, next);
        let mut survivor = OpenRecordingLine::default();
        survivor.include(1, next);
        let moved_mismatch = both.first_nonmatching == NonZeroUsize::new(1)
            && survivor.first_nonmatching == NonZeroUsize::new(2);
        if moved_mismatch { both.first_nonmatching = survivor.first_nonmatching; }
        if both != survivor { return None; }
        let rebase = |line: &mut OpenRecordingLine| {
            line.first = 1;
            if moved_mismatch { line.first_nonmatching = survivor.first_nonmatching; }
        };
        rebase(&mut self.line);
        if let Some(before) = &mut self.before_tail { rebase(before); }
        self.unchanged_from = self.unchanged_from.max(2);
        self.before_tail_unchanged_from = self.before_tail_unchanged_from.max(2);
        self.after_eviction(1)
    }

    // Reflow builds boundaries in the coordinates of the original history.
    // Evicting an unrelated prefix leaves the complete saved line intact.
    fn after_eviction(mut self, removed: usize) -> Option<Self> {
        let shift = |mut line: OpenRecordingLine| {
            line.first = line.first.checked_sub(removed)?;
            line.last_submission_end = line.last_submission_end.and_then(|p| NonZeroUsize::new(p.get().saturating_sub(removed)));
            line.first_nonmatching = line.first_nonmatching.and_then(|p| NonZeroUsize::new(p.get().saturating_sub(removed)));
            Some(line)
        };
        self.line = shift(self.line)?;
        self.before_tail = self.before_tail.and_then(shift);
        self.len -= removed;
        self.unchanged_from = self.unchanged_from.saturating_sub(removed);
        self.before_tail_unchanged_from = self.before_tail_unchanged_from.saturating_sub(removed);
        Some(self)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct OpenRecordingLine {
    pub(super) first: usize,
    pub(super) last_submission_end: Option<NonZeroUsize>,
    pub(super) pending: bool,
    pub(super) recorded: bool,
    pub(super) finalized: bool,
    pub(super) excluded: bool,
    pub(super) eligible: bool,
    pub(super) comparison: RecordingLineComparison,
    pub(super) first_nonmatching: Option<NonZeroUsize>,
}

impl OpenRecordingLine {
    fn include(&mut self, index: usize, row: &Row) {
        if row.separates_submissions() {
            self.last_submission_end = NonZeroUsize::new(index + 1);
        }
        let pending = row.has_pending_recording();
        self.pending |= pending;
        self.recorded |= !row.has_no_recorded_text();
        self.finalized |= row.finalized_recording();
        self.excluded |= row.excluded;
        self.eligible |= !row.excluded;
        if self.first_nonmatching.is_none() && !row.has_fixed_recording_prefix() {
            self.first_nonmatching = NonZeroUsize::new(index + 1);
        }
        if pending || self.comparison.pending || row.finalized_recording() || row.separates_submissions() {
            // The cached comparison assumes live text follows on the screen,
            // so every archived fragment keeps its wrapped width.
            self.comparison.include(row, row.recording_end(true));
        }
    }
}

#[derive(Default)]
struct RowCharge {
    bytes: usize,
    terminal_cells: u64,
    terminal_items: usize,
    trimmed_wraps: usize,
    pending_units: u64,
    pending_tabs: usize,
    revisions: Option<Box<RevisionRows>>,
    inherited_revisions: Option<Box<InheritedRevisionRows>>,
    cell_capacity: u64,
}

#[derive(Default)]
struct RevisionRows {
    front: usize,
    positions: VecDeque<usize>,
}

impl RevisionRows {
    fn allocation_bytes(&self) -> usize {
        let capacity = self.positions.capacity();
        // On the pinned Rust toolchain the usable ring capacity excludes
        // one slot from its power-of-two backing allocation.
        size_of::<Self>() + if capacity == 0 { 0 } else { capacity.next_power_of_two() * size_of::<usize>() }
    }

    fn search(&self, index: usize) -> Result<usize, usize> {
        let position = self.front + index;
        let (first, second) = self.positions.as_slices();
        match first.binary_search(&position) {
            Err(end) if end == first.len() => second.binary_search(&position)
                .map(|index| first.len() + index).map_err(|index| first.len() + index),
            result => result,
        }
    }

    fn insert(rows: &mut Option<Box<Self>>, index: usize) {
        let revisions = rows.get_or_insert_with(Box::default);
        let position = revisions.front + index;
        if revisions.positions.back().map_or(true, |&last| last < position) {
            revisions.positions.push_back(position);
        } else {
            let slot = revisions.search(index).unwrap_err();
            revisions.positions.insert(slot, position);
        }
    }

    fn remove(rows: &mut Option<Box<Self>>, index: usize) {
        let revisions = rows.as_mut().unwrap();
        let slot = revisions.search(index).unwrap();
        revisions.positions.remove(slot);
        if revisions.positions.is_empty() { *rows = None; }
    }

    fn next(&self, start: usize) -> Option<usize> {
        let slot = self.search(start).unwrap_or_else(|slot| slot);
        self.positions.get(slot).map(|position| position - self.front)
    }

    fn growth(rows: &Option<Box<Self>>, additional: usize) -> u64 {
        if additional == 0 { return 0; }
        let (used, capacity) = rows.as_ref().map_or((0, 0), |rows| (rows.positions.len(), rows.positions.capacity()));
        let needed = used + additional;
        if needed <= capacity { return 0; }
        // Reserve the new allocation while the old buffer is still charged.
        let positions = (needed + 1).next_power_of_two().max(if capacity == 0 { 8 } else {
            capacity.next_power_of_two() * 2
        });
        (positions * size_of::<usize>() + if capacity == 0 { size_of::<Self>() } else { 0 }) as u64
    }
}

#[derive(Default)]
struct InheritedRevisionRows {
    entries: VecDeque<(std::cmp::Reverse<i64>, usize)>,
}

impl InheritedRevisionRows {
    fn allocation_bytes(&self) -> usize {
        let capacity = self.entries.capacity();
        size_of::<Self>() + if capacity == 0 { 0 } else {
            capacity.next_power_of_two() * size_of::<(i64, usize)>()
        }
    }

    fn update(index: &mut Option<Box<Self>>, owners: &[i64], position: usize, insert: bool) {
        if owners.is_empty() { return; }
        let rows = index.get_or_insert_with(Box::default);
        for &owner in owners {
            let key = (std::cmp::Reverse(owner), position);
            let slot = rows.entries.partition_point(|entry| *entry < key);
            if insert {
                rows.entries.insert(slot, key);
            } else {
                debug_assert_eq!(rows.entries.get(slot), Some(&key));
                rows.entries.remove(slot);
            }
        }
    }

    fn next(&self, owner: i64, start: usize) -> Option<usize> {
        let owner = std::cmp::Reverse(owner);
        let slot = self.entries.partition_point(|entry| *entry < (owner, start));
        self.entries.get(slot).filter(|entry| entry.0 == owner).map(|entry| entry.1)
    }

    fn growth(index: &Option<Box<Self>>, additional: usize) -> u64 {
        if additional == 0 { return 0; }
        let (used, capacity) = index.as_ref().map_or((0, 0), |rows| (rows.entries.len(), rows.entries.capacity()));
        let needed = used + additional;
        if needed <= capacity { return 0; }
        let slots = (needed + 1).next_power_of_two().max(if capacity == 0 { 8 } else {
            capacity.next_power_of_two() * 2
        });
        (slots * size_of::<(i64, usize)>() + if index.is_none() { size_of::<Self>() } else { 0 }) as u64
    }
}

impl RowCharge {
    fn release_empty_inherited_revisions(&mut self) {
        if self.inherited_revisions.as_ref().map_or(false, |rows| rows.entries.is_empty()) {
            self.inherited_revisions = None;
        }
    }

    fn for_row(row: &Row) -> Self {
        let (terminal_cells, terminal_items) = row.terminal_pending();
        Self {
            bytes: row.bytes(),
            terminal_cells,
            terminal_items,
            trimmed_wraps: usize::from(row.soft && row.trimmed_wrap_padding()),
            pending_units: row.pending_units(),
            pending_tabs: usize::from(row.has_pending_tab_context()),
            revisions: None,
            inherited_revisions: None,
            cell_capacity: row.cells.capacity() as u64,
        }
    }

    fn include(&mut self, row: &Row) {
        let row = Self::for_row(row);
        self.bytes += row.bytes;
        self.terminal_cells += row.terminal_cells;
        self.terminal_items += row.terminal_items;
        self.trimmed_wraps += row.trimmed_wraps;
        self.pending_units += row.pending_units;
        self.pending_tabs += row.pending_tabs;
        self.cell_capacity += row.cell_capacity;
    }

    fn exclude(&mut self, row: &Row) {
        let row = Self::for_row(row);
        self.bytes -= row.bytes;
        self.terminal_cells -= row.terminal_cells;
        self.terminal_items -= row.terminal_items;
        self.trimmed_wraps -= row.trimmed_wraps;
        self.pending_units -= row.pending_units;
        self.pending_tabs -= row.pending_tabs;
        self.cell_capacity -= row.cell_capacity;
    }

    fn insert_revision(&mut self, index: usize) {
        RevisionRows::insert(&mut self.revisions, index);
    }

    fn remove_revision(&mut self, index: usize) {
        RevisionRows::remove(&mut self.revisions, index);
    }
}

impl Scrollback {
    pub(super) fn new(retained: usize) -> Self {
        Self {
            rows: VecDeque::with_capacity(retained),
            charge: RowCharge::default(),
            index: None,
            open_recording_line: None,
            before_recording_tail: None,
            unchanged_from: 0,
            before_tail_unchanged_from: 0,
            screen_boundary: None,
            reflow_boundaries: Vec::new(),
            recording_origin: 0,
            recording_ends: RecordingEnds::new(retained),
            #[cfg(test)]
            indexed_rows: 0,
            #[cfg(test)]
            row_visits: std::cell::Cell::new(0),
        }
    }

    pub(super) fn recording_index_required(retained: usize) -> usize { RecordingEnds::required(retained) }

    pub(super) fn owned_bytes(&self, retained: usize) -> u64 {
        (super::row_ring_bytes(&self.rows) + self.charge.bytes + self.reflow_boundaries.capacity() * size_of::<RecordingBoundary>()) as u64
            + (self.recording_ends.tree.len() * size_of::<u32>()) as u64
            + self.index.as_ref().map_or(0, |_| Archive::required(retained))
            + self.charge.revisions.as_ref().map_or(0, |revisions| {
                revisions.allocation_bytes() as u64
            })
            + self.charge.inherited_revisions.as_ref().map_or(0, |revisions| revisions.allocation_bytes() as u64)
    }

    pub(super) fn revision_growth(&self, additional: usize) -> u64 {
        RevisionRows::growth(&self.charge.revisions, additional)
    }

    pub(super) fn reserve_revision_indexes(&mut self, rows: usize, owners: usize) {
        if rows != 0 {
            self.charge.revisions.get_or_insert_with(Box::default).positions.reserve(rows);
        }
        if owners != 0 {
            self.charge.inherited_revisions.get_or_insert_with(Box::default).entries.reserve(owners);
        }
    }

    pub(super) fn inherited_revision_growth(&self, additional: usize) -> u64 {
        InheritedRevisionRows::growth(&self.charge.inherited_revisions, additional)
    }

    pub(super) fn pending_units(&self) -> u64 { self.charge.pending_units }
    pub(super) fn terminal_pending(&self) -> (u64, usize) { (self.charge.terminal_cells, self.charge.terminal_items) }

    // Only submission flags change here. Row storage, text and display indexes stay valid.
    pub(super) fn edit_terminal_pending(&mut self, rows: usize, mut follows_pending: bool, mut edit: impl FnMut(&mut Row, i64)) {
        let mut remaining = self.charge.terminal_items;
        let mut continuation = self.rows.front().map(|row| row.logical.id);
        for row in self.rows.iter_mut().take(rows) {
            if remaining == 0 && !follows_pending { break; }
            let line = continuation.unwrap_or(row.id);
            continuation = row.soft.then_some(line);
            let (cells, items) = row.terminal_pending();
            // A soft-wrapped row without pending items can still position later
            // output on the same line, including a continuation on screen.
            if items == 0 {
                if follows_pending { edit(row, line); }
                follows_pending &= row.soft;
                continue;
            }
            follows_pending = row.soft;
            remaining -= items;
            edit(row, line);
            let (next_cells, next_items) = row.terminal_pending();
            self.charge.terminal_cells = self.charge.terminal_cells - cells + next_cells;
            self.charge.terminal_items = self.charge.terminal_items - items + next_items;
        }
    }

    pub(super) fn terminal_continuation(&self) -> Option<i64> {
        if !self.rows.back()?.soft { return None; }
        let start = self.line_start(self.rows.len() - 1);
        let head = &self.rows[start];
        Some(if start == 0 { head.logical.id } else { head.id })
    }
    pub(super) fn has_pending_tabs(&self) -> bool { self.charge.pending_tabs != 0 }
    pub(super) fn may_revise_submitted_text(&self) -> bool { self.charge.revisions.is_some() }
    pub(super) fn cell_capacity(&self) -> u64 { self.charge.cell_capacity }

    pub(super) fn first_revised_line(&self) -> Option<usize> {
        self.revised_lines().next()
    }

    pub(super) fn revised_lines(&self) -> impl Iterator<Item = usize> + '_ {
        self.charge.revisions.iter().flat_map(|revisions| {
            revisions.positions.iter().map(|position| self.line_start(position - revisions.front))
        })
    }

    pub(super) fn revised_rows_from(&self, start: usize) -> impl Iterator<Item = &Row> {
        self.charge.revisions.iter().flat_map(move |revisions| {
            let slot = revisions.search(start).unwrap_or_else(|slot| slot);
            revisions.positions.range(slot..).map(move |position| &self[position - revisions.front])
        })
    }

    pub(super) fn next_revision_row(&self, start: usize) -> Option<usize> {
        self.charge.revisions.as_ref()?.next(start)
    }

    pub(super) fn next_inherited_revision_row(&self, owner: i64, start: usize) -> Option<usize> {
        self.charge.inherited_revisions.as_ref()?.next(owner, self.recording_origin + start)
            .map(|position| position - self.recording_origin)
    }

    pub(super) fn first_revision_continues_front_recording(&self) -> bool {
        self.first_revised_line().map_or(false, |first| self.recording_fragment_reaches_front(first))
    }

    pub(super) fn front_recording_reaches_screen(&self) -> bool {
        let last = match self.len().checked_sub(1) { Some(last) => last, None => return true };
        self[last].recording_continues() && self.recording_fragment_reaches_front(self.line_start(last))
    }

    fn recording_fragment_reaches_front(&self, mut first: usize) -> bool {
        while let Some(previous) = first.checked_sub(1) {
            if !self[previous].has_pending_recording_split() { return false; }
            first = self.line_start(previous);
        }
        true
    }

    pub(super) fn open_line_start(&self) -> Option<usize> {
        let last = match self.len().checked_sub(1) { Some(last) => last, None => return Some(0) };
        self.get(last).filter(|row| row.soft).map(|_| self.line_start(last))
    }

    pub(super) fn pending_split_before(&self, end: usize) -> Option<usize> {
        let last = end.checked_sub(1)?;
        let row = self.get(last)?;
        // A pending split is a hard display boundary. The last wrapped
        // display line can archive more fragments after that boundary.
        if row.soft {
            let boundary = self.line_start(last).checked_sub(1)?;
            self.get(boundary).filter(|row| row.has_pending_recording_split()).map(|_| boundary)
        } else {
            row.has_pending_recording_split().then_some(last)
        }
    }

    pub(super) fn open_recording_line(&mut self) -> Option<OpenRecordingLine> {
        // Partial scrolling can revisit the screen end of this archived line
        // without changing any of its archived fragments.
        if let Some(line) = self.open_recording_line { return Some(line); }
        if self.is_empty() { return None; }
        let first = self.open_line_start()?;
        let line = OpenRecordingLine { first, ..OpenRecordingLine::default() };
        self.finish_open_recording_line(line, first, first);
        self.open_recording_line
    }

    pub(super) fn cache_fixed_open_prefix(&mut self, prefix: std::ops::Range<usize>) {
        if self.open_line_start() != Some(prefix.start) { return; }
        // The displaced range started after this submitted prefix; only its
        // first row was marked shortened after the scroll.
        let mut line = OpenRecordingLine {
            first: prefix.start,
            pending: true,
            recorded: true,
            eligible: true,
            ..OpenRecordingLine::default()
        };
        line.comparison.layout |= RecordingLineComparison::SHORTENED;
        self.finish_open_recording_line(line, prefix.end, (prefix.start + 1).min(prefix.end));
    }

    fn finish_open_recording_line(&mut self, mut line: OpenRecordingLine, from: usize, mut unchanged_from: usize) {
        let last = self.len() - 1;
        for (offset, row) in self.iter_from(from).take(last.saturating_sub(from)).enumerate() {
            let before = line;
            line.include(from + offset, row);
            if line != before { unchanged_from = from + offset + 1; }
        }
        self.before_recording_tail = (from <= last || line.first < last).then_some(line);
        self.before_tail_unchanged_from = unchanged_from;
        if from <= last {
            let before = line;
            line.include(last, &self[last]);
            if line != before { unchanged_from = last + 1; }
        }
        self.unchanged_from = unchanged_from;
        self.open_recording_line = Some(line);
    }

    pub(super) fn line_start(&self, mut index: usize) -> usize {
        // Saturation lets very long lines use the same row storage. Removed
        // prefixes need no updates because the jump is clipped to retention.
        while index != 0 {
            let preceding = self.get(index).unwrap().archived_preceding_soft;
            index = index.saturating_sub(usize::from(preceding));
            if preceding < u16::MAX { break; }
        }
        index
    }

    fn next_soft_distance(row: &Row) -> u16 {
        if row.soft { row.archived_preceding_soft.saturating_add(1) } else { 0 }
    }

    pub(super) fn open_split_recording_start(&self) -> usize {
        self.recording_ends.last_before(self.recording_origin + self.rows.len())
            .map_or(0, |end| end - self.recording_origin + 1)
    }

    pub(super) fn len(&self) -> usize { self.rows.len() }
    pub(super) fn is_empty(&self) -> bool { self.rows.is_empty() }
    pub(super) fn has_trimmed_wraps(&self) -> bool { self.charge.trimmed_wraps != 0 }
    pub(super) fn reserve_rows(&mut self, additional: usize) { self.rows.reserve(additional); }

    pub(super) fn capacity(&self) -> usize { self.rows.capacity() }

    pub(super) fn get(&self, index: usize) -> Option<&Row> {
        #[cfg(test)]
        self.count_row_visit();
        self.rows.get(index)
    }

    pub(super) fn back(&self) -> Option<&Row> {
        self.len().checked_sub(1).and_then(|index| self.get(index))
    }

    pub(super) fn iter(&self) -> impl DoubleEndedIterator<Item = &Row> + ExactSizeIterator + Clone {
        self.iter_from(0)
    }

    fn iter_from(&self, start: usize) -> impl DoubleEndedIterator<Item = &Row> + ExactSizeIterator + Clone {
        let rows = self.rows.range(start..);
        #[cfg(test)]
        let rows = rows.inspect(|_| self.count_row_visit());
        rows
    }

    #[cfg(test)]
    fn count_row_visit(&self) {
        self.row_visits.set(self.row_visits.get() + 1);
    }

    pub(super) fn revision_units(&self, revisable_tail: bool) -> u64 {
        let submitted_units = |row: &Row| {
            if row.has_submission() && row.fully_submitted() { row.potential_units() } else { 0 }
        };
        if !self.may_revise_submitted_text() {
            return if revisable_tail {
                self.iter().rev().take_while(|row| row.soft).map(submitted_units).sum()
            } else {
                0
            };
        }
        let mut total = 0;
        let mut line_units = 0;
        let mut revised = false;
        for row in self.iter() {
            line_units += submitted_units(row);
            revised |= row.may_revise_submitted_text();
            if !row.soft {
                if revised { total += line_units; }
                line_units = 0;
                revised = false;
            }
        }
        if revised || revisable_tail { total += line_units; }
        total
    }

    pub(super) fn index_is_current(&self) -> bool {
        self.index.as_ref().map_or(false, |index| index.count() == self.rows.len())
    }

    // Retirement can change the submitted state of every row in a wrapped
    // prefix. Rebuild its summary during that same ordered traversal so that
    // bringing its tail back onto the screen does not read the prefix again.
    pub(super) fn include_retired_edit(&mut self, index: usize, running: &mut Option<RecordingBoundary>) {
        let row = match self.rows.get(index) {
            Some(row) if row.soft => row,
            _ => { *running = None; return; }
        };
        if !running.as_ref().map_or(false, |b| b.len == index) {
            *running = None;
            if index > 0 && self.rows[index - 1].soft { return; }
            *running = Some(RecordingBoundary {
                len: index, line: OpenRecordingLine { first: index, ..Default::default() },
                unchanged_from: index, before_tail: None, before_tail_unchanged_from: index,
            });
        }
        if let Some(boundary) = running {
            boundary.before_tail = Some(boundary.line);
            boundary.before_tail_unchanged_from = boundary.unchanged_from;
            boundary.line.include(index, row);
            boundary.len = index + 1;
            if boundary.before_tail != Some(boundary.line) { boundary.unchanged_from = boundary.len; }
            if self.rows.get(boundary.len).map_or(false, |next| !next.soft) {
                self.screen_boundary = Some(*boundary);
            }
        }
    }

    pub(super) fn remember_screen_boundary(&mut self) {
        if let Some(line) = self.open_recording_line {
            self.screen_boundary = Some(RecordingBoundary {
                len: self.len(), line, unchanged_from: self.unchanged_from,
                before_tail: self.before_recording_tail,
                before_tail_unchanged_from: self.before_tail_unchanged_from,
            });
        }
    }

    fn extend_open_summary(&mut self, index: usize, row: &Row) {
        if let Some(line) = &mut self.open_recording_line {
            self.before_recording_tail = Some(*line);
            self.before_tail_unchanged_from = self.unchanged_from;
            line.include(index, row);
            if Some(*line) != self.before_recording_tail { self.unchanged_from = index + 1; }
        }
    }

    pub(super) fn push(&mut self, mut row: Row) {
        if row.soft {
            self.extend_open_summary(self.rows.len(), &row);
        } else {
            // Removing this hard line exposes the preceding soft line again,
            // even if a height change stops partway through its earlier transfer.
            self.remember_screen_boundary();
            self.open_recording_line = None;
        }
        row.archived_preceding_soft = self.rows.back().map_or(0, Self::next_soft_distance);
        if !row.recording_continues() { self.recording_ends.set(self.recording_origin + self.rows.len(), true); }
        if row.may_revise_submitted_text() { self.charge.insert_revision(self.rows.len()); }
        InheritedRevisionRows::update(&mut self.charge.inherited_revisions, row.inherited_scroll_revisions(),
            self.recording_origin + self.rows.len(), true);
        self.charge.include(&row);
        self.rows.push_back(row);
    }

    pub(super) fn pop_front(&mut self, first_screen_row: Option<&mut Row>) -> Option<Row> {
        let row = self.rows.pop_front()?;
        self.before_recording_tail = None;
        self.screen_boundary = self.screen_boundary.and_then(|boundary| boundary.evict_front(&row, self.rows.front()));
        self.unchanged_from = self.rows.len();
        self.before_tail_unchanged_from = self.unchanged_from;
        self.recording_ends.set(self.recording_origin, false);
        self.recording_origin += 1;
        if let Some(line) = &mut self.open_recording_line {
            line.last_submission_end = line.last_submission_end.and_then(|end| NonZeroUsize::new(end.get() - 1));
            // If eviction removes the first mismatch, keep the summary
            // conservative until the next rebuild. The original comparison
            // remains usable, but no unchanged prefix can be skipped.
            line.first_nonmatching = line.first_nonmatching.and_then(|row| NonZeroUsize::new((row.get() - 1).max(1)));
            if line.first != 0 {
                line.first -= 1;
            } else if row.has_pending_recording() || row.finalized_recording()
                || !self.rows.front().map_or(false, |next| row.excluded == next.excluded
                    && (row.has_no_recorded_text() || !next.has_no_recorded_text()))
            {
                // Otherwise the next row still provides the removed row's
                // eligible and submitted flags, and the comparison is intact.
                self.open_recording_line = None;
            }
        }
        if let Some(index) = &mut self.index {
            index.remove_front(row.logical.id);
        }
        self.charge.exclude(&row);
        if row.may_revise_submitted_text() { self.charge.remove_revision(0); }
        if let Some(revisions) = &mut self.charge.revisions { revisions.front += 1; }
        InheritedRevisionRows::update(&mut self.charge.inherited_revisions, row.inherited_scroll_revisions(),
            self.recording_origin - 1, false);
        self.charge.release_empty_inherited_revisions();
        if self.index.as_ref().map_or(true, |index| index.count() == 0) {
            // Once the predecessor is gone, indexing starts at the surviving offset.
            if let Some(next) = self.rows.front_mut().or(first_screen_row) {
                next.start_after(row.retiring_continuation());
            }
        }
        Some(row)
    }

    pub(super) fn pop_back(&mut self) -> Option<Row> {
        let row = self.rows.pop_back()?;
        self.recording_ends.set(self.recording_origin + self.rows.len(), false);
        // Growing the screen transfers the tail back intact. Its predecessor's
        // cached comparison is still valid while that same line remains open.
        let len = self.rows.len();
        let rebuilt = if self.reflow_boundaries.last().map_or(false, |b| b.len == len + self.recording_origin) {
            self.reflow_boundaries.pop().and_then(|boundary| boundary.after_eviction(self.recording_origin))
        } else { None };
        if let Some(boundary) = self.screen_boundary.filter(|boundary| boundary.len == len).or(rebuilt) {
            self.screen_boundary = None;
            self.open_recording_line = Some(boundary.line);
            self.unchanged_from = boundary.unchanged_from;
            self.before_recording_tail = boundary.before_tail;
            self.before_tail_unchanged_from = boundary.before_tail_unchanged_from;
        } else {
            if len < self.unchanged_from {
                self.open_recording_line = self.open_recording_line.and(self.before_recording_tail.take());
                self.unchanged_from = self.before_tail_unchanged_from.min(len);
            }
            self.before_recording_tail = self.open_recording_line.filter(|_| len > self.unchanged_from);
            self.before_tail_unchanged_from = self.unchanged_from;
        }
        self.open_recording_line = self.open_recording_line.filter(|line| line.first < len && self.rows.back().map_or(false, |last| last.soft));
        if let Some(index) = &mut self.index {
            if index.count() > self.rows.len() {
                index.remove_back(row.logical.id);
            }
        }
        self.charge.exclude(&row);
        if row.may_revise_submitted_text() { self.charge.remove_revision(self.rows.len()); }
        InheritedRevisionRows::update(&mut self.charge.inherited_revisions, row.inherited_scroll_revisions(),
            self.recording_origin + self.rows.len(), false);
        self.charge.release_empty_inherited_revisions();
        Some(row)
    }

    pub(super) fn clear(&mut self, first_screen_row: Option<&mut Row>) {
        if let Some(next) = first_screen_row {
            // Only the last logical line can continue onto the active screen.
            let indexed = self.index.as_ref().map_or(0, Archive::count);
            let mut first = self.rows.len();
            while first > indexed && self.rows[first - 1].soft {
                first -= 1;
            }
            let mut prior = first.checked_sub(1).map(|index| after(&self.rows[index]));
            for row in self.rows.range_mut(first..) {
                if let Some(prior) = prior { row.start_after(prior); }
                prior = Some(row.retiring_continuation());
            }
            if let Some(prior) = prior { next.start_after(prior); }
        }
        self.rows.clear();
        self.reflow_boundaries = Vec::new();
        self.screen_boundary = None;
        self.recording_origin = 0;
        self.recording_ends.tree.fill(0);
        self.index = None;
        self.open_recording_line = None;
        self.charge = RowCharge::default();
    }

    pub(super) fn replace(&mut self, mut rows: VecDeque<Row>, recording: bool) {
        self.charge = RowCharge::default();
        let mut preceding = 0;
        self.recording_origin = 0;
        self.recording_ends.tree.fill(0);
        // Reflow replaces the row IDs and widths. Rebuild the summary from
        // the new open tail while indexing its rows for the first time.
        self.reflow_boundaries.clear();
        self.screen_boundary = None;
        self.open_recording_line = None;
        self.before_recording_tail = None;
        self.unchanged_from = 0;
        self.before_tail_unchanged_from = 0;
        for (index, row) in rows.iter_mut().enumerate() {
            if !row.recording_continues() { self.recording_ends.set(index, true); }
            row.archived_preceding_soft = preceding;
            preceding = Self::next_soft_distance(row);
            if row.may_revise_submitted_text() { self.charge.insert_revision(index); }
            InheritedRevisionRows::update(&mut self.charge.inherited_revisions, row.inherited_scroll_revisions(), index, true);
            self.charge.include(row);
            if recording && row.soft {
                if self.open_recording_line.is_none() {
                    self.open_recording_line = Some(OpenRecordingLine { first: index, ..Default::default() });
                    self.unchanged_from = index;
                }
                self.extend_open_summary(index, row);
            } else if let Some(line) = self.open_recording_line.take() {
                let boundary = RecordingBoundary {
                    len: index, line, unchanged_from: self.unchanged_from,
                    before_tail: self.before_recording_tail, before_tail_unchanged_from: self.before_tail_unchanged_from,
                };
                // A short line is cheap to reconstruct. Every longer prefix
                // remains addressable even with unrelated lines on both sides.
                if index - line.first >= 32 { self.reflow_boundaries.push(boundary); }
                self.screen_boundary = Some(boundary);
            }
        }
        self.rows = rows;
        self.index = None;
    }

    pub(super) fn edit<T>(&mut self, index: usize, edit: impl FnOnce(&mut Row) -> T) -> T {
        self.edit_row(index, None, edit)
    }

    pub(super) fn release_inherited_revision(&mut self, index: usize, owner: i64) {
        self.edit_row(index, Some(owner), |row| row.release_inherited_revision(owner));
    }

    fn edit_row<T>(&mut self, index: usize, remove_owner: Option<i64>, edit: impl FnOnce(&mut Row) -> T) -> T {
        #[cfg(test)]
        self.count_row_visit();
        let absolute = self.recording_origin + index;
        if self.reflow_boundaries.last().map_or(false, |boundary| absolute < boundary.len) {
            self.reflow_boundaries.truncate(self.reflow_boundaries.partition_point(|b| b.len <= absolute));
        }
        if self.screen_boundary.map_or(false, |boundary| index < boundary.len) { self.screen_boundary = None; }
        let at_tail = index + 1 == self.rows.len();
        let row = &mut self.rows[index];
        let soft = row.soft;
        let continues = row.recording_continues();
        let revised = row.may_revise_submitted_text();
        let position = self.recording_origin + index;
        let inherited = remove_owner.is_none().then(|| row.inherited_scroll_revisions().to_vec());
        let cached = self.open_recording_line.filter(|line| index + 1 >= line.first);
        let recording_state = |row: &Row| {
            let pending = row.has_pending_recording();
            (row.has_no_recorded_text(), row.has_recorded_content(), row.finalized_recording(), row.excluded,
                row.separates_submissions(),
                pending.then(|| row.compare_submission(row.recording_end(true))))
        };
        let prior_recording = cached.map(|_| recording_state(row));
        self.charge.exclude(row);
        let result = edit(row);
        self.charge.include(row);
        if prior_recording.map_or(false, |prior| prior != recording_state(row) || soft != row.soft) {
            self.unchanged_from = index + 1;
            self.open_recording_line = self.before_recording_tail.filter(|_| at_tail && soft && row.soft).map(|mut line| {
                line.include(index, row);
                line
            });
        }
        match (revised, row.may_revise_submitted_text()) {
            (false, true) => self.charge.insert_revision(index),
            (true, false) => self.charge.remove_revision(index),
            _ => {}
        }
        if let Some(owner) = remove_owner {
            InheritedRevisionRows::update(&mut self.charge.inherited_revisions, &[owner], position, false);
            self.charge.release_empty_inherited_revisions();
        } else if let Some(inherited) = inherited.filter(|prior| prior != row.inherited_scroll_revisions()) {
            InheritedRevisionRows::update(&mut self.charge.inherited_revisions, &inherited, position, false);
            InheritedRevisionRows::update(&mut self.charge.inherited_revisions, row.inherited_scroll_revisions(), position, true);
            self.charge.release_empty_inherited_revisions();
        }
        match (continues, row.recording_continues()) {
            (true, false) => { self.recording_ends.set(self.recording_origin + index, true); }
            (false, true) => { self.recording_ends.set(self.recording_origin + index, false); }
            _ => {}
        }
        if soft != row.soft {
            let mut preceding = Self::next_soft_distance(row);
            for next in self.rows.range_mut(index + 1..) {
                if next.archived_preceding_soft == preceding { break; }
                next.archived_preceding_soft = preceding;
                preceding = Self::next_soft_distance(next);
            }
        }
        result
    }

    pub(super) fn edit_content<T>(&mut self, index: usize, edit: impl FnOnce(&mut Row) -> T) -> T {
        // This row and its successors can have different proofs and offsets.
        // Keep the indexed prefix available for the next preparation.
        if let Some(archive) = &mut self.index {
            while archive.count() > index {
                archive.remove_back(self.rows[archive.count() - 1].logical.id);
            }
        }
        self.edit(index, |row| {
            let result = edit(row);
            row.refresh_plain();
            result
        })
    }

    // These edits change cached text or recording bookkeeping, not history proofs.
    pub(super) fn edit_rows(&mut self, reverse: bool, mut edit: impl FnMut(&mut Row)) {
        let len = self.rows.len();
        for offset in 0..len {
            let index = if reverse { len - 1 - offset } else { offset };
            self.edit(index, &mut edit);
        }
    }

    pub(super) fn index_rows(&mut self, maximum: usize) {
        let archive = match &mut self.index {
            Some(archive) => archive,
            None => return,
        };
        let indexed = archive.count();
        if indexed == self.rows.len() || maximum == 0 {
            return;
        }
        let mut prior = indexed.checked_sub(1).map(|i| after(&self.rows[i]));
        for row in self.rows.range_mut(indexed..).take(maximum) {
            let before = row.bytes();
            prior = Some(normalize(row, prior));
            self.charge.bytes = self.charge.bytes - before + row.bytes();
            archive.append(row.logical.id, whole(row, archive.bases));
            #[cfg(test)]
            { self.indexed_rows += 1; }
        }
    }
}

impl Index<usize> for Scrollback {
    type Output = Row;

    fn index(&self, index: usize) -> &Self::Output {
        self.get(index).expect("scrollback row index out of bounds")
    }
}

struct Archive {
    capacity: usize,
    tree: Vec<HistoryProof>,
    lines: HashMap<i64, (u64, u64)>,
    head: u64,
    tail: u64,
    page: HashMap<i64, (usize, usize)>,
    bases: [u64; 2],
}

impl Archive {
    pub(super) fn required(limit: usize) -> u64 {
        let tree = 2 * limit.next_power_of_two() * size_of::<HistoryProof>();
        // Both maps reserve their maximum entry counts on creation.
        (tree + limit * 96 + 512 * 96) as u64
    }

    fn new(limit: usize, bases: [u64; 2]) -> Self {
        let capacity = limit.next_power_of_two();
        Self {
            capacity,
            tree: vec![HistoryProof::EMPTY; capacity * 2],
            lines: HashMap::with_capacity(limit),
            head: 0,
            tail: 0,
            page: HashMap::with_capacity(512),
            bases,
        }
    }

    fn count(&self) -> usize {
        (self.tail - self.head) as usize
    }

    fn append(&mut self, line: i64, proof: HistoryProof) {
        self.lines
            .entry(line)
            .and_modify(|bounds| bounds.1 = self.tail)
            .or_insert((self.tail, self.tail));
        let mut leaf = self.capacity + self.slot(self.tail);
        self.tree[leaf] = proof;
        self.tail += 1;
        while leaf > 1 {
            leaf /= 2;
            self.tree[leaf] = self.tree[leaf * 2].append(self.tree[leaf * 2 + 1]);
        }
    }

    pub(super) fn remove_front(&mut self, line: i64) {
        if self.head == self.tail {
            return;
        }
        self.head += 1;
        let bounds = self
            .lines
            .get_mut(&line)
            .expect("indexed history line is present");
        if bounds.1 < self.head {
            self.lines.remove(&line);
        } else {
            bounds.0 = self.head;
        }
    }

    fn remove_back(&mut self, line: i64) {
        self.tail -= 1;
        let bounds = self.lines.get_mut(&line).expect("indexed history line is present");
        if bounds.0 == self.tail {
            self.lines.remove(&line);
        } else {
            bounds.1 = self.tail - 1;
        }
    }

    fn slot(&self, index: u64) -> usize {
        index as usize & (self.capacity - 1)
    }

    fn archived_proof(&self, start: usize, end: usize) -> HistoryProof {
        let first = self.slot(self.head + start as u64);
        let count = end - start;
        let contiguous = count.min(self.capacity - first);
        let proof = self.query(first, first + contiguous);
        proof.append(self.query(0, count - contiguous))
    }

    fn query(&self, mut start: usize, mut end: usize) -> HistoryProof {
        let mut left = HistoryProof::EMPTY;
        let mut right = HistoryProof::EMPTY;
        start += self.capacity;
        end += self.capacity;
        while start < end {
            if start & 1 != 0 {
                left = left.append(self.tree[start]);
                start += 1;
            }
            if end & 1 != 0 {
                end -= 1;
                right = self.tree[end].append(right);
            }
            start /= 2;
            end /= 2;
        }
        left.append(right)
    }
}

type Prior = RowContinuation;

fn normalize(row: &mut Row, prior: Option<Prior>) -> Prior {
    if let Some(prior) = prior { row.start_after(prior); }
    row.refresh_plain();
    after(row)
}

fn after(row: &Row) -> Prior {
    row.continuation()
}

fn whole(row: &Row, bases: [u64; 2]) -> HistoryProof {
    let proof = fragment(row, bases, 0, row.plain.len());
    if row.soft {
        proof
    } else {
        proof.append(HistoryProof::text(bases, &[10], 0))
    }
}

fn fragment(row: &Row, bases: [u64; 2], from: usize, to: usize) -> HistoryProof {
    let mut revision = 0;
    let mut offset = 0;
    if from < to {
        // The requested UTF-16 end bounds the walk, including on styled rows
        // with cells beyond the last retained character.
        let mut items = row.display_items();
        while offset < to {
            let item = items.next().expect("history text has a stored row item");
            offset += item.text.len();
            if offset > from {
                revision = revision.max(item.revision);
            }
        }
    }
    HistoryProof::text(bases, &row.plain[from..to], revision)
}

impl Model {
    fn prepared_history_index(&self) -> Result<&Archive, i32> {
        self.history.index.as_ref().filter(|index| index.count() == self.history.len()).ok_or(BUSY)
    }

    pub fn history_slice(
        &self,
        index: usize,
        from: usize,
        to: usize,
        kind: u32,
        bytes: u32,
        json: u32,
    ) -> Result<HistorySlice, i32> {
        let row = self.history_row(index)?;
        let text = row.plain.get(from..to).ok_or(1)?;
        let mut result = HistorySlice {
            start: from as u32,
            end: from as u32,
            ..HistorySlice::default()
        };
        match kind {
            PREFIX => {
                clusters(row, from, to, |start, end, size| {
                    let serialized = if json == u32::MAX {
                        0
                    } else {
                        json_cost(&text[start..end])
                    };
                    if size > bytes - result.bytes || serialized > json - result.json {
                        return false;
                    }
                    result.end = (from + end) as u32;
                    result.bytes += size;
                    result.json += serialized;
                    result.clusters += 1;
                    true
                });
            }
            SUFFIX => {
                let total = char::decode_utf16(text.iter().copied())
                    .map(|character| {
                        character.unwrap_or(char::REPLACEMENT_CHARACTER).len_utf8() as u32
                    })
                    .sum::<u32>();
                result.bytes = total;
                result.end = to as u32;
                if total > bytes {
                    clusters(row, from, to, |_, end, size| {
                        result.bytes -= size;
                        result.start = (from + end) as u32;
                        result.bytes > bytes
                    });
                }
            }
            OVERLAP => {
                clusters(row, from, to, |start, end, _| {
                    if start >= bytes as usize {
                        return false;
                    }
                    result.end = (from + end) as u32;
                    true
                });
            }
            _ => return Err(1),
        }
        Ok(result)
    }

    pub fn history_required(&self) -> u64 {
        let index = if self.history.index.is_none() {
            Archive::required(self.retained)
        } else {
            0
        };
        let indexed = self.history.index.as_ref().map_or(0, Archive::count);
        let text = self
            .history
            .iter_from(indexed)
            .take(BUILD_ROWS)
            .chain(self.normal_rows())
            .filter(|row| row.dirty())
            .map(Row::plain_growth_bound)
            .sum::<u64>();
        self.quota + index + text
    }

    pub fn prepare_history(&mut self, bases: [u64; 2], allow_build: bool) -> Result<usize, i32> {
        let indexed = self.history.index.as_ref().map_or(0, Archive::count);
        if !allow_build && self.history.len().saturating_sub(indexed) > 512 {
            return Err(BUSY);
        }
        if self.history_required() > self.limit {
            return Err(5);
        }
        let archive = self
            .history
            .index
            .get_or_insert_with(|| Archive::new(self.retained, bases));
        if archive.bases != bases {
            return Err(1);
        }
        self.history.index_rows(BUILD_ROWS);
        let archive = self.history.index.as_mut().unwrap();
        if archive.count() < self.history.rows.len() {
            self.update_accounting();
            return Err(BUSY);
        }
        let mut prior = self.history.rows.back().map(|row| after(row));
        archive.page.clear();
        let page = self
            .parked
            .as_mut()
            .map_or(&mut self.screen, |parked| &mut parked.screen);
        for (index, row) in page.iter_mut().enumerate() {
            prior = Some(normalize(row, prior));
            archive
                .page
                .entry(row.logical.id)
                .and_modify(|bounds| bounds.1 = index)
                .or_insert((index, index));
        }
        let count = self.history.len() + page.len();
        self.update_accounting();
        Ok(count)
    }

    fn normal_rows(&self) -> std::collections::vec_deque::Iter<'_, Row> {
        self.parked
            .as_ref()
            .map_or(&self.screen, |parked| &parked.screen)
            .iter()
    }

    fn history_row(&self, index: usize) -> Result<&Row, i32> {
        if index < self.history.len() {
            self.history.get(index)
        } else {
            self.parked
                .as_ref()
                .map_or(&self.screen, |parked| &parked.screen)
                .get(index - self.history.len())
        }
        .ok_or(1)
    }

    fn history_len(&self) -> usize { self.history.len() + self.normal_rows().len() }

    fn locate(&self, point: HistoryPoint, end: bool) -> Result<(usize, usize), i32> {
        let (mut first, mut last) = self.history_line(point.line)?.ok_or(RANGE_EVICTED)?;
        if point.offset < self.history_row(first)?.logical.utf16 { return Err(RANGE_EVICTED); }
        while first < last {
            let middle = first + (last - first) / 2;
            let row = self.history_row(middle)?;
            let stop = row.logical.utf16 + row.plain.len() as i64;
            if stop < point.offset || (!end && stop == point.offset) { first = middle + 1; }
            else { last = middle; }
        }
        let row = self.history_row(first)?;
        let offset = point.offset.checked_sub(row.logical.utf16).ok_or(RANGE_CHANGED)?;
        if !(0..=row.plain.len() as i64).contains(&offset) { return Err(RANGE_CHANGED); }
        Ok((first, offset as usize))
    }

    fn point_at(&self, row: usize, offset: usize) -> Result<HistoryPoint, i32> {
        Ok(HistoryPoint::at(self.history_row(row)?, offset))
    }

    fn hard_end(&self, row: usize, offset: usize) -> Result<bool, i32> {
        let entry = self.history_row(row)?;
        Ok(row + 1 < self.history_len() && !entry.soft && offset == entry.plain.len())
    }

    fn range_proof(&self, start: HistoryPoint, end: HistoryPoint, hard_end: bool) -> Result<HistoryProof, i32> {
        let (first, from) = self.locate(start, false)?;
        let (last, to) = self.locate(end, true)?;
        if hard_end && !self.hard_end(last, to)? { return Err(RANGE_CHANGED); }
        let bases = self.prepared_history_index()?.bases;
        let newline = || HistoryProof::text(bases, &[10], 0);
        let mut proof = if first > last && start == end {
            HistoryProof::EMPTY
        } else if first > last || first == last && from > to {
            return Err(RANGE_CHANGED);
        } else if first == last {
            self.history_fragment(first, from, to)?
        } else {
            let row = self.history_row(first)?;
            let mut leading = self.history_fragment(first, from, row.plain.len())?;
            if !row.soft { leading = leading.append(newline()); }
            leading.append(self.history_aggregate(first + 1, last)?)
                .append(self.history_fragment(last, 0, to)?)
        };
        if hard_end { proof = proof.append(newline()); }
        Ok(proof)
    }

    fn history_range(&self, start: HistoryPoint, end: HistoryPoint) -> Result<HistoryRange, i32> {
        let (last, to) = self.locate(end, true)?;
        let hard_end = self.hard_end(last, to)?;
        Ok(HistoryRange { start, end, proof: self.range_proof(start, end, hard_end)?, end_boundary: hard_end as u32 })
    }

    fn search_range(&self, start: HistoryPoint, end: HistoryPoint, fixed_end: HistoryPoint) -> Result<HistoryRange, i32> {
        if end != fixed_end { return self.history_range(start, end); }
        Ok(HistoryRange { start, end, proof: self.range_proof(start, end, false)?, end_boundary: 0 })
    }

    pub fn verify_history_range(&self, range: &HistoryRange) -> Result<(), i32> {
        let actual = self.range_proof(range.start, range.end, range.end_boundary != 0)?;
        if actual != range.proof { return Err(RANGE_CHANGED); }
        Ok(())
    }

    fn history_tail(&self, last: usize, end: usize, limit: usize, byte_limit: u32) -> Result<HistoryRange, i32> {
        let (mut first, mut offset, mut bytes) = (last, end, 0);
        for index in (last.saturating_add(1).saturating_sub(limit)..=last).rev() {
            let to = if index == last { end } else { self.history_row(index)?.plain.len() };
            let suffix = self.history_slice(index, 0, to, SUFFIX, byte_limit - bytes, u32::MAX)?;
            if suffix.start == 0 {
                (first, offset, bytes) = (index, 0, bytes + suffix.bytes);
            } else {
                if (suffix.start as usize) < to { (first, offset) = (index, suffix.start as usize); }
                break;
            }
        }
        self.history_range(self.point_at(first, offset)?, self.point_at(last, end)?)
    }

    pub fn read_history_page(&self, requested: Option<&HistoryRange>, position: Option<HistoryPoint>, byte_limit: u32,
        output_budget: u32, fragments: &mut [std::mem::MaybeUninit<HistoryFragmentView>]) -> Result<HistoryPageView, i32>
    {
        let mut page = HistoryPageView::default();
        let count = self.history_len();
        if count == 0 {
            if requested.is_some() { return Err(RANGE_EVICTED); }
            return Ok(page);
        }
        let range = if let Some(range) = requested {
            self.verify_history_range(range)?;
            *range
        } else {
            let end = self.history_row(count - 1)?.plain.len();
            let tail = self.history_tail(count - 1, end, fragments.len(), byte_limit)?;
            if tail.start == tail.end && end != 0 { return Err(RESOURCE); }
            tail
        };
        let start = position.unwrap_or(range.start);
        let (first, offset) = self.locate(start, false)?;
        let (last, end) = self.locate(range.end, true)?;
        let mut bytes = 0;
        let mut serialized = 0;
        page.range = range;
        page.flags = PAGE_HAS_RANGE;
        let first_retained = self.history_row(0)?.logical;
        for index in first..=last {
            let row = self.history_row(index)?;
            let from = if index == first { offset } else { 0 };
            let to = if index == last { end } else { row.plain.len() };
            if page.count as usize == fragments.len() || serialized + FRAGMENT_COST > output_budget {
                if page.count == 0 { return Err(RESOURCE); }
                page.next = HistoryPoint::at(row, from);
                page.flags |= PAGE_HAS_NEXT;
                break;
            }
            let slice = self.history_slice(index, from, to, PREFIX, byte_limit - bytes, output_budget - serialized - FRAGMENT_COST)?;
            let cut = slice.end as usize;
            if cut == from && to != from && page.count == 0 { return Err(RESOURCE); }
            bytes += slice.bytes;
            serialized += slice.json + FRAGMENT_COST;
            if cut != from || to == from {
                let line_end = cut == row.plain.len() && (index < last && !row.soft || index == last && range.end_boundary != 0);
                let position = HistoryPoint::at(row, from);
                let before = self.history_slice(index, 0, from, PREFIX, u32::MAX, u32::MAX)?.clusters;
                let flags = u32::from(line_end) * FRAGMENT_LINE_END
                    | u32::from(position.offset > 0) * FRAGMENT_CONTINUES_BEFORE
                    | u32::from(cut < row.plain.len() || row.soft) * FRAGMENT_CONTINUES_AFTER
                    | u32::from(first_retained.id == row.logical.id && first_retained.utf16 > 0) * FRAGMENT_PREFIX_MISSING
                    | u32::from(index + 1 == count && row.soft) * FRAGMENT_SUFFIX_MISSING;
                fragments[page.count as usize].write(HistoryFragmentView { position, cluster_offset: row.logical.stored + i64::from(before),
                    text: row.plain[from..cut].as_ptr(), length: (cut - from) as u32, flags });
                page.count += 1;
            }
            if cut != to {
                page.next = HistoryPoint::at(row, cut);
                page.flags |= PAGE_HAS_NEXT;
                break;
            }
        }
        let (row, start_offset) = self.locate(range.start, false)?;
        if start_offset > 0 || row > 0 {
            let (earlier, end) = if start_offset == 0 { (row - 1, self.history_row(row - 1)?.plain.len()) }
                else { (row, start_offset) };
            let mut range = self.history_tail(earlier, end, fragments.len(), byte_limit)?;
            if range.start == range.end && end > 0 {
                let row = self.history_row(earlier)?;
                let mut last_cluster = 0;
                clusters(row, 0, end, |start, _, _| {
                    last_cluster = start;
                    true
                });
                range = self.history_range(self.point_at(earlier, last_cluster)?, range.end)?;
            }
            if range.start != page.range.start || range.end != page.range.end {
                page.earlier = range;
                page.flags |= PAGE_HAS_EARLIER;
            }
        }
        Ok(page)
    }

    pub fn capture_history_search(&self, checkpoint: Option<&HistorySearchCheckpoint>, query_length: usize,
        context: usize, milliseconds: u32) -> Result<HistorySearchWindow, i32>
    {
        if milliseconds == 0 { return Err(BUSY); }
        let slice_deadline = Instant::now() + Duration::from_millis(u64::from(milliseconds.min(20)));
        let last_index = self.history_len().checked_sub(1).ok_or(RANGE_EVICTED)?;
        let (start, end) = if let Some(checkpoint) = checkpoint { (checkpoint.position, checkpoint.end) }
            else { (self.point_at(0, 0)?, self.point_at(last_index, self.history_row(last_index)?.plain.len())?) };
        let remaining = self.range_proof(start, end, false)?;
        if checkpoint.map_or(false, |cursor| cursor.remaining != remaining) { return Err(RANGE_CHANGED); }
        let (first, offset) = self.locate(start, false)?;
        let (last, end_offset) = self.locate(end, true)?;
        let mut context_first = self.history_line(start.line)?.ok_or(RANGE_EVICTED)?.0;
        for _ in 0..context {
            if context_first == 0 { break; }
            context_first = self.history_line(self.history_row(context_first - 1)?.logical.id)?.ok_or(RANGE_EVICTED)?.0;
        }
        let context_start = self.point_at(context_first, 0)?;
        let context_prefix = if context_start == start { None } else { Some(self.history_range(context_start, start)?) };
        let mut parts = Vec::new();
        let (mut progress, mut covered, mut bytes) = (start, start, 0);
        let mut part: Option<SearchPart> = None;
        for index in first..=last.min(first + SEARCH_ROWS - 1) {
            if index > first && Instant::now() >= slice_deadline { break; }
            let row = self.history_row(index)?;
            let from = if index == first { offset } else { 0 };
            let to = if index == last { end_offset } else { row.plain.len() };
            let slice = self.history_slice(index, from, to, PREFIX, SEARCH_BYTES - bytes, u32::MAX)?;
            let cut = slice.end as usize;
            if cut == from && cut != to { break; }
            bytes += slice.bytes;
            let current = part.get_or_insert_with(|| SearchPart { start: HistoryPoint::at(row, from), ..SearchPart::default() });
            current.push(row, from, cut);
            covered = HistoryPoint::at(row, cut);
            progress = if cut < to { covered } else if index == last { end } else { self.point_at(index + 1, 0)? };
            if cut == to && (!row.soft || index == last) {
                let mut finished = part.take().unwrap();
                finished.owned = finished.text.len();
                finished.next = progress;
                parts.push(finished);
            }
            if cut < to || bytes == SEARCH_BYTES { break; }
        }
        if let Some(mut partial) = part {
            partial.owned = partial.text.len();
            partial.next = progress;
            let (mut index, mut from) = self.locate(covered, false)?;
            while index <= last && partial.text.len() - partial.owned < query_length - 1 {
                let row = self.history_row(index)?;
                if row.logical.id != partial.start.line { break; }
                let to = if index == last { end_offset } else { row.plain.len() };
                let units = query_length - 1 - (partial.text.len() - partial.owned);
                let cut = self.history_slice(index, from, to, OVERLAP, units as u32, u32::MAX)?.end as usize;
                partial.push(row, from, cut);
                covered = HistoryPoint::at(row, cut);
                if !row.soft { break; }
                index += 1;
                from = 0;
            }
            parts.push(partial);
        }
        let coverage = if start == covered { None } else { Some(self.search_range(start, covered, end)?) };
        Ok(HistorySearchWindow { start: HistorySearchCheckpoint { position: start, end, remaining }, covered: coverage,
            context_prefix, parts, progress: start, matches: Vec::new(), query_length })
    }

    pub fn complete_history_search(&self, window: &HistorySearchWindow, context: usize, milliseconds: u32,
        matches: &mut [std::mem::MaybeUninit<HistoryMatchView>]) -> Result<HistorySearchPageView, i32>
    {
        if milliseconds == 0 { return Err(BUSY); }
        let deadline = Instant::now() + Duration::from_millis(u64::from(milliseconds));
        let start = window.start;
        let mut page = HistorySearchPageView { start, next: start, covered: HistoryRange::default(),
            scanned: HistoryRange::default(), count: window.matches.len() as u32, flags: 0 };
        if let Some(covered) = window.covered {
            self.verify_history_range(&covered)?;
            page.covered = covered;
            page.flags |= SEARCH_HAS_COVERAGE;
        }
        if self.range_proof(start.position, start.end, false)? != start.remaining { return Err(RANGE_CHANGED); }
        if !window.matches.is_empty() {
            if let Some(prefix) = &window.context_prefix { self.verify_history_range(prefix)?; }
        }
        let (end_row, _) = self.locate(start.end, true)?;
        if matches.len() < window.matches.len() { return Err(1); }
        for (output, found) in matches.iter_mut().zip(&window.matches) {
            if Instant::now() >= deadline { return Err(BUSY); }
            let part = &window.parts[found.part];
            let position = part.position(found.offset);
            let (mut left, mut right) = self.history_line(position.line)?.ok_or(RANGE_EVICTED)?;
            for _ in 0..context {
                if left > 0 { left = self.history_line(self.history_row(left - 1)?.logical.id)?.ok_or(RANGE_EVICTED)?.0; }
                if right < end_row {
                    right = self.history_line(self.history_row(right + 1)?.logical.id)?.ok_or(RANGE_EVICTED)?.1;
                }
            }
            let beginning = self.point_at(left, 0)?;
            let range = if right >= end_row {
                self.search_range(beginning, start.end, start.end)?
            } else {
                self.history_range(beginning, self.point_at(right, self.history_row(right)?.plain.len())?)?
            };
            output.write(HistoryMatchView { position, context: range, text: part.text[found.offset..].as_ptr(),
                length: window.query_length as u32 });
        }
        if window.progress != start.position {
            page.scanned = self.search_range(start.position, window.progress, start.end)?;
            page.flags |= SEARCH_HAS_SCANNED;
        }
        if window.progress != start.end {
            if window.progress == start.position && window.matches.is_empty() { return Err(BUSY); }
            page.next = HistorySearchCheckpoint { position: window.progress, end: start.end,
                remaining: self.range_proof(window.progress, start.end, false)? };
            page.flags |= SEARCH_HAS_NEXT;
        }
        if Instant::now() >= deadline { return Err(BUSY); }
        Ok(page)
    }

    #[cfg(test)]
    pub fn history_row_view(&self, index: usize) -> Result<HistoryRowView, i32> {
        let row = self.history_row(index)?;
        Ok(HistoryRowView {
            logical_id: row.logical.id,
            offset: row.logical.utf16,
            cluster_offset: row.logical.stored,
            text: row.plain.as_ptr(),
            length: row.plain.len() as i32,
            soft_wrap: row.soft as u32,
        })
    }

    pub fn history_line(&self, line: i64) -> Result<Option<(usize, usize)>, i32> {
        let archive = self.prepared_history_index()?;
        let mut bounds = archive.lines.get(&line).map(|&(first, last)| {
            (
                (first - archive.head) as usize,
                (last - archive.head) as usize,
            )
        });
        if let Some(&(first, last)) = archive.page.get(&line) {
            let count = self.history.len();
            bounds = Some((bounds.map_or(first + count, |old| old.0), last + count));
        }
        Ok(bounds)
    }

    pub fn history_aggregate(&self, mut start: usize, end: usize) -> Result<HistoryProof, i32> {
        let archive = self.prepared_history_index()?;
        let mut result = HistoryProof::EMPTY;
        if start > end || end > self.history.len() + self.normal_rows().len() {
            return Err(1);
        }
        if start < self.history.len() {
            let archived_end = end.min(self.history.len());
            result = archive.archived_proof(start, archived_end);
            start = archived_end;
        }
        for index in start..end {
            result = result.append(whole(self.history_row(index)?, archive.bases));
        }
        Ok(result)
    }

    pub fn history_fragment(
        &self,
        index: usize,
        from: usize,
        to: usize,
    ) -> Result<HistoryProof, i32> {
        let archive = self.prepared_history_index()?;
        let row = self.history_row(index)?;
        if from > to || to > row.plain.len() {
            return Err(1);
        }
        Ok(fragment(row, archive.bases, from, to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{row_text, utf16le};

    #[test]
    fn restoring_visible_edits_does_not_visit_unrelated_revised_history() {
        let run = |pages: usize| {
            let mut model = Model::new(80, 24, 2_000, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let page = b"A\r\n".repeat(23);
            let mut changes: Vec<u8> = (1..24).flat_map(|row| format!("\x1b[{row};1HB").into_bytes()).collect();
            changes.extend_from_slice(b"\x1b[24S");
            for index in 0..pages {
                model.feed(0, &[b"\x1b[H".as_slice(), &page].concat(), 1).unwrap();
                let archived = if index == 0 { String::new() } else { "B\r\n".repeat(23) };
                assert_eq!(model.terminal_log.bytes, utf16le(&(archived + &"A\r\n".repeat(23))));
                model.feed(0, &changes, 1).unwrap();
                assert!(model.terminal_log.bytes.is_empty());
            }
            let original = [vec![b'A'; 80], vec![b'B'; 80], b"\r\n".to_vec()].concat();
            let change = [b"\x1b[H".as_slice(), &original, b"\x1b[HX\x1b[2;1H\x1b[L\x1b[HA\x1b[H\x1b[24S"].concat();
            model.history.row_visits.set(0);
            model.feed(0, &change.repeat(12), 1).unwrap();
            let visits = model.history.row_visits.get();
            let line = std::str::from_utf8(&original).unwrap();
            let archived = if pages == 0 { String::new() } else { "B\r\n".repeat(23) };
            let expected = format!("{archived}{line}{}", format!("A\r\n{line}").repeat(11));
            assert_eq!(model.terminal_log.bytes, utf16le(&expected));
            model.cutoff_recording(1, 2, false).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("A"));
            model.flush(0).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            visits
        };
        let short = run(0);
        let long = run(64);
        assert!(long <= short + 64, "short: {short} row visits, long: {long}");
    }

    #[test]
    fn inherited_revision_index_follows_retained_row_positions() {
        let mut history = Scrollback::new(100);
        let mut inherited = Row::new(-2, 4);
        inherited.inherit_scroll_revision(-1);
        history.push(Row::new(-3, 4));
        history.push(inherited);
        history.push(Row::new(-4, 4));
        assert_eq!(history.next_inherited_revision_row(-1, 0), Some(1));
        assert_eq!(history.next_inherited_revision_row(-2, 0), None);
        history.pop_front(None);
        assert_eq!(history.next_inherited_revision_row(-1, 0), Some(0));
        history.edit(0, Row::mark_shortened_submission);
        assert_eq!(history.next_inherited_revision_row(-1, 0), None);
        history.edit(1, |row| {
            row.finish_pending_recording_split();
            row.inherit_scroll_revision(-1);
        });
        assert_eq!(history.next_inherited_revision_row(-1, 0), Some(1));
        assert_eq!(history.next_inherited_revision_row(-2, 0), None);
        history.pop_back();
        assert_eq!(history.next_inherited_revision_row(-1, 0), None);
    }

    #[test]
    fn alternate_screen_switch_keeps_the_quota_for_parked_cell_slots() {
        for mode in [47, 1049] {
            let mut model = Model::new(80, 24, 1_000, 1);
            let line = vec![b'A'; 79];
            for row in 0..24 {
                if row != 0 { model.feed(0, b"\r\n", 0).unwrap(); }
                model.feed(0, &line, 0).unwrap();
            }
            let start = format!("\x1b[?{mode}h");
            model.feed(0, start.as_bytes(), 0).unwrap();
            let parked = &model.parked.as_ref().unwrap().screen;
            let active_and_parked: usize = model.screen.iter().chain(parked)
                .chain(&model.spares).map(|row| row.cells.capacity()).sum();
            assert_eq!(parked.iter().map(|row| row.cells.capacity()).sum::<usize>(), 1_920);
            assert_eq!(model.quota_bytes() - model.owned_bytes(),
                active_and_parked as u64 * (64 - size_of::<crate::CellView>() as u64));
        }
    }

    #[test]
    fn a_new_display_model_charges_both_row_ring_allocations() {
        for (height, screen_slots) in [(1, 2), (24, 32)] {
            let model = Model::new(2, height, 1_000, 1);
            let rows = screen_slots + 1_024 + 2; // Screen ring, history ring, and spare row vector.
            let owned = size_of::<Model>() + rows * size_of::<Row>()
                + model.replies.capacity() + model.cluster.capacity() * size_of::<u32>()
                + Scrollback::recording_index_required(1_000) + model.screen[0].bytes();
            assert_eq!(model.owned(), owned as u64);
            assert!(model.quota_bytes() >= owned as u64);
        }
    }

    #[test]
    fn reflow_charges_the_extra_slot_in_a_single_row_ring() {
        let mut model = Model::new(80, 24, 1_000, 1);
        model.resize(2, 24).unwrap();
        assert_eq!(model.screen.capacity(), 1);
        assert_eq!(super::super::row_ring_bytes(&model.screen), 2 * size_of::<Row>());
        assert!(model.quota_bytes() >= model.owned_bytes());
    }

    #[test]
    fn height_resize_transfers_rows_at_the_advertised_quota() {
        let input = b"A\r\n".repeat(126);
        let mut model = Model::new(4, 3, 378, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        model.feed(0, &input, 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&input).unwrap()));
        for height in [126, 3, 126] {
            let required = model.resize_required(4, height);
            model.set_limit(required).unwrap();
            model.resize(4, height).unwrap();
            assert_eq!(model.screen_rows, height);
            assert!(model.quota_bytes() <= required);
            model.flush(1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.flush(1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
        }
    }

    // In these width-four fixtures each edited symbol identifies one contiguous
    // run on one row. The initial P/A/B/C/D line has already been written at LF.
    // The last write restores A at the top-left cell, even when A was already there.
    #[derive(Default)]
    struct ScrollFixtureCapture {
        written: Vec<u8>,
        last_line: Option<i64>,
    }

    impl ScrollFixtureCapture {
        fn expected(&mut self, model: &Model, displaced: std::ops::Range<usize>, cutoff: bool) -> Vec<u8> {
            let top = model.history.len();
            let mut edits = Vec::new();
            // The entire edited suffix is within four rows of the active screen.
            let mut continuation = None;
            for index in top.saturating_sub(4)..top + model.screen.len() {
                let row = model.normal_row(index);
                let line = continuation.unwrap_or_else(|| {
                    if index == top.saturating_sub(4) { row.logical.id } else { row.id }
                });
                continuation = row.soft.then_some(line);
                for (column, &cell) in row.cells.iter().enumerate().filter(|(_, cell)| cell.width > 0) {
                    let ch = row.text(cell)[0] as u8;
                    let restored = cutoff && index == top && column == 0 && ch == b'A';
                    if restored || (b"+?XZ".contains(&ch) && !self.written.contains(&ch)) {
                        edits.push((index, line, ch));
                    }
                }
            }
            if !cutoff && !edits.iter().any(|(index, _, _)| displaced.contains(index)) {
                return Vec::new();
            }
            let all_inside = edits.iter().all(|&(index, _, _)| index >= top);
            let mut body = String::new();
            for (index, line, ch) in edits {
                if cutoff || all_inside || index < top || displaced.contains(&index) {
                    if self.last_line.map_or(false, |previous| previous != line) { body.push_str("\r\n"); }
                    self.last_line = Some(line);
                    body.push(char::from(ch));
                    self.written.push(ch);
                }
            }
            utf16le(&body)
        }

        fn scroll(&mut self, model: &mut Model, command: &[u8], expected_row: &[u8]) -> usize {
            let top = model.history.len() + model.margin_top;
            let end = model.history.len() + model.margin_bottom + 1;
            let count = if command == b"\x1b[2T" { 2 } else { 1 };
            let displaced = match command.last() {
                Some(b'S') => top..top + count,
                Some(b'T') => end - count..end,
                _ => 0..0, // Insertion and deletion discard their affected content.
            };
            if !expected_row.is_empty() {
                assert!(displaced.clone().any(|index| row_text(model, index).as_bytes() == expected_row),
                    "expected displaced row {:?} before {command:?}", std::str::from_utf8(expected_row).unwrap());
            }
            let expected = self.expected(model, displaced, false);
            model.history.row_visits.set(0);
            model.feed(0, command, 1).unwrap();
            let visits = model.history.row_visits.get();
            assert_eq!(model.terminal_log.bytes, expected, "command {command:?}");
            visits
        }

        fn finish(&mut self, model: &mut Model) {
            let expected = self.expected(model, 0..0, true);
            assert!(row_text(model, model.history.len()).starts_with('A'));
            model.cutoff_recording(1, 2, false).unwrap();
            assert_eq!(model.terminal_log.bytes, expected);
            for _ in 0..2 {
                model.flush(0).unwrap();
                assert!(model.terminal_log.bytes.is_empty());
            }
        }
    }

    #[test]
    fn partial_scroll_does_not_revisit_the_archived_prefix_of_a_split() {
        let visit_count = |rows: usize, edit_prefix: bool, batched: bool, replacement: &[u8], margins: &[u8], fills_gap: bool| {
            let mut model = Model::new(4, 24, rows + 240, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let mut text = vec![b'P'; rows * 4];
            text.extend_from_slice(b"AAAABBBBCCCCDDDD\r\n");
            model.feed(0, &text, 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&text).unwrap()));
            model.feed(0, b"\x1b[19S", 1).unwrap();
            if edit_prefix {
                model.feed(0, b"\x1b[H+", 1).unwrap();
            }
            model.feed(0, b"\x1b[4;1H\x1b[L\x1b[2;1H?\x1b[3;1H", 1).unwrap();
            model.feed(0, replacement, 1).unwrap();
            model.feed(0, b"\x1b[3;4r", 1).unwrap();
            model.resize(4, 22).unwrap();
            model.feed(0, margins, 1).unwrap();
            let retires_lower = margins != b"\x1b[1;2r";
            if fills_gap { model.feed(0, b"\x1b[2;1HX", 1).unwrap(); }
            let mut capture = ScrollFixtureCapture::default();
            let first = if batched { 0 } else {
                let row: &[u8] = if retires_lower { b"DDDD" } else if fills_gap { b"X" } else { b"" };
                capture.scroll(&mut model, b"\x1b[T", row)
            };
            let scroll: &[u8] = if batched { b"\x1b[2T" } else { b"\x1b[T" };
            let row: &[u8] = if retires_lower { b"" } else if replacement.len() == 1 { b"ZCCC" } else { b"ZZZZ" };
            let second = capture.scroll(&mut model, scroll, row);
            model.resize(4, 24).unwrap();
            model.feed(0, b"\x1b[3;4r\x1b[HA\x1b[r", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            capture.finish(&mut model);
            [first, second]
        };
        for (edit_prefix, batched, replacement, margins, fills_gap) in [
            (true, false, &b"ZZZZ"[..], &b"\x1b[1;2r"[..], false),
            (false, false, &b"ZZZZ"[..], &b"\x1b[1;2r"[..], false),
            (true, true, &b"ZZZZ"[..], &b"\x1b[1;2r"[..], false),
            (false, true, &b"ZZZZ"[..], &b"\x1b[1;2r"[..], false),
            (true, true, &b"Z"[..], &b"\x1b[1;2r"[..], false),
            (true, false, &b"Z"[..], &b"\x1b[1;2r"[..], false),
            (true, false, &b"ZZZZ"[..], &b"\x1b[1;2r"[..], true),
            (true, false, &b"ZZZZ"[..], &b"\x1b[2;3r"[..], false),
            (true, false, &b"ZZZZ"[..], &b"\x1b[1;3r"[..], false),
        ] {
            let short = visit_count(100, edit_prefix, batched, replacement, margins, fills_gap);
            let long = visit_count(5_000, edit_prefix, batched, replacement, margins, fills_gap);
            for (step, (short, long)) in short.into_iter().zip(long).enumerate() {
                assert!(long <= short + 16,
                    "scroll {} with prefix edit {edit_prefix}, batched {batched}, replacement {replacement:?}, margins {margins:?}, fills gap {fills_gap}: short {short}, long {long}", step + 1);
            }
        }
    }

    #[test]
    fn downward_scrolling_skips_unrelated_wrapped_rows() {
        for recording in [false, true] {
            let mut model = Model::new(4, 512, 512, 1);
            model.terminal_threshold = 0;
            if recording { model.begin_recording(1, 1).unwrap(); }
            let flags = if recording { 1 } else { 0 };
            model.feed(0, b"\x1b[3;1H", flags).unwrap();
            let body = vec![b'K'; 4 * 480];
            model.feed(0, &body, flags).unwrap();
            model.feed(0, b"\x1b[1;2r", flags).unwrap();
            super::super::SCROLL_NEIGHBOR_VISITS.with(|visits| visits.set(0));
            model.feed(0, &b"\x1b[T".repeat(4096), flags).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            super::super::SCROLL_NEIGHBOR_VISITS.with(|visits| assert_eq!(visits.get(), 0));
            model.feed(0, &b"\x1b[HX\x1b[2T".repeat(256), flags).unwrap();
            super::super::SCROLL_NEIGHBOR_VISITS.with(|visits| assert_eq!(visits.get(), 0));
            assert_eq!(row_text(&mut model, 2), "KKKK");
            if recording {
                let expected = format!("X\r\n{}{}", "K".repeat(body.len()), "\r\nX".repeat(255));
                assert_eq!(model.terminal_log.bytes, utf16le(&expected));
                model.cutoff_recording(1, 2, false).unwrap();
                assert!(model.terminal_log.bytes.is_empty());
            } else {
                assert!(model.terminal_log.bytes.is_empty());
            }
        }
    }

    #[test]
    fn scrolling_an_unrelated_neighbor_does_not_visit_rows_before_the_region() {
        for submitted in [false, true] {
            let mut model = Model::new(4, 485, 780, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            model.feed(0, b"\x1b[483;1HK\x1b[481;482r", 1).unwrap();
            if submitted {
                model.feed(0, b"\n", 1).unwrap();
                assert_eq!(model.terminal_log.bytes, utf16le("K\n"));
            }
            super::super::SCROLL_NEIGHBOR_VISITS.with(|visits| visits.set(0));
            model.feed(0, &b"\x1b[481;1HX\x1b[2T".repeat(512), 1).unwrap();
            super::super::SCROLL_NEIGHBOR_VISITS.with(|visits| assert_eq!(visits.get(), 0));
            let first = if submitted { "X" } else { "X\r\nK" };
            let expected = format!("{first}{}", "\r\nX".repeat(511));
            assert_eq!(model.terminal_log.bytes, utf16le(&expected));
            assert_eq!(row_text(&mut model, 482), "K");
            model.cutoff_recording(1, 2, false).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
        }
    }

    #[test]
    fn scrolling_past_inserted_rows_has_bounded_history_visits() {
        let visits = |height: usize, control: &[u8]| {
            let mut model = Model::new(4, height, height + 100, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            model.feed(0, b"AAAABBBBCCCC\r\n", 1).unwrap();
            let insert = format!("\x1b[3;4H+\x1b[3;1H\x1b[{}L\x1b[2;1H\x1b[2L\x1b[3;1HVVVV", height - 12);
            model.feed(0, insert.as_bytes(), 1).unwrap();
            model.resize(5, height).unwrap();
            model.resize(4, height).unwrap();
            model.feed(0, control, 1).unwrap();
            model.resize(4, height).unwrap();
            model.feed(0, b"\x1b[2;3r", 1).unwrap();
            model.history.row_visits.set(0);
            model.feed(0, b"\x1b[T", 1).unwrap();
            let visits = model.history.row_visits.get();
            assert_eq!(model.terminal_log.bytes, utf16le("VVVV\r\n+"));
            model.cutoff_recording(1, 2, false).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            visits
        };
        for control in [b"".as_slice(), b"\r", b"\x1b[0m", b"\x1b[31m", b"\x1b7", b"\x1b[s", b"\x1b[5n"] {
            let short = visits(24, control);
            assert!(short <= 20);
            assert_eq!(short, visits(120, control));
            assert_eq!(short, visits(500, control));
        }
    }

    #[test]
    fn restored_split_lookup_stops_before_unrelated_rows_below_the_margin() {
        let work = |height: usize, insert: bool, batch: bool, after: &str| {
            let mut model = Model::new(4, height, height + 100, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            model.feed(0, b"AAAABBBBCCCCDDDD\r\n", 1).unwrap();
            let gaps = if insert { format!("\x1b[7;1H\x1b[{}L", height - 12) } else { String::new() };
            let count = if batch { height - 12 } else { 1 };
            model.feed(0, format!("\x1b[H+\x1b[3;1H\x1b[L\x1b[HA\x1b[5;1H\x1b[{count}L{after}\x1b[1;3H!\x1b[2;1HYYYY{gaps}\x1b[{height};1HR\x1b[2;3r").as_bytes(), 1).unwrap();
            super::super::SCROLL_NEIGHBOR_VISITS.with(|visits| visits.set(0));
            model.feed(0, b"\x1b[T\x1b[T", 1).unwrap();
            let count = super::super::SCROLL_NEIGHBOR_VISITS.with(|visits| visits.get());
            let first = if after.ends_with("\n") { "!" } else { "A!" };
            assert_eq!(model.terminal_log.bytes, utf16le(&format!("{first}\r\nYYYY\r\nR")));
            assert_eq!(row_text(&mut model, 0), "AA!A");
            assert_eq!(row_text(&mut model, height - 1), "R");
            model.cutoff_recording(1, 2, false).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            count
        };
        let middle = |height| work(height, false, true, &format!("\x1b[{};1H\x1b[M", height / 2));
        assert_eq!(middle(24), middle(120));
        assert_eq!(middle(24), middle(500));
        let round_trip = |height| work(height, false, true, &format!("\x1b[{0};1H\x1b[L\x1b[M", height / 2));
        assert_eq!(round_trip(24), round_trip(120));
        assert_eq!(round_trip(24), round_trip(500));
        let two_inserts = |height| {
            let first = height / 4;
            let second = 3 * height / 4;
            let edits = format!("\x1b[{first};1H\x1b[L\x1b[{second};1H\x1b[L\x1b[M\x1b[{first};1H\x1b[M");
            work(height, false, true, &edits)
        };
        assert_eq!(two_inserts(24), two_inserts(120));
        assert_eq!(two_inserts(24), two_inserts(500));
        for (insert, batch) in [(false, false), (false, true), (true, false)] {
            for after in if batch { &["", "\x1b[6;1H\x1b[M", "\x1b[7;1H\n"][..] } else { &[""][..] } {
                let short = work(24, insert, batch, after);
                for height in [120, 500] { assert_eq!(short, work(height, insert, batch, after)); }
            }
        }
    }

    #[test]
    fn restoring_wide_cells_checks_the_changed_graphemes_independently_of_distance() {
        let work = |width, stride| {
            let mut model = Model::new(width, 24, 350, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let source = format!("{}{}{}{}", "界".repeat(width / 2), "B".repeat(width), "C".repeat(width), "D".repeat(width));
            model.feed(0, format!("{source}\r\n").as_bytes(), 1).unwrap();
            let setup = format!("\x1b[H{}\x1b[4;1H\x1b[L\x1b[H{}", "語".repeat(width / 2), "界".repeat(width / 2 - 1));
            model.feed(0, setup.as_bytes(), 1).unwrap();
            let column = |i: usize| width - 1 - i * 2 * stride;
            let change = |from, to| format!("\x1b[1;{}H語\x1b[1;{}H界", column(to), column(from));
            model.feed(0, change(0, 2).as_bytes(), 1).unwrap();
            let cycle: String = (0..3).rev().map(|i| change(i, (i + 2) % 3)).collect();
            model.feed(0, cycle.as_bytes(), 1).unwrap();
            super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.set(0));
            model.feed(0, cycle.repeat(128).as_bytes(), 1).unwrap();
            let count = super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.get());
            assert!(model.terminal_log.bytes.is_empty());
            model.cutoff_recording(1, 2, false).unwrap();
            let mut expected = "界".repeat(width / 2);
            let offset = (column(2) - 1) / 2 * "界".len();
            expected.replace_range(offset..offset + "界".len(), "語");
            assert_eq!(model.terminal_log.bytes, utf16le(&expected));
            assert_eq!(row_text(&mut model, 0), expected);
            assert_eq!(row_text(&mut model, 1), "B".repeat(width));
            count
        };
        assert_eq!(work(16, 1), work(320, 79));
    }

    #[test]
    fn moving_a_changed_interval_does_not_compare_untouched_columns() {
        let work = |groups: usize, stride: usize, keep_witness: bool, interior: usize, overlap: bool| {
            let width = groups * 3;
            let mut model = Model::new(width, 24, 350, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let original = format!("{}{}{}{}", "ABC".repeat(groups), "B".repeat(width), "C".repeat(width), "D".repeat(width));
            model.feed(0, format!("{original}\r\n").as_bytes(), 1).unwrap();
            let setup = format!("\x1b[H{}\x1b[4;1H\x1b[L\x1b[H{}", "x".repeat(width), "ABC".repeat(groups - 1));
            model.feed(0, setup.as_bytes(), 1).unwrap();
            let column = |i: usize| width - 2 - 3 * stride * i;
            let change = |from, to| format!("\x1b[1;{}H\x1b[3X\x1b[1;{}HABC", column(to), column(from));
            let (cycle, offset, replacement) = if interior > 0 {
                let write = |i, value| format!("\x1b[1;{}H{value}", column(i));
                model.feed(0, write(0, "ZBC").as_bytes(), 1).unwrap();
                let cycle = [(0, interior + 1), (interior + 1, 0)].into_iter().map(|(from, to)| {
                    let middle: String = if overlap {
                        (1..=interior).map(|i| write(i, "Z")).chain((1..=interior).map(|i| write(i, "A"))).collect()
                    } else {
                        (1..=interior).map(|i| write(i, "Z") + &write(i, "A")).collect()
                    };
                    write(to, "Z") + &middle + &write(from, "A")
                }).collect::<String>();
                (cycle, column(0) - 1, "ZBC")
            } else if keep_witness {
                model.feed(0, format!("\x1b[1;{}HZBC", column(0)).as_bytes(), 1).unwrap();
                let cycle = [(1, 'Z'), (2, 'Z'), (2, 'A'), (1, 'A')].into_iter()
                    .map(|(i, ch)| format!("\x1b[1;{}H{ch}", column(i))).collect::<String>();
                (cycle, column(0) - 1, "ZBC")
            } else {
                model.feed(0, change(0, 2).as_bytes(), 1).unwrap();
                ((0..3).rev().map(|i| change(i, (i + 2) % 3)).collect(), column(2) - 1, "   ")
            };
            model.feed(0, cycle.as_bytes(), 1).unwrap();
            super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.set(0));
            model.feed(0, cycle.repeat(128).as_bytes(), 1).unwrap();
            let cost = super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.get());
            assert!(model.terminal_log.bytes.is_empty());
            model.cutoff_recording(1, 2, false).unwrap();
            let mut expected = "ABC".repeat(groups);
            expected.replace_range(offset..offset + 3, replacement);
            assert_eq!(model.terminal_log.bytes, utf16le(&expected));
            assert_eq!(row_text(&mut model, 0), expected);
            cost
        };
        for (keep_witness, interior) in [(false, 0), (true, 0), (false, 1), (false, 2)] {
            let short = work(6, 1, keep_witness, interior, false);
            for groups in [26, 106] { assert_eq!(short, work(groups, (groups - 1) / (interior + 1).max(2), keep_witness, interior, false)); }
        }
        let overlapping = work(6, 1, false, 2, true);
        for groups in [26, 106] { assert_eq!(overlapping, work(groups, (groups - 1) / 3, false, 2, true)); }
    }

    #[test]
    fn scrolling_a_split_skips_rows_above_its_original_owner() {
        let visits = |gap: usize| {
            let mut model = Model::new(4, gap + 24, gap + 500, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let at = |row, col| format!("\x1b[{};{col}H", gap + row);
            let original = b"AAAABBBBCCCCDDDD\r\n";
            model.feed(0, &[at(1usize, 1).as_bytes(), original].concat(), 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(original).unwrap()));
            let setup = format!("{}+{}\x1b[2L{}B{}!{}ZZZZ{}x{}x\x1b[{};{}r",
                at(2, 2), at(3, 1), at(2, 2), at(1, 2), at(2, 1), at(3, 1), at(4, 1), gap + 2, gap + 4);
            model.feed(0, setup.as_bytes(), 1).unwrap();
            super::super::SCROLL_NEIGHBOR_VISITS.with(|count| count.set(0));
            model.feed(0, format!("{}X\x1b[2T", at(3, 1)).repeat(64).as_bytes(), 1).unwrap();
            let count = super::super::SCROLL_NEIGHBOR_VISITS.with(|count| count.get());
            assert_eq!(row_text(&mut model, gap), "A!AA");
            model.cutoff_recording(1, 2, false).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            count
        };
        assert_eq!(visits(12), visits(480));
    }

    #[test]
    fn erasing_a_returned_archive_row_keeps_the_verified_prefix() {
        let visits = |rows: usize| {
            let mut model = Model::new(4, 24, rows + 250, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let mut text = vec![b'P'; rows * 4];
            text.extend_from_slice(b"AAAABBBBCCCCDDDD\r\n");
            model.feed(0, &text, 1).unwrap();
            model.feed(0, b"\x1b[19S\x1b[H+\x1b[4;1H\x1b[L\x1b[2;1H?\x1b[3;1HZZZZ\x1b[1;3r\x1b[2;1HX\x1b[S\x1b[L", 1).unwrap();
            model.resize(4, 26).unwrap();
            model.feed(0, b"\x1b[H\x1b[2K", 1).unwrap();
            model.resize(4, 25).unwrap();
            model.resize(4, 24).unwrap();
            model.feed(0, b"\x1b[1;3r", 1).unwrap();
            model.history.row_visits.set(0);
            model.feed(0, b"\x1b[S", 1).unwrap();
            let count = model.history.row_visits.get();
            assert!(model.terminal_log.bytes.is_empty());
            model.cutoff_recording(1, 2, false).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            assert_eq!(row_text(&mut model, 0), "PPPP");
            model.flush(0).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            count
        };
        let short = visits(100);
        let long = visits(500);
        assert!(long <= short + 16, "{short} vs {long} visits");
    }

    #[test]
    fn scrolling_after_erasing_a_restored_row_bounds_history_visits() {
        let work = |rows: usize, trip_height: usize, extra_line: bool, evict: bool, retain: usize| {
            let mut model = Model::new(4, 24, retain, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let mut text = vec![b'P'; rows * 4];
            text.extend_from_slice(b"AAAABBBBCCCCDDDD\r\n");
            if extra_line {
                model.feed(0, format!("{}\r\n", "U".repeat((rows + if evict { 20 } else { 10 }) * 4)).as_bytes(), 1).unwrap();
            }
            model.feed(0, &text, 1).unwrap();
            model.feed(0, b"\x1b[19S\x1b[H+\x1b[4;1H\x1b[L\x1b[2;1H?\x1b[3;1HZZZZ\x1b[1;3r\x1b[2;1HX\x1b[M\x1b[L", 1).unwrap();
            if extra_line { model.feed(0, b"\x1b[4;1HRRRRRRRR\r\n", 1).unwrap(); }
            if trip_height != 0 {
                model.resize(4, trip_height).unwrap();
                model.resize(5, trip_height).unwrap();
                model.resize(4, trip_height).unwrap();
            }
            let moved = usize::from(evict);
            if evict {
                model.feed(0, b"\x1b[S", 1).unwrap();
                if retain == rows + 16 { assert!(model.terminal_log.bytes.is_empty()); }
            }
            model.resize(4, 26 + moved).unwrap();
            model.feed(0, b"\x1b[H\x1b[2K", 1).unwrap();
            model.resize(4, 25 + moved).unwrap();
            model.resize(4, 24 + moved).unwrap();
            model.feed(0, b"\x1b[1;3r", 1).unwrap();
            model.history.row_visits.set(0);
            model.feed(0, b"\x1b[T", 1).unwrap();
            let visits = model.history.row_visits.get();
            let expected = if extra_line { "" } else { "+\r\nZZZZ" };
            assert_eq!(model.terminal_log.bytes, utf16le(expected), "height {trip_height}, extra line {extra_line}, evict {evict}, retain {retain}");
            model.cutoff_recording(1, 2, false).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            assert_eq!(row_text(&mut model, 0).len(), 4);
            model.flush(0).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            visits
        };
        for trip_height in [0, 23, 26] { assert_eq!(work(100, trip_height, false, false, 550), work(500, trip_height, false, false, 1750)); }
        for height in [20, 21] { assert_eq!(work(100, height, true, false, 550), work(500, height, true, false, 1750)); }
        for prefixes in [1, 2] {
            assert_eq!(work(100, 21, true, true, prefixes * 100 + 16), work(500, 21, true, true, prefixes * 500 + 16));
        }
    }

    #[test]
    fn partial_scroll_after_height_change_records_displaced_edits_with_bounded_history_visits() {
        let visits = |rows: usize, height: usize, margins: &[u8], operations: &[(&[u8], &[u8])], pending: &[u8], edit_a: bool, heights_after_insert: &[usize]| {
            let mut model = Model::new(4, 24, rows + 240, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let mut text = vec![b'P'; rows * 4];
            text.extend_from_slice(b"AAAABBBBCCCCDDDD\r\n");
            model.feed(0, &text, 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&text).unwrap()));
            model.feed(0, b"\x1b[19S", 1).unwrap();
            if edit_a { model.feed(0, b"\x1b[H+", 1).unwrap(); }
            model.feed(0, b"\x1b[4;1H\x1b[L\x1b[2;1H?\x1b[3;1HZZZZ\x1b[3;4r", 1).unwrap();
            model.resize(4, height).unwrap();
            model.feed(0, margins, 1).unwrap();
            let mut capture = ScrollFixtureCapture::default();
            let mut visits = vec![0; operations.len()];
            for (count, &(operation, expected)) in visits.iter_mut().zip(operations) {
                *count = capture.scroll(&mut model, operation, expected);
                if !heights_after_insert.is_empty() && operation == b"\x1b[L" {
                    for &height in heights_after_insert { model.resize(4, height).unwrap(); }
                    model.resize(4, 24).unwrap();
                    model.feed(0, margins.split_inclusive(|&ch| ch == b'r').next().unwrap(), 1).unwrap();
                }
            }
            model.resize(4, 24).unwrap();
            model.feed(0, b"\x1b[3;4r\x1b[HA\x1b[r", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            // Surviving characters from the original row assertions must still
            // occur in order, including any unchanged portion between two edits.
            let mut surviving = pending.iter().copied().peekable();
            for index in model.history.len().saturating_sub(4)..model.history.len() + model.screen.len() {
                for ch in row_text(&mut model, index).bytes() {
                    if surviving.peek() == Some(&ch) { surviving.next(); }
                }
            }
            assert_eq!(surviving.next(), None, "missing retained display content for {operations:?}");
            capture.finish(&mut model);
            visits
        };
        let up = b"\x1b[S".as_slice();
        let down = b"\x1b[T".as_slice();
        let down_two = b"\x1b[2T".as_slice();
        let cases: &[(usize, &[u8], &[(&[u8], &[u8])], &[u8])] = &[
            (23, b"\x1b[1;2r", &[(down, b"ZZZZ"), (down, b"?BBB")], b"AAAADDDD"),
            (23, b"\x1b[1;2r", &[(up, b"?BBB"), (up, b"ZZZZ")], b"AAAADDDD"),
            (23, b"\x1b[2;3r", &[(down_two, b"ZZZZ"), (down_two, b"")], b"AAAA?BBB"),
            (23, b"\x1b[2;3r", &[(down, b""), (down, b"ZZZZ"), (down, b"")], b"AAAA?BBB"),
            (23, b"\x1b[2;4r", &[(up, b"ZZZZ"), (up, b""), (up, b"DDDD")], b"AAAA?BBB"),
            (23, b"\x1b[1;2r", &[(up, b"?BBB"), (down, b"")], b"AAAAZZZZDDDD"),
            (24, b"\x1b[2;3r", &[(down, b"ZZZZ"), (down, b"?BBB")], b"AAAADDDD"),
            (24, b"\x1b[2;3r", &[(up, b"?BBB"), (up, b"ZZZZ")], b"AAAADDDD"),
            (24, b"\x1b[1;2r", &[(up, b"+AAA"), (down, b"")], b"A?BBBZZZZDDDD"),
            (24, b"\x1b[2;3r", &[(up, b"?BBB"), (down, b"")], b"AAAAZZZZDDDD"),
            (23, b"\x1b[2;4r", &[(down, b"DDDD"), (down, b"")], b"AAAA?BBBZZZZ"),
        ];
        let additional: &[(usize, &[u8], &[(&[u8], &[u8])], &[u8], bool)] = &[
            (24, b"\x1b[1;2r", &[(b"\x1b[M", b""), (b"\x1b[M", b"")], b"AZZZZ", true),
            (22, b"\x1b[2;3r\x1b[2;1HX", &[(up, b"X"), (up, b"DDDD")], b"AAAA?BBBZZZZ", true),
            (24, b"\x1b[1;3r", &[(b"\x1b[M", b""), (b"\x1b[L", b"")], b"A?BBBZZZZ", true),
            (24, b"\x1b[1;3r", &[(b"\x1b[M", b""), (down, b"")], b"A?BBBZZZZ", true),
            (23, b"\x1b[2;3r\x1b[3;1HX", &[(up, b"ZZZZ"), (down_two, b"X")], b"AAAA?BBB", true),
            (24, b"\x1b[1;3r\x1b[2;1HX", &[(up, b"+AAA"), (b"\x1b[L", b""), (up, b"XBBB")], b"AZZZZDDDD", true),
            (24, b"\x1b[1;3r\x1b[2;1HX", &[(b"\x1b[M", b""), (b"\x1b[L", b""), (down, b"ZZZZ")], b"A+AAA", true),
            (23, b"\x1b[2;4r\x1b[2;1HX", &[(b"\x1b[L", b"")], b"AAAA?BBBXZZZ", true),
            (24, b"\x1b[1;3r", &[(up, b"+AAA"), (up, b"?BBB"), (up, b"ZZZZ")], b"ADDDD", true),
            (24, b"\x1b[1;3r", &[(up, b"+AAA"), (up, b"?BBB"), (down, b"")], b"AZZZZDDDD", true),
            (24, b"\x1b[1;2r", &[(up, b"AAAA"), (down, b"")], b"A?BBBZZZZ", false),
        ];
        let original = cases.iter().map(|&(height, margins, operations, pending)| (height, margins, operations, pending, true));
        for (height, margins, operations, pending, edit_a) in original.chain(additional.iter().copied()) {
            let has_insert = height == 24 && operations.windows(2).any(|ops| ops[0].0 == b"\x1b[L");
            let paths: &[&[usize]] = if has_insert { &[&[], &[22], &[23], &[25], &[26], &[23, 25], &[25, 23]] } else { &[&[]] };
            for &resize_after_insert in paths {
                let short = visits(100, height, margins, operations, pending, edit_a, resize_after_insert);
                let long = visits(5_000, height, margins, operations, pending, edit_a, resize_after_insert);
                for (index, (short, long)) in short.into_iter().zip(long).enumerate() {
                    assert!(long <= short + 16, "scroll {} {operations:?}: {short} visits vs {long}", index + 1);
                }
            }
        }
    }

    #[test]
    fn returning_unrestored_recording_edits_preserves_the_resize_quota() {
        let mut model = Model::new(80, 72, 216, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        let mut text = vec![b'A'; 2_800];
        text.extend_from_slice(b"\r\n");
        model.feed(0, &text, 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&text).unwrap()));
        for edit in 0..33 {
            let input = format!("\x1b[1;{}H+\x1b[{};1H\x1b[L", edit + 1, 35 - edit);
            model.feed(0, input.as_bytes(), 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
        }
        model.resize(80, 71).unwrap();
        let required = model.resize_required(80, 72);
        model.set_limit(required).unwrap();
        model.resize(80, 72).unwrap();
        assert!(model.quota_bytes() <= required);
        model.set_limit(u64::MAX).unwrap();
        model.cutoff_recording(1, 2, false).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(&"+".repeat(33)));
        assert_eq!(row_text(&mut model, 0), "+".repeat(33) + &"A".repeat(47));
        model.flush(0).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
    }

    #[test]
    fn a_height_resize_reserves_distinct_revised_history_rows() {
        let rows = 499;
        let mut model = Model::new(4, rows + 3, 2 * rows, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        let input = b"A\r\n".repeat(rows);
        model.feed(0, &input, 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&input).unwrap()));
        let edits: String = (1..=rows).map(|row| format!("\x1b[{row};1HB")).collect();
        model.feed(0, edits.as_bytes(), 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
        let required = model.resize_required(4, 3);
        model.set_limit(required).unwrap();
        model.resize(4, 3).unwrap();
        assert!(model.quota_bytes() <= required);
        // The final two screen slots have not yet been materialized.
        assert_eq!(model.history.terminal_pending().0, (rows - 2) as u64);
        let cutoff = model.preflight(2, 0, &[], 1).unwrap();
        model.set_limit(cutoff).unwrap();
        model.cutoff_recording(1, 2, false).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(&vec!["B"; rows].join("\r\n")));
        model.flush(0).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
    }

    #[test]
    fn height_resize_moves_an_edited_row_at_the_advertised_limit_after_scrolling() {
        let owners = 498;
        let height = owners + 5;
        let mut model = Model::new(4, height, height + 100, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        let runs: Vec<_> = (0..owners + 2).map(|index| [b'A' + (index % 24) as u8; 4]).collect();
        let mut input: Vec<_> = runs.iter().flatten().copied().collect();
        input.extend_from_slice(b"\r\n");
        model.feed(0, &input, 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&input).unwrap()));
        let edits: String = (3..=owners + 2).rev().map(|row| format!("\x1b[{row};1H+")).collect();
        model.feed(0, edits.as_bytes(), 1).unwrap();
        model.feed(0, b"\x1b[2;1H\x1b[L\x1b[3;1HZZZZ\x1b[2;3r\x1b[2S\x1b[r", 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(&format!("ZZZZ{}", "+".repeat(owners))));
        // Give the row at the top a fresh write before it moves to scrollback.
        model.feed(0, b"\x1b[HA", 1).unwrap();
        assert_eq!(model.screen[0].terminal_pending().0, 1);
        let required = model.resize_required(4, height - 1);
        model.set_limit(required).unwrap();
        model.resize(4, height - 1).unwrap();
        assert_eq!(model.history[0].terminal_pending().0, 1);
        assert!(model.quota_bytes() <= required);
        let edits: String = runs.iter().enumerate().skip(2)
            .map(|(index, run)| format!("\x1b[{};1H{}", index + 1, char::from(run[0]))).collect();
        model.set_limit(u64::MAX).unwrap();
        model.feed(0, edits.as_bytes(), 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
        model.cutoff_recording(1, 2, false).unwrap();
        let restored: String = runs[2..].iter().map(|run| char::from(run[0])).collect();
        assert_eq!(model.terminal_log.bytes, utf16le(&format!("\r\nA\r\n{restored}")));
        model.flush(0).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
    }

    #[test]
    fn restoring_shared_history_owners_keeps_overlapping_index_entries() {
        let mut history = Scrollback::new(200);
        let mut shared = Row::new(-1, 4);
        let mut other = Row::new(-2, 4);
        for owner in -128..0 {
            shared.inherit_scroll_revision(owner);
            if owner % 2 == 0 { other.inherit_scroll_revision(owner); }
        }
        history.push(shared);
        history.push(other);
        for owner in -128..0 {
            assert_eq!(history.next_inherited_revision_row(owner, 0), Some(0));
            history.release_inherited_revision(0, owner);
            assert_eq!(history.next_inherited_revision_row(owner, 0), (owner % 2 == 0).then_some(1));
            assert_eq!(history[0].shortened_submission(), owner != -1);
        }
        assert!(history[1].shortened_submission());
    }

    #[test]
    fn restoring_a_visible_edit_skips_unrelated_inherited_history() {
        let measure = |groups: usize| {
            let mut model = Model::new(4, 24, groups * 5 + 100, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let archive = b"\x1b[HAAAABBBBCCCCDDDD\r\n\x1b[4;1H+\x1b[3;1H+\x1b[2;1H\x1b[L\x1b[3;1HZZZZ\x1b[2;3r\x1b[2S\x1b[r\x1b[5S";
            for index in 0..groups {
                model.feed(0, archive, 1).unwrap();
                let separator = if index == 0 { "" } else { "\r\n" };
                assert_eq!(model.terminal_log.bytes, utf16le(&format!("{separator}AAAABBBBCCCCDDDD\r\nZZZZ++")));
            }
            let edit = b"\x1b[HAAAABBBB\r\n\x1b[HX\x1b[2;1H\x1b[L\x1b[HA\x1b[H\x1b[3S";
            model.history.row_visits.set(0);
            model.feed(0, &edit.repeat(12), 1).unwrap();
            let visits = model.history.row_visits.get();
            let separator = if groups == 0 { "" } else { "\r\n" };
            let expected = format!("{separator}AAAABBBB\r\n{}", "A\r\nAAAABBBB\r\n".repeat(11));
            assert_eq!(model.terminal_log.bytes, utf16le(&expected));
            model.cutoff_recording(1, 2, false).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("A"));
            model.flush(0).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            visits
        };
        let short = measure(0);
        let long = measure(1_024);
        assert!(long <= short + 16, "short: {short} row visits, long: {long}");
    }

    #[test]
    fn returning_a_restored_split_does_not_walk_unchanged_wrapped_history() {
        let measure = |archived: usize| {
            let mut model = Model::new(2, 24, archived + 100, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let body = b"BD".repeat(archived + 23);
            for chunk in body.chunks(2048) {
                model.feed(0, chunk, 1).unwrap();
                assert!(model.terminal_log.bytes.is_empty());
            }
            model.feed(0, b"\r\n", 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(&format!("{}\r\n", "BD".repeat(archived + 23))));
            model.feed(0, b"\x1b[1;2HD\xcc\x81\x1b[2;1H\x1b[L\x1b[1;2HD", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.resize(2, 23).unwrap();
            model.history.row_visits.set(0);
            model.feed(0, b"\x1b[H", 1).unwrap();
            model.resize(2, 24).unwrap();
            let visits = model.history.row_visits.get();
            assert!(model.terminal_log.bytes.is_empty());
            model.feed(0, b"\x1b[H\r\n", 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("D\r\n"));
            model.cutoff_recording(1, 2, false).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            visits
        };
        let short = measure(128);
        let long = measure(4_096);
        assert!(long <= short + 16, "short: {short} row visits, long: {long}");
    }

    #[test]
    fn unchanged_visible_tab_does_not_extend_index_comparison_into_history() {
        let measure = |archived: usize, tab_row: usize| {
            let mut model = Model::new(4, 24, archived + 80, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let tab = (archived + tab_row - 1) * 4 + 1;
            let body = vec![b'A'; (archived + 23) * 4];
            let input = [&body[..tab], b"\t", &body[tab + 2..], b"\r\n"].concat();
            let recorded = feed_large_recording_setup(&mut model, &input);
            assert_eq!(recorded, utf16le(std::str::from_utf8(&input).unwrap()));
            let cycle = b"\x1b[17;1HX\x1b[20;1H\x1bD\x1b[17;1HY\x1b[20;4HAA";
            model.feed(0, &cycle.repeat(2), 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.history.row_visits.set(0);
            model.feed(0, &cycle.repeat(8), 1).unwrap();
            let visits = model.history.row_visits.get();
            assert!(model.terminal_log.bytes.is_empty());
            let edited = model.history.len() + 16;
            assert_eq!(row_text(&mut model, edited), if tab_row == 17 { "Y  A" } else { "YAAA" }.to_string());
            model.cutoff_recording(1, 2, false).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("YAA"));
            model.flush(0).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            visits
        };
        for tab_row in [13, 17] {
            let short = measure(128, tab_row);
            let long = measure(32_768, tab_row);
            assert!(long <= short + 128, "row {tab_row}, short history: {short} visits, long history: {long} visits");
        }
    }

    #[test]
    fn replacing_a_tab_with_spaces_does_not_scan_the_archived_prefix_on_index() {
        let measure = |archived: usize| {
            let width = 80;
            let mut model = Model::new(width, 24, archived + 80, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let tab = (archived + 16) * width + 1;
            let body = vec![b'A'; (archived + 23) * width];
            let input = [&body[..tab], b"\t", &body[tab + 7..], b"\r\n"].concat();
            let recorded = feed_large_recording_setup(&mut model, &input);
            assert_eq!(recorded, utf16le(std::str::from_utf8(&input).unwrap()));
            model.feed(0, b"\x1b[17;2H       ", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            let cycle = b"\x1b[17;1HX\x1b[20;1H\x1bD\x1b[17;1HY\x1b[20;80HAA";
            model.feed(0, &cycle.repeat(2), 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.history.row_visits.set(0);
            model.feed(0, &cycle.repeat(8), 1).unwrap();
            let visits = model.history.row_visits.get();
            assert!(model.terminal_log.bytes.is_empty());
            let edited = model.history.len() + 16;
            assert_eq!(row_text(&mut model, edited), format!("Y       {}", "A".repeat(width - 8)));
            model.cutoff_recording(1, 2, false).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("Y       AA"));
            model.flush(0).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            visits
        };
        let short = measure(128);
        for archived in [1_024, 3_000] {
            let long = measure(archived);
            assert!(long <= short + 128, "history {archived}: {long} visits, short history: {short} visits");
        }
    }

    #[test]
    fn repeatedly_indexing_an_edited_line_does_not_walk_its_archived_prefix() {
        let measure = |archived: usize, prefix: &[u8], columns: usize| {
            let mut model = Model::new(4, 24, archived + 80, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let tail = vec![b'A'; (archived + 23) * 4 - columns];
            let original = [prefix, &tail, b"\r\n"].concat();
            let recorded = feed_large_recording_setup(&mut model, &original);
            assert_eq!(recorded, utf16le(std::str::from_utf8(&original).unwrap()));
            let cycle = b"\x1b[17;1HX\x1b[20;1H\x1bD\x1b[17;1HY\x1b[20;4HAA";
            model.feed(0, &cycle.repeat(2), 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.history.row_visits.set(0);
            model.feed(0, &cycle.repeat(8), 1).unwrap();
            let visits = model.history.row_visits.get();
            assert!(model.terminal_log.bytes.is_empty());
            let edited = model.history.len() + 16;
            assert_eq!(row_text(&mut model, edited), "YAAA".to_string());
            model.cutoff_recording(1, 2, false).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("YAA"));
            model.flush(0).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            visits
        };
        for (prefix, columns) in [(b"A".as_slice(), 1), ("é".as_bytes(), 1), ("界".as_bytes(), 2), (b"\t".as_slice(), 3)] {
            let short = measure(128, prefix, columns);
            let long = measure(32_768, prefix, columns);
            assert!(long <= short + 128, "prefix {prefix:?}, short: {short} visits, long: {long} visits");
        }
    }

    #[test]
    fn undo_beside_an_outstanding_edit_does_not_walk_archived_rows() {
        let measure = |archived: usize| {
            let mut model = Model::new(4, 24, archived + 80, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let body = vec![b'A'; (archived + 23) * 4];
            let original = [body.as_slice(), b"\r\n"].concat();
            let recorded = feed_large_recording_setup(&mut model, &original);
            assert_eq!(recorded, utf16le(std::str::from_utf8(&original).unwrap()));
            model.feed(0, b"\x1b[17;1HX\x1b[20;1H\x1b[L\x1b[22;1HY\x1b[18;1HX", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            let undo = b"\x1b[18;1HA\x1b[18;1HX".repeat(64);
            model.history.row_visits.set(0);
            model.admit(0, 0, &undo, 1).unwrap();
            model.feed(0, &undo, 1).unwrap();
            let visits = model.history.row_visits.get();
            assert!(model.terminal_log.bytes.is_empty());
            let top = model.history.len();
            for (screen_row, expected) in [(16, "XAAA"), (17, "XAAA"), (21, "YAAA")] {
                assert_eq!(row_text(&mut model, top + screen_row), expected);
            }
            model.cutoff_recording(1, 2, false).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("XX\r\nY"));
            model.flush(0).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            visits
        };
        let short = measure(128);
        let long = measure(32_768);
        assert!(long <= short + 128, "short history: {short} visits, long history: {long} visits");
    }

    #[test]
    fn recording_end_index_keeps_its_charged_capacity_when_a_wraparound_key_is_removed() {
        let mut ends = RecordingEnds::new(8);
        let allocated = ends.tree.len() * size_of::<u32>();
        assert_eq!(allocated, RecordingEnds::required(8));
        ends.set(15, true);
        ends.set(17, true);
        assert_eq!(ends.last_before(18), Some(17));
        ends.set(17, false);
        assert_eq!(ends.last_before(18), Some(15));
        ends.set(15, false);
        assert_eq!(ends.last_before(18), None);
        assert_eq!(ends.tree.len() * size_of::<u32>(), allocated);
    }

    #[test]
    fn first_revised_row_reserves_and_charges_the_deque_allocation() {
        let mut history = Scrollback::new(1000);
        let initial = history.owned_bytes(1000);
        let index_bytes = (size_of::<RevisionRows>() + 8 * size_of::<usize>()) as u64;
        assert!(history.revision_growth(1) >= index_bytes);
        assert!(history.revision_growth(2) >= index_bytes);
        assert!(history.revision_growth(3) >= index_bytes);
        history.charge.insert_revision(0);
        assert_eq!(history.owned_bytes(1000) - initial, index_bytes);
        history.charge.remove_revision(0);
        assert_eq!(history.owned_bytes(1000), initial);
    }

    #[test]
    fn shrinking_height_reserves_the_archived_revision_positions() {
        for receive_only in [false, true] {
            for edits in [0, 1, 2, 3, 4, 15, 16] {
                let mut model = Model::new(80, 24, 1000, 1);
                if receive_only { model.set_receive_only(); }
                let flags = if receive_only { 2 } else { 1 };
                model.begin_recording(flags, 1).unwrap();
                model.feed(0, &b"A\r\n".repeat(23), flags).unwrap();
                for row in 1..=edits {
                    model.feed(0, format!("\x1b[{row};1HX").as_bytes(), flags).unwrap();
                }
                let required = model.resize_required(80, 8);
                model.set_limit(required - 1).unwrap();
                assert!(matches!(model.prepare_resize(80, 8), Err(5)));
                assert_eq!(model.screen_rows, 24);
                assert!(model.history.is_empty());
                model.set_limit(required).unwrap();
                model.resize(80, 8).unwrap();
                assert!(model.quota_bytes() <= required, "{receive_only}, {edits}: {} > {required}", model.quota_bytes());
                assert_eq!(model.history.len(), if receive_only { 0 } else { 16 });
                if !receive_only { assert_eq!(model.history.terminal_pending().0, edits as u64); }
                assert_eq!(model.screen_rows, 8);
            }
        }
    }

    #[test]
    fn shrinking_height_with_recording_off_stays_within_the_resize_charge() {
        for receive_only in [false, true] {
            let mut model = Model::new(80, 24, 1000, 1);
            if receive_only { model.set_receive_only(); }
            model.feed(0, &b"A\r\n".repeat(23), 0).unwrap();
            let required = model.resize_required(80, 8);
            model.set_limit(required).unwrap();
            model.resize(80, 8).unwrap();
            assert!(model.owned() <= required, "{receive_only}: {} > {required}", model.owned());
        }
    }

    #[test]
    fn undo_on_screen_preserves_the_archived_split_without_walking_its_gaps() {
        let upper = format!("{}D", "B".repeat(79));
        let lower = "A".repeat(80);
        let original = format!("{upper}{lower}\r\n");
        let edit = b"\x1b[1;1HZ\x1b[1;1HA".repeat(64);
        let measure = |repetitions| {
            let mut model = Model::new(80, 24, 100_000, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            model.feed(0, original.as_bytes(), 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(&original));
            model.feed(0, b"\x1b[1;80HX", 1).unwrap();
            for _ in 1..repetitions {
                model.feed(0, b"\x1b[2;1H\x1b[20L\x1b[20S", 1).unwrap();
                assert!(model.terminal_log.bytes.is_empty());
            }
            model.feed(0, b"\x1b[2;1H\x1b[20L\x1b[21S", 1).unwrap();
            model.history.row_visits.set(0);
            model.admit(0, 0, &edit, 1).unwrap();
            model.feed(0, &edit, 1).unwrap();
            let visits = model.history.row_visits.get();
            assert!(model.terminal_log.bytes.is_empty());
            let screen_top = model.history.len();
            assert_eq!(row_text(&mut model, screen_top), lower);
            model.cutoff_recording(1, 2, false).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("X\r\nA"));
            model.flush(0).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            visits
        };
        let short = measure(24);
        let long = measure(4_800);
        assert!(long <= short + 128, "480 gaps: {short} visits, 96,000 gaps: {long} visits");
    }

    #[test]
    fn a_two_row_scroll_does_not_revisit_archived_recording_gaps() {
        for command in [b"\x1b[S", b"\x1b[T"] {
            let batch = command.repeat(120);
            let count_visits = |repetitions| {
                let mut model = Model::new(4, 512, 50_000, 1);
                model.terminal_threshold = 0;
                model.begin_recording(1, 1).unwrap();
                model.feed(0, b"AAAABBBB\r\n", 1).unwrap();
                assert_eq!(model.terminal_log.bytes, utf16le("AAAABBBB\r\n"));
                model.feed(0, b"\x1b[H!\x1b[2;1H\x1b[128L\x1b[126S", 1).unwrap();
                assert!(model.terminal_log.bytes.is_empty());
                for _ in 0..repetitions {
                    model.feed(0, b"\x1b[3;1H\x1b[128L\x1b[128S", 1).unwrap();
                    assert!(model.terminal_log.bytes.is_empty());
                }
                model.feed(0, b"\x1b[1;2r", 1).unwrap();
                model.history.row_visits.set(0);
                model.admit(0, 0, &batch, 1).unwrap();
                model.feed(0, &batch, 1).unwrap();
                let visits = model.history.row_visits.get();
                assert!(model.terminal_log.bytes.is_empty());
                model.cutoff_recording(1, 2, false).unwrap();
                assert_eq!(model.terminal_log.bytes, utf16le("!"));
                model.flush(0).unwrap();
                assert!(model.terminal_log.bytes.is_empty());
                visits
            };
            let short = count_visits(1);
            let long = count_visits(256);
            assert!(long <= short + 120, "{command:?} visited {short} rows with short history and {long} with long history");
        }
    }

    fn feed_large_recording_setup(model: &mut Model, input: &[u8]) -> Vec<u8> {
        // Keep the same physical grid and history while allowing the writer
        // to accept the large initial line over several bounded effects.
        let threshold = model.terminal_threshold;
        model.terminal_threshold = 32_768;
        let mut body = Vec::new();
        for chunk in input.chunks(16_384) {
            model.feed(0, chunk, 1).unwrap();
            assert_eq!(model.effects().recording_refused, 0);
            body.extend_from_slice(&model.terminal_log.bytes);
        }
        model.terminal_threshold = threshold;
        body
    }

    fn receive_terminal_body(model: &mut Model, packets: &[&[u8]], limit: u64, max_history_visits: usize) -> Vec<u8> {
        model.set_limit(limit).unwrap();
        let mut output = Vec::new();
        for packet in packets {
            model.history.row_visits.set(0);
            model.admit(0, 0, packet, 1).unwrap();
            assert!(model.history.row_visits.get() <= max_history_visits);
            model.feed(0, packet, 1).unwrap();
            assert_eq!(model.effects().recording_refused, 0);
            output.extend_from_slice(&model.terminal_log.bytes);
        }
        output
    }

    fn check_last_display_row(model: &mut Model, expected: &[u8]) {
        let cursor = model.snapshot().unwrap().cursor_row;
        assert!(cursor > 0);
        let row = row_text(model, (cursor - 1) as usize);
        assert_eq!(row.as_bytes(), expected.strip_suffix(b"\r\n").unwrap());
    }

    fn assert_scrollback_totals(model: &Model) {
        let history = &model.history;
        assert_eq!(history.charge.bytes, history.iter().map(Row::bytes).sum());
        let revisions = history.charge.revisions.as_ref();
        let actual: Vec<_> = revisions.into_iter().flat_map(|rows| rows.positions.iter().map(|position| position - rows.front)).collect();
        let expected: Vec<_> = history.iter().enumerate().filter_map(|(index, row)| row.may_revise_submitted_text().then_some(index)).collect();
        assert_eq!(actual, expected);
        let expected = history.iter().rposition(|row| !row.recording_continues()).map_or(0, |end| end + 1);
        assert_eq!(history.open_split_recording_start(), expected);
        assert_eq!(history.pending_units(), history.iter().map(Row::pending_units).sum());
        assert_eq!(history.cell_capacity(), history.iter().map(|row| row.cells.capacity() as u64).sum());
        assert_eq!(model.owned_bytes(), model.owned());
        assert!(history.len() + model.screen.len() <= model.retained);
    }

    #[test]
    fn height_only_resize_visits_a_bounded_number_of_history_rows() {
        let bases = [257, 263];
        for input in [b"\x1b[1;1H\x1b[s".as_slice(), b"\x1b[1;1Hx".as_slice()] {
            let mut model = Model::new(12, 40, 4096, 1);
            model.feed(0, &b"a\r\n".repeat(4095), 0).unwrap();
            loop {
                match model.prepare_history(bases, true) {
                    Ok(4096) => break,
                    Err(BUSY) => continue,
                    result => panic!("Unexpected history preparation result: {result:?}"),
                }
            }
            model.feed(0, input, 0).unwrap();
            model.history.row_visits.set(0);
            model.resize(12, 39).unwrap();
            let shrink = model.history.row_visits.replace(0);
            model.resize(12, 40).unwrap();
            let grow = model.history.row_visits.get();
            assert!(shrink <= 2 && grow <= 2, "{input:?}: shrink {shrink}, grow {grow}");
            assert!(model.history.index_is_current());
        }
    }

    #[test]
    fn text_preflight_only_revisits_wrapped_history_for_normal_text_work() {
        let mut model = Model::new(2, 40, 4096, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        let original = vec![b'X'; 8192];
        model.feed(0, &original, 1).unwrap();
        model.feed(0, b"\x1b[?1049h", 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(&"X".repeat(8192)));
        assert_eq!(model.history.len(), 4056);

        for input in [b"\x1b[5n".as_slice(), b"z", b"\x1b[2J", b"\x1b[?1049l"] {
            model.history.row_visits.set(0);
            model.preflight(0, 0, input, 1).unwrap();
            assert_eq!(model.history.row_visits.get(), 0, "{input:?}");
        }

        model.resize(2, 39).unwrap();
        let edit_and_submit = b"\x1b[?1049l\x1b[HZ\r\n";
        let mut leave = b"\x1b[?1049l".to_vec();
        leave.resize(edit_and_submit.len(), 0);
        model.history.row_visits.set(0);
        let leave_required = model.preflight(0, 0, &leave, 1).unwrap();
        assert_eq!(model.history.row_visits.get(), 0);
        let edit_required = model.preflight(0, 0, edit_and_submit, 1).unwrap();
        assert_eq!(edit_required, leave_required);
        assert_eq!(model.history.row_visits.get(), 0);
        let mut edit_before_reset = edit_and_submit.to_vec();
        edit_before_reset.extend_from_slice(b"\x1bc");
        assert!(model.preflight(0, 0, &edit_before_reset, 1).unwrap() >= edit_required);

        model.set_limit(edit_required).unwrap();
        model.admit(0, 0, edit_and_submit, 1).unwrap();
        model.feed(0, edit_and_submit, 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le("Z\r\n"));
        check_last_display_row(&mut model, b"ZX\r\n");
        assert!(model.quota_bytes() <= edit_required);

        model.history.row_visits.set(0);
        model.preflight(0, 0, b"\x1b[5n", 1).unwrap();
        assert_eq!(model.history.row_visits.get(), 0);
    }

    fn full_terminal_recording_grid() -> Model {
        let mut model = Model::new(2, 40, 4096, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        model.feed(0, &vec![b'X'; 8192], 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
        assert_eq!(model.history.len(), 4056);
        assert_eq!(model.history.terminal_pending().0, 4056 * 2);
        model
    }

    #[test]
    fn reverse_index_after_screen_return_does_not_visit_recorded_history() {
        for (start, end) in [(1, 0), (20, 18)] {
            let mut model = full_terminal_recording_grid();
            model.feed(0, format!("\x1b[{start};1H").as_bytes(), 1).unwrap();
            let first = model.screen[0].id;
            model.feed(0, b"\x1b[?1049h", 1).unwrap();

            assert_eq!(model.terminal_log.bytes, [b'X', 0].repeat(8192));
            let input = b"\x1b[?1049l\x1bM";
            model.history.row_visits.set(0);
            let required = model.preflight(0, 0, input, 1).unwrap();
            assert_eq!(model.history.row_visits.get(), 0, "starting row {start}");
            model.set_limit(required).unwrap();
            model.admit(0, 0, input, 1).unwrap();
            model.feed(0, input, 1).unwrap();

            assert_eq!(model.cursor_row, end);
            assert_eq!(model.screen[usize::from(start == 1)].id, first);
            assert_eq!(model.history.len(), 4056);
            assert!(model.terminal_log.bytes.is_empty());
        }
    }

    #[test]
    fn text_after_hard_reset_does_not_visit_the_discarded_history() {
        let mut model = Model::new(2, 40, 4096, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        model.feed(0, &vec![b'X'; 8192], 1).unwrap();
        model.feed(0, b"\x1b[?1049h", 1).unwrap();
        model.history.row_visits.set(0);
        model.preflight(0, 0, b"\x1bcX", 1).unwrap();
        assert_eq!(model.history.row_visits.get(), 0);

        model.resize(3, 40).unwrap();
        model.history.row_visits.set(0);
        model.preflight(0, 0, b"\x1bcX\x1b[?1049h", 1).unwrap();
        assert_eq!(model.history.row_visits.get(), 0);
        let input = b"\x1bcX\r\n";
        let required = model.preflight(0, 0, input, 1).unwrap();
        model.set_limit(required).unwrap();
        model.admit(0, 0, input, 1).unwrap();
        model.feed(0, input, 1).unwrap();
        assert!(model.history.is_empty());
        assert_eq!(model.terminal_log.bytes, utf16le("\r\nX\r\n"));
    }

    #[test]
    fn tab_and_downward_row_shifts_do_not_charge_recorded_scrollback() {
        for input in [b"\x1b[?1049l\x1b[40;2H\t".as_slice(), b"\x1b[?1049l\x1b[H\x1b[T", b"\x1b[?1049l\x1b[H\x1b[L"] {
            let mut model = full_terminal_recording_grid();
            let first = model.screen[0].id;
            let tab_revision = model.screen[39].tab_revision;
            model.feed(0, b"\x1b[?1049h", 1).unwrap();
            model.history.row_visits.set(0);
            let required = model.preflight(0, 0, input, 1).unwrap();
            assert_eq!(model.history.row_visits.get(), 0, "{input:?}");
            if input.ends_with(b"\t") {
                let control = model.preflight(0, 0, b"\x1b[?1049l\x1b[40;2H\0", 1).unwrap();
                assert_eq!(required, control);
            }
            model.set_limit(required).unwrap();
            model.admit(0, 0, input, 1).unwrap();
            model.feed(0, input, 1).unwrap();

            assert!(model.terminal_log.bytes.is_empty());
            assert_eq!(model.history.len(), 4056);
            if input.ends_with(b"\t") {
                assert_eq!((model.cursor_row, model.column), (39, 1));
                assert_eq!(model.screen[39].tab_revision, tab_revision);
            } else {
                assert_eq!(model.screen[1].id, first);
            }
        }
    }

    #[test]
    fn text_after_erasing_scrollback_only_reserves_the_surviving_rows() {
        let mut model = Model::new(2, 40, 4096, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        model.feed(0, &vec![b'X'; 8192], 1).unwrap();
        model.feed(0, b"\x1b[?1049h", 1).unwrap();
        let prior_edit = model.preflight(0, 0, b"\x1b[?1049l\x1b[20;1HZ\r\n", 1).unwrap();
        let prior_edit_and_clear = model.preflight(0, 0, b"\x1b[?1049l\x1b[20;1HZ\r\n\x1b[3J", 1).unwrap();
        assert!(prior_edit_and_clear >= prior_edit);
        let clear_on_alternate = model.preflight(0, 0, b"\x1b[3J\x1b[?1049l\x1b[20;1HZ\r\n", 1).unwrap();
        assert!(clear_on_alternate >= prior_edit);

        let input = b"\x1b[?1049l\x1b[20;1H\x1b[3JZ\r\n";
        model.history.row_visits.set(0);
        let required = model.preflight(0, 0, input, 1).unwrap();
        assert_eq!(model.history.row_visits.get(), 0);
        assert_eq!(required, prior_edit_and_clear);
        model.set_limit(required).unwrap();
        model.admit(0, 0, input, 1).unwrap();
        model.feed(0, input, 1).unwrap();

        assert!(model.history.is_empty());
        assert_eq!(model.terminal_log.bytes, utf16le("Z\r\n"));
        check_last_display_row(&mut model, b"ZX\r\n");
    }

    #[test]
    fn graphics_on_a_new_logical_line_do_not_charge_the_previous_submission() {
        let mut model = Model::new(2, 40, 4096, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        let mut submitted = vec![b'X'; 8192];
        model.feed(0, &submitted, 1).unwrap();
        model.feed(0, b"\r\n", 1).unwrap();
        submitted.extend_from_slice(b"\r\n");
        assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&submitted).unwrap()));

        for input in [b"A".as_slice(), b"AB", "界".as_bytes()] {
            let nul = vec![0; input.len()];
            let limit = model.preflight(0, 0, &nul, 1).unwrap();
            model.history.row_visits.set(0);
            assert_eq!(model.preflight(0, 0, input, 1).unwrap(), limit, "{input:?}");
            assert_eq!(model.history.row_visits.get(), 0);
        }

        let limit = model.preflight(0, 0, b"\0", 1).unwrap();
        model.set_limit(limit).unwrap();
        model.admit(0, 0, b"A", 1).unwrap();
        model.feed(0, b"A", 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
        let limit = model.preflight(0, 0, b"\r\n", 1).unwrap();
        model.set_limit(limit).unwrap();
        model.admit(0, 0, b"\r\n", 1).unwrap();
        model.feed(0, b"\r\n", 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le("A\r\n"));
    }

    #[test]
    fn split_graphics_on_the_same_unsubmitted_line_fit_the_single_batch_limit() {
        for columns in [2, 80] {
            for batches in [vec![b"AB".as_slice()], vec![b"A".as_slice(), b"B".as_slice()]] {
                let mut model = Model::new(columns, 40, 1024, 1);
                model.terminal_threshold = 0;
                model.begin_recording(1, 1).unwrap();
                let mut previous = vec![b'X'; 1024 * columns];
                model.feed(0, &previous, 1).unwrap();
                model.feed(0, b"\r\n", 1).unwrap();
                previous.extend_from_slice(b"\r\n");
                assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&previous).unwrap()));

                let limit = model.preflight(0, 0, b"AB", 1).unwrap();
                model.set_limit(limit).unwrap();
                for batch in batches {
                    model.history.row_visits.set(0);
                    model.admit(0, 0, batch, 1).unwrap();
                    assert_eq!(model.history.row_visits.get(), 0, "{columns} columns, {batch:?}");
                    model.feed(0, batch, 1).unwrap();
                    assert!(model.terminal_log.bytes.is_empty());
                }
                let required = model.preflight(0, 0, b"\r\n", 1).unwrap();
                model.set_limit(required).unwrap();
                model.admit(0, 0, b"\r\n", 1).unwrap();
                model.feed(0, b"\r\n", 1).unwrap();
                assert_eq!(model.terminal_log.bytes, utf16le("AB\r\n"));
            }
        }
    }

    #[test]
    fn unsubmitted_line_input_fits_the_same_limit_across_receive_boundaries() {
        let halfwidth = "ｱ".as_bytes();
        for (prefix, grouped, split, expected) in [
            (b"ABC".as_slice(), b"D".as_slice(), vec![b"D".as_slice()], b"ABCD\r\n".as_slice()),
            (b"".as_slice(), b"ABCD".as_slice(), vec![b"ABC".as_slice(), b"D".as_slice()], b"ABCD\r\n".as_slice()),
            (b"".as_slice(), "ｱB".as_bytes(), vec![halfwidth, b"B".as_slice()], "ｱB\r\n".as_bytes()),
            (b"A".as_slice(), b"\rB".as_slice(), vec![b"\r".as_slice(), b"B".as_slice()], b"B\r\n".as_slice()),
        ] {
            for batches in [vec![grouped], split] {
                let mut model = Model::new(2, 40, 4096, 1);
                model.terminal_threshold = 0;
                model.begin_recording(1, 1).unwrap();
                model.feed(0, &vec![b'X'; 8192], 1).unwrap();
                model.feed(0, b"\r\n", 1).unwrap();
                if !prefix.is_empty() {
                    model.feed(0, prefix, 1).unwrap();
                    assert!(model.terminal_log.bytes.is_empty());
                }

                let limit = model.preflight(0, 0, &vec![0; grouped.len()], 1).unwrap();
                model.set_limit(limit).unwrap();
                for batch in batches {
                    model.history.row_visits.set(0);
                    assert_eq!(model.admit(0, 0, batch, 1), Ok(()), "{prefix:?} then {batch:?}");
                    assert_eq!(model.history.row_visits.get(), 0);
                    model.feed(0, batch, 1).unwrap();
                    assert!(model.terminal_log.bytes.is_empty());
                }
                let required = model.preflight(0, 0, b"\r\n", 1).unwrap();
                model.set_limit(required).unwrap();
                model.admit(0, 0, b"\r\n", 1).unwrap();
                model.feed(0, b"\r\n", 1).unwrap();
                assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&expected).unwrap()));
            }
        }
    }

    #[test]
    fn first_visible_line_can_be_independent_of_scrollback() {
        let mut model = Model::new(8, 40, 8192, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        model.feed(0, &vec![b'X'; 32768], 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
        model.feed(0, &b"\x1bE".repeat(40), 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
        model.feed(0, b"\x1b[H", 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
        assert!(!model.history.back().unwrap().soft);
        assert_eq!(model.history.terminal_pending().0, 32768);

        let limit = model.preflight(0, 0, b"\0", 1).unwrap();
        model.history.row_visits.set(0);
        assert_eq!(model.preflight(0, 0, b"A", 1).unwrap(), limit);
        assert!(model.history.row_visits.get() <= 1);
        model.set_limit(limit).unwrap();
        model.admit(0, 0, b"A", 1).unwrap();
        model.feed(0, b"A", 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
    }

    #[test]
    fn wrapping_an_independent_line_still_reserves_pending_retirement() {
        for (retained, retires) in [(128, true), (256, false)] {
            let mut model = Model::new(2, 40, retained, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            model.feed(0, &vec![b'X'; 256], 1).unwrap();
            model.feed(0, b"\x1bE", 1).unwrap();
            let outside = if retires { (128 - 40) * 2 } else { 0 };
            assert_eq!(model.terminal_log.bytes, utf16le(&"X".repeat(outside)));
            let required = model.preflight(0, 0, b"ABC", 1).unwrap();
            model.set_limit(required - 1).unwrap();
            assert_eq!(model.admit(0, 0, b"ABC", 1), Err(2));
            model.set_limit(required).unwrap();
            model.admit(0, 0, b"ABC", 1).unwrap();
            model.feed(0, b"ABC", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.cutoff_recording(1, 2, false).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(&("X".repeat(256 - outside) + "\r\nABC")));
        }
    }

    #[test]
    fn independent_wrap_reserves_retirement_of_an_earlier_edited_line() {
        let mut model = Model::new(2, 40, 128, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        model.feed(0, &vec![b'X'; 256], 1).unwrap();
        model.feed(0, b"\r\n", 1).unwrap();
        model.feed(0, b"\x1b[HZ\x1b[40;1H", 1).unwrap();
        assert_eq!(model.screen[0].terminal_pending().0, 1);
        assert_eq!(model.history.terminal_pending().0, 0);

        let nul = model.preflight(0, 0, b"\0\0\0", 1).unwrap();
        let required = model.preflight(0, 0, b"ABC", 1).unwrap();
        assert_eq!(required, nul);
        model.set_limit(required).unwrap();
        model.admit(0, 0, b"ABC", 1).unwrap();
        model.feed(0, b"ABC", 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
        model.cutoff_recording(1, 2, false).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le("Z\r\nABC"));
    }

    #[test]
    fn two_short_lines_fit_a_fixed_limit_in_either_receive_grouping() {
        for batches in [vec![b"A\r\nB\r\n".as_slice()], vec![b"A\r\n".as_slice(), b"B\r\n".as_slice()]] {
            let mut model = Model::new(80, 40, 2500, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            feed_large_recording_setup(&mut model, &vec![b'X'; 199_200]);
            model.feed(0, b"\r\n", 1).unwrap();
            let initial_history = model.history.len();
            let limit = model.preflight(0, 0, b"\0\0\0\0\0\0", 1).unwrap();
            model.set_limit(limit).unwrap();
            let mut text = Vec::new();
            for batch in batches {
                model.history.row_visits.set(0);
                model.admit(0, 0, batch, 1).unwrap();
                assert_eq!(model.history.row_visits.get(), 0);
                model.feed(0, batch, 1).unwrap();
                text.extend_from_slice(&model.terminal_log.bytes);
            }
            assert_eq!(model.history.len(), initial_history + 2);
            assert_eq!(text, utf16le("A\r\nB\r\n"));
        }
    }

    #[test]
    fn wrapping_only_reserves_rows_retired_by_that_batch() {
        let mut model = Model::new(2, 40, 4096, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        model.feed(0, b"Q\r\n", 1).unwrap();
        model.feed(0, &vec![b'X'; 8192 - 4], 1).unwrap();
        model.feed(0, b"\x1bE", 1).unwrap();
        let limit = model.preflight(0, 0, b"\0\0\0", 1).unwrap();
        model.history.row_visits.set(0);
        assert_eq!(model.preflight(0, 0, b"ABC", 1).unwrap(), limit);
        assert!(model.history.row_visits.get() <= 1);
        model.set_limit(limit).unwrap();
        model.admit(0, 0, b"ABC", 1).unwrap();
        model.feed(0, b"ABC", 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
        let limit = model.preflight(0, 0, b"\r\n", 1).unwrap();
        model.set_limit(limit).unwrap();
        model.admit(0, 0, b"\r\n", 1).unwrap();
        model.feed(0, b"\r\n", 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(&("X".repeat(8188) + "\r\nABC\r\n")));
    }

    #[test]
    fn erase_then_write_on_an_empty_line_fits_the_same_limit_when_split() {
        for packets in [vec![b"\x1b[KB".as_slice()], vec![b"\x1b[K".as_slice(), b"B".as_slice()]] {
            let mut model = Model::new(80, 40, 2500, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            feed_large_recording_setup(&mut model, &vec![b'X'; 199_200]);
            model.feed(0, b"\r\n", 1).unwrap();
            let limit = model.preflight(0, 0, &[0; 4], 1).unwrap();
            model.set_limit(limit).unwrap();
            for packet in packets {
                model.admit(0, 0, packet, 1).unwrap();
                model.feed(0, packet, 1).unwrap();
                assert!(model.terminal_log.bytes.is_empty());
            }
            model.admit(0, 0, b"\r\n", 1).unwrap();
            model.feed(0, b"\r\n", 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("B\r\n"));
        }
    }

    #[test]
    fn submitting_a_screen_local_revision_does_not_walk_an_earlier_logical_line() {
        let mut model = Model::new(80, 40, 2500, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        feed_large_recording_setup(&mut model, &vec![b'X'; 199_200]);
        model.feed(0, b"\r\nhi\r\n", 1).unwrap();
        model.feed(0, b"\x1b[AB", 1).unwrap();
        model.history.row_visits.set(0);
        let limit = model.preflight(0, 0, b"\r\n", 1).unwrap();
        assert_eq!(model.history.row_visits.get(), 0);
        model.set_limit(limit).unwrap();
        model.admit(0, 0, b"\r\n", 1).unwrap();
        model.feed(0, b"\r\n", 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le("B\r\n"));
        check_last_display_row(&mut model, b"Bi\r\n");
    }

    #[test]
    fn wrapping_an_archive_connected_unsubmitted_line_only_reserves_retirement() {
        let mut model = Model::new(2, 40, 4096, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        model.feed(0, b"Q\r\n", 1).unwrap();
        let mut expected = vec![b'X'; 8190];
        model.feed(0, &expected, 1).unwrap();
        let limit = model.preflight(0, 0, b"\0", 1).unwrap();
        model.set_limit(limit).unwrap();
        model.admit(0, 0, b"Y", 1).unwrap();
        model.feed(0, b"Y", 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
        let limit = model.preflight(0, 0, b"\r\n", 1).unwrap();
        model.set_limit(limit).unwrap();
        model.admit(0, 0, b"\r\n", 1).unwrap();
        model.feed(0, b"\r\n", 1).unwrap();
        expected.extend_from_slice(b"Y\r\n");
        assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&expected).unwrap()));
    }

    #[test]
    fn unsubmitted_retiring_prefix_does_not_scan_for_later_revisions() {
        let mut model = Model::new(2, 40, 4096, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        model.feed(0, b"XX", 1).unwrap();
        // NEL advances without the LF capture, keeping the oldest row unwritten.
        model.feed(0, &b"\x1bE".repeat(4094), 1).unwrap();
        model.feed(0, b"Q\x1bE\x1b[39;1HZ\x1b[40;1H", 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
        assert_eq!(model.history.len(), 4056);
        assert_eq!(model.history.terminal_pending().0, 2);
        assert_eq!(model.screen[38].terminal_pending().0, 1);
        model.history.row_visits.set(0);
        let input = b"ABCDE";
        let required = model.preflight(0, 0, input, 1).unwrap();
        assert!(model.history.row_visits.get() <= 1);
        model.set_limit(required).unwrap();
        model.admit(0, 0, input, 1).unwrap();
        model.feed(0, input, 1).unwrap();
        assert_eq!(model.terminal_log.bytes, b"X\0X\0");
        model.cutoff_recording(1, 2, false).unwrap();
        let remaining: Vec<_> = "\r\nZ\r\nABCDE".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(model.terminal_log.bytes, remaining);
    }

    #[test]
    fn consecutive_screen_line_revisions_fit_the_same_limit_in_either_grouping() {
        for packets in [vec![b"B\r\nZ\r\n".as_slice()], vec![b"B\r\n".as_slice(), b"Z\r\n".as_slice()]] {
            let mut model = Model::new(80, 40, 2500, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            feed_large_recording_setup(&mut model, &vec![b'X'; 199_200]);
            model.feed(0, b"\r\nhi\r\nok\r\n\x1b[2A", 1).unwrap();
            let output = receive_terminal_body(&mut model, &packets, 80_000_000, 0);
            assert_eq!(output, utf16le("B\r\nZ\r\n"));
            check_last_display_row(&mut model, b"Zk\r\n");
            let cursor = model.snapshot().unwrap().cursor_row as usize;
            assert_eq!(row_text(&mut model, cursor - 2), "Bi");
        }
    }

    #[test]
    fn moving_between_recorded_screen_lines_keeps_revisions_within_the_screen() {
        for packets in [vec![b"B\r\n\x1b[1BZ\r\n".as_slice()], vec![b"B\r\n".as_slice(), b"\x1b[1BZ\r\n".as_slice()]] {
            let mut model = Model::new(80, 40, 2500, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            feed_large_recording_setup(&mut model, &vec![b'X'; 199_200]);
            model.feed(0, b"\r\nhi\r\nmm\r\nok\r\n\x1b[3A", 1).unwrap();
            let output = receive_terminal_body(&mut model, &packets, 80_100_000, 0);
            assert_eq!(output, utf16le("B\r\nZ\r\n"));
            check_last_display_row(&mut model, b"Zk\r\n");
            let cursor = model.snapshot().unwrap().cursor_row as usize;
            assert_eq!(row_text(&mut model, cursor - 3), "Bi");
        }
    }

    #[test]
    fn wrapping_a_recorded_screen_line_keeps_the_same_budget_when_split() {
        let mut expected = b"hi".to_vec();
        expected.extend_from_slice(&[b' '; 77]);
        expected.extend_from_slice(b"BCm\r\n");
        for (wrap, following, limit, expected) in [
            (b"BC\r\n".as_slice(), b"\r\n".as_slice(), 79_874_844, expected.as_slice()),
            (b"BC\x1b[1BZ\r\n".as_slice(), b"\x1b[1BZ\r\n".as_slice(), 80_000_000, b"oZ\r\n".as_slice()),
        ] {
            for position in [
                b"\x1b[37;80H".as_slice(),
                b"\x1b[2;39r\x1b[37;80H".as_slice(),
                b"\x1b[2;35r\x1b[37;80H".as_slice(),
            ] {
                for packets in [vec![wrap], vec![b"BC".as_slice(), following]] {
                    let mut model = recorded_screen_fixture(b"hi\r\nmm\r\nok\r\n");
                    model.feed(0, position, 1).unwrap();
                    let output = receive_terminal_body(&mut model, &packets, limit, 0);
                    let expected_body = if following == b"\r\n" { "BC\r\n" } else { "BC\r\nZ\r\n" };
                    assert_eq!(output, utf16le(expected_body));
                    if following == b"\r\n" {
                        let cursor = model.snapshot().unwrap().cursor_row as usize;
                        let rows = row_text(&mut model, cursor - 2) + &row_text(&mut model, cursor - 1);
                        assert_eq!(rows.as_bytes(), expected.strip_suffix(b"\r\n").unwrap());
                    } else {
                        check_last_display_row(&mut model, expected);
                    }
                }
            }
        }
    }

    fn recorded_screen_fixture(lines: &[u8]) -> Model {
        let mut model = Model::new(80, 40, 2500, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        let mut history = vec![b'X'; 199_200];
        history.extend_from_slice(b"\r\n");
        let body = feed_large_recording_setup(&mut model, &history);
        assert_eq!(body, utf16le(std::str::from_utf8(&history).unwrap()));
        model.feed(0, lines, 1).unwrap();
        model
    }

    #[test]
    fn wrapping_on_the_last_row_below_the_margins_does_not_scroll() {
        let mut expected = b"C".to_vec();
        expected.extend_from_slice(&[b' '; 78]);
        expected.extend_from_slice(b"B\r\n");
        for packets in [vec![b"BC".as_slice()], vec![b"B".as_slice(), b"C".as_slice()], vec![b"B\rC".as_slice()]] {
            let mut model = recorded_screen_fixture(b"hi\r\nmm\r\nok\r\n");
            model.feed(0, b"\x1b[2;35r\x1b[40;80H", 1).unwrap();
            let retained = model.history.len();
            assert!(receive_terminal_body(&mut model, &packets, 80_000_000, 0).is_empty());
            assert_eq!((model.cursor_row, model.column), (39, 1));
            assert_eq!(model.history.len(), retained);
            let model_row = model.history.len() + model.cursor_row;
            assert_eq!(receive_terminal_body(&mut model, &[b"\r\n"], 80_000_000, 0), utf16le(std::str::from_utf8(&expected).unwrap()));
            assert_eq!(row_text(&mut model, model_row), std::str::from_utf8(&expected[..80]).unwrap());
        }
    }

    #[test]
    fn moving_across_tab_stops_keeps_the_current_screen_line() {
        for packets in [vec![b"\x1b[IZ\r\n".as_slice()], vec![b"\x1b[I".as_slice(), b"Z\r\n".as_slice()]] {
            let mut model = recorded_screen_fixture(b"hi\r\nmm\r\nok\r\n");
            model.feed(0, b"\x1b[37;1H", 1).unwrap();
            let output = receive_terminal_body(&mut model, &packets, 80_000_000, 0);
            assert_eq!(output, utf16le("Z\r\n"));
            check_last_display_row(&mut model, b"hi      Z\r\n");
        }
    }

    #[test]
    fn resetting_modes_keeps_the_cursor_on_its_submitted_screen_line() {
        let reset = b"\x1b[!p";
        let edit = b"Z\r\n";
        let combined = [reset.as_slice(), edit].concat();
        for packets in [vec![combined.as_slice()], vec![reset.as_slice(), edit.as_slice()]] {
            let mut model = recorded_screen_fixture(b"hi\r\nmm\r\nok\r\n");
            model.feed(0, b"\x1b[37;1H", 1).unwrap();
            assert_eq!(receive_terminal_body(&mut model, &packets, 80_200_000, 0), utf16le("Z\r\n"));
            check_last_display_row(&mut model, b"Zi\r\n");
        }
    }

    #[test]
    fn restoring_a_visible_cursor_keeps_the_screen_local_text_estimate() {
        for (sequence, limit) in [
            (b"\x1b7\x1b8".as_slice(), 80_000_000),
            (b"\x1b[?1048h\x1b[?1048l".as_slice(), 80_400_000),
            (b"\x1b[s\x1b[u".as_slice(), 80_100_000),
        ] {
            let combined = [sequence, b"Z\r\n"].concat();
            for packets in [vec![combined.as_slice()], vec![sequence, b"Z\r\n".as_slice()]] {
                let mut model = recorded_screen_fixture(b"hi\r\nmm\r\nok\r\n");
                model.feed(0, b"\x1b[37;1H", 1).unwrap();
                let output = receive_terminal_body(&mut model, &packets, limit, 0);
                assert_eq!(output, utf16le("Z\r\n"));
                check_last_display_row(&mut model, b"Zi\r\n");
            }
        }
    }

    #[test]
    fn moving_an_archived_cursor_back_on_screen_preserves_a_new_save() {
        let position = b"\x1b[36;1H";
        let edit = b"\x1b7\x1b8Z\r\n";
        let combined = [position.as_slice(), edit].concat();
        for packets in [vec![combined.as_slice()], vec![position.as_slice(), edit.as_slice()]] {
            let mut model = recorded_screen_fixture(b"hi\r\nmm\r\nok\r\n");
            model.feed(0, b"\x1b[H", 1).unwrap();
            model.resize(80, 39).unwrap();
            assert!(model.offscreen_cursor.is_some());
            assert_eq!(receive_terminal_body(&mut model, &packets, 80_200_000, 0), utf16le("Z\r\n"));
            check_last_display_row(&mut model, b"Zi\r\n");
        }
    }

    #[test]
    fn clearing_history_releases_an_archived_cursor_before_a_new_save() {
        let clear = b"\x1b[3J";
        let edit = b"\x1b7\x1b8Z\r\n";
        let combined = [clear.as_slice(), edit].concat();
        let repeated = b"hi\r\n".repeat(38);
        for packets in [vec![combined.as_slice()], vec![clear.as_slice(), edit.as_slice()]] {
            let mut model = recorded_screen_fixture(&repeated);
            model.feed(0, b"\x1b[H", 1).unwrap();
            model.resize(80, 39).unwrap();
            assert!(model.offscreen_cursor.is_some());
            assert_eq!(receive_terminal_body(&mut model, &packets, 80_200_000, 0), utf16le("Z\r\n"));
            check_last_display_row(&mut model, b"Zi\r\n");
            assert!(model.history.is_empty());
        }
    }

    #[test]
    fn a_restored_archived_cursor_keeps_its_displayed_column_after_leaving_history() {
        let repeated = b"hi\r\n".repeat(38);
        for (prefix, suffix, expected, clears_history) in [
            (b"\x1b7\x1b[3J".as_slice(), b"\x1b8Z\r\n".as_slice(), b"Zi\r\n".as_slice(), true),
            (b"\x1b7\x1b8\x1b[3J", b"Z\r\n", b"Zi\r\n", true),
            (b"\x1b7\x1b8\x1b[1C", b"Z\r\n", b"hZ\r\n", false),
        ] {
            let combined = [prefix, suffix].concat();
            for packets in [vec![combined.as_slice()], vec![prefix, suffix]] {
                let mut model = recorded_screen_fixture(&repeated);
                model.feed(0, b"\x1b[H", 1).unwrap();
                model.resize(80, 39).unwrap();
                assert!(model.offscreen_cursor.is_some());
                assert_eq!(receive_terminal_body(&mut model, &packets, 80_200_000, 1), utf16le("Z\r\n"));
                check_last_display_row(&mut model, expected);
                assert_eq!(model.history.is_empty(), clears_history);
            }
        }
    }

    #[test]
    fn restoring_after_resize_keeps_known_screen_coordinates_for_text_admission() {
        let lines = b"hi\r\n".repeat(38);
        let mut right_edge_text = b"hi".to_vec();
        right_edge_text.extend_from_slice(&[b' '; 76]);
        right_edge_text.extend_from_slice(b"Z\r\n");
        for (retained, columns, rows, save, prefix, suffix, expected) in [
            (2500, 80, 38, b"\x1b[2;1H\x1b[s".as_slice(), b"\x1b[u\x1b[3J".as_slice(),
                b"Z\r\n".as_slice(), b"Zi\r\n".as_slice()),
            (2492, 79, 39, b"\x1b[1;80H\x1b7", b"\x1b[3J\x1b8", b"Z\r\n", right_edge_text.as_slice()),
        ] {
            let combined = [prefix, suffix].concat();
            for packets in [vec![combined.as_slice()], vec![prefix, suffix]] {
                let mut model = Model::new(80, 40, retained, 1);
                model.terminal_threshold = 0;
                model.begin_recording(1, 1).unwrap();
                feed_large_recording_setup(&mut model, &vec![b'X'; (retained - 10) * 80]);
                model.feed(0, b"\r\n", 1).unwrap();
                model.feed(0, &lines, 1).unwrap();
                model.feed(0, save, 1).unwrap();
                model.resize(columns, rows).unwrap();
                // Preserve the receive headroom after charging the fixed
                // recording index and the positioned-range cache. The cache
                // adds eight aligned bytes per row in each admission copy;
                // neither allocation disappears when ED3 clears the history.
                let row_capacity = (retained + 1).next_power_of_two() + 64 + 4;
                let cache_charge = 5 * row_capacity * 8;
                let limit = 80_200_000 + cache_charge as u64
                    + 5 * Scrollback::recording_index_required(retained) as u64;
                assert_eq!(receive_terminal_body(&mut model, &packets, limit, 1), utf16le("Z\r\n"));
                check_last_display_row(&mut model, expected);
                assert!(model.history.is_empty());
            }
        }
    }

    #[test]
    fn saved_cursor_preflight_accounts_for_eviction_and_wrap_mode_changes() {
        let lines = b"hi\r\n".repeat(38);
        for (prefix, suffix, limit) in [
            (b"\x1b[2S".as_slice(), b"\x1b[uZ\r\n".as_slice(), 80_070_000),
            (b"\x1b[?7l".as_slice(), b"\x1b[?7h\x1b7\x1b8Z\r\n".as_slice(), 80_110_000),
        ] {
            let evicts = prefix == b"\x1b[2S";
            let combined = [prefix, suffix].concat();
            for packets in [vec![combined.as_slice()], vec![prefix, suffix]] {
                let mut model;
                let expected = if evicts {
                    model = Model::new(80, 40, 2500, 1);
                    model.terminal_threshold = 0;
                    model.begin_recording(1, 1).unwrap();
                    model.feed(0, b"\r\n", 1).unwrap();
                    model.feed(0, &b"hh\r\n".repeat(38), 1).unwrap();
                    model.feed(0, b"\x1b[2;1H\x1b[s", 1).unwrap();
                    model.resize(80, 38).unwrap();
                    model.feed(0, b"\x1b[38;1H", 1).unwrap();
                    feed_large_recording_setup(&mut model, &vec![b'X'; 193_760]);
                    model.feed(0, b"\r\n", 1).unwrap();
                    model.feed(0, &lines, 1).unwrap();
                    b"Zi\r\n".to_vec()
                } else {
                    model = recorded_screen_fixture(&lines);
                    model.feed(0, b"\x1b[4;1H", 1).unwrap();
                    model.feed(0, &[b'Y'; 79], 1).unwrap();
                    model.feed(0, b"\r\n\x1b[2;80HX", 1).unwrap();
                    model.resize(80, 38).unwrap();
                    [b"hi".as_slice(), &[b' '; 77], b"Z\r\n"].concat()
                };
                assert_eq!(receive_terminal_body(&mut model, &packets, limit, 8), utf16le(if evicts { "Z\r\n" } else { "X\r\nZ\r\n" }));
                check_last_display_row(&mut model, &expected);
            }
        }
    }

    #[test]
    fn moving_an_archived_cursor_with_margins_or_index_preserves_a_new_save() {
        let repeated = b"hi\r\n".repeat(37);
        for (movement, lines) in [
            (b"\x1b[36;39r".as_slice(), b"hi\r\nmm\r\nok\r\n".as_slice()),
            (b"\x1bD".as_slice(), repeated.as_slice()),
            (b"\x1bE".as_slice(), repeated.as_slice()),
        ] {
            let edit = b"\x1b7\x1b8Z\r\n";
            let combined = [movement, edit].concat();
            for packets in [vec![combined.as_slice()], vec![movement, edit.as_slice()]] {
                let mut model = recorded_screen_fixture(lines);
                model.feed(0, b"\x1b[?6h\x1b[H", 1).unwrap();
                model.resize(80, 39).unwrap();
                assert!(model.offscreen_cursor.is_some());
                assert_eq!(receive_terminal_body(&mut model, &packets, 80_200_000, 4), utf16le("Z\r\n"));
                check_last_display_row(&mut model, b"Zi\r\n");
            }
        }
    }

    #[test]
    fn resetting_an_archived_cursor_before_a_save_preserves_the_visible_column() {
        let repeated = b"hi\r\n".repeat(38);
        for (movement, limit, expected) in [
            (b"\r".as_slice(), 80_100_000, b"Zi\r\n".as_slice()),
            (b"\x08".as_slice(), 80_100_000, b"Zi\r\n".as_slice()),
            (b"\t".as_slice(), 80_100_000, b"hi      Z\r\n".as_slice()),
            (b"\x1b[S".as_slice(), 80_200_000, b"Zi\r\n".as_slice()),
        ] {
            let edit = b"\x1b7\x1b8Z\r\n";
            let combined = [movement, edit].concat();
            for packets in [vec![combined.as_slice()], vec![movement, edit.as_slice()]] {
                let mut model = recorded_screen_fixture(&repeated);
                model.feed(0, b"\x1b[H", 1).unwrap();
                model.resize(80, 39).unwrap();
                assert!(model.offscreen_cursor.is_some());
                assert_eq!(receive_terminal_body(&mut model, &packets, limit, 4), utf16le(if movement == b"\t" { "      Z\r\n" } else { "Z\r\n" }));
                check_last_display_row(&mut model, expected);
            }
        }
    }

    #[test]
    fn scrolling_a_hard_boundary_into_history_keeps_the_new_top_line_local() {
        for packets in [vec![b"\x1b[SZ\r\n".as_slice()], vec![b"\x1b[S".as_slice(), b"Z\r\n".as_slice()]] {
            let mut model = recorded_screen_fixture(&b"hi\r\n".repeat(38));
            model.feed(0, b"\x1b[H", 1).unwrap();
            let output = receive_terminal_body(&mut model, &packets, 80_400_000, 1);
            assert_eq!(output, utf16le("Z\r\n"));
            check_last_display_row(&mut model, b"Zi\r\n");
        }
    }

    #[test]
    fn cursor_advances_without_line_feed_only_charge_retiring_text() {
        for advance in [b"\x1bE".as_slice(), b"\x1bD", b"\x0b", b"\x0c"] {
            let mut model = Model::new(2, 40, 4096, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            model.feed(0, b"Q\r\n", 1).unwrap();
            model.feed(0, &vec![b'X'; 8190], 1).unwrap();
            let limit = model.preflight(0, 0, &vec![0; advance.len()], 1).unwrap();
            model.set_limit(limit).unwrap();
            model.admit(0, 0, advance, 1).unwrap();
            model.feed(0, advance, 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            let limit = model.preflight(0, 0, b"\r\n", 1).unwrap();
            model.set_limit(limit).unwrap();
            model.admit(0, 0, b"\r\n", 1).unwrap();
            model.feed(0, b"\r\n", 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(&("X".repeat(8190) + "\r\n")));
        }
    }

    #[test]
    fn a_separate_screen_revision_does_not_expand_a_submitted_retirement() {
        let mut model = Model::new(2, 40, 4096, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        model.feed(0, &vec![b'X'; 8188], 1).unwrap();
        model.feed(0, b"\r\nQ\r\n\x1b[39;1HZ\x1b[40;1H", 1).unwrap();
        assert_eq!(model.screen[38].terminal_pending().0, 1);
        assert_eq!(model.history.len(), 4056);
        assert_eq!(model.history.terminal_pending().0, 0);
        model.history.row_visits.set(0);
        let input = b"\x1b[S";
        let limit = model.preflight(0, 0, input, 1).unwrap();
        assert!(model.history.row_visits.get() <= 1);
        model.set_limit(limit).unwrap();
        model.admit(0, 0, input, 1).unwrap();
        model.feed(0, input, 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
        model.cutoff_recording(1, 2, false).unwrap();
        assert_eq!(model.terminal_log.bytes, b"Z\0");
    }

    #[test]
    fn full_screen_scroll_keeps_later_edits_out_of_unrelated_retiring_history() {
        for scroll in [b"\x1b[1S".as_slice(), b"\x1b[1T".as_slice()] {
            let erase = b"\x1b[1X".as_slice();
            let retire = b"\x1b[40S".as_slice();
            for packets in [vec![[scroll, erase, retire].concat()], vec![scroll.to_vec(), erase.to_vec(), retire.to_vec()]] {
                let mut model = Model::new(2, 40, 256, 1);
                model.terminal_threshold = 0;
                model.begin_recording(1, 1).unwrap();
                let recorded = format!("A{}", "\u{301}".repeat(255)).repeat(80) + "\r\n";
                model.feed(0, recorded.as_bytes(), 1).unwrap();
                let mut following = vec![b'X'; 428];
                following.extend_from_slice(b"\r\n");
                model.feed(0, &following, 1).unwrap();
                model.feed(0, b"\x1b[H", 1).unwrap();

                let control = [scroll, b"\x1b[0m", retire].concat();
                let limit = model.preflight(0, 0, &control, 1).unwrap();
                model.set_limit(limit).unwrap();
                for packet in packets {
                    model.admit(0, 0, &packet, 1).unwrap();
                    model.feed(0, &packet, 1).unwrap();
                    assert!(model.terminal_log.bytes.is_empty());
                }
                model.admit(0, 0, b"\r\n", 1).unwrap();
                model.feed(0, b"\r\n", 1).unwrap();
                assert_eq!(model.terminal_log.bytes, utf16le("\r\n"));
            }
        }
    }

    #[test]
    fn repeated_retirement_does_not_rescan_history_before_redrawn_neighbors() {
        let wrapped_rows = 128;
        let mut model = Model::new(80, 24, wrapped_rows + 3, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        for _ in 0..wrapped_rows {
            model.feed(0, &[b'a'; 80], 1).unwrap();
        }
        model.feed(0, b"\r\n", 1).unwrap();
        for cell in [b'b', b'c'] {
            model.feed(0, &[cell; 80], 1).unwrap();
            model.feed(0, b"\r\n", 1).unwrap();
        }
        model.feed(0, b"\x1b[21;80Hab\x1b[22;80Hbc\x1b[22;1H\x1b[M!", 1).unwrap();
        model.feed(0, b"\x1b[S\x1b[24;1H", 1).unwrap();
        assert!(model.history.len() >= wrapped_rows - 24);

        model.history.row_visits.set(0);
        model.feed(0, &b"\x1b[Ha\x1b[24;1H\r\n".repeat(14), 1).unwrap();
        assert!(model.history.row_visits.get() <= 48);
        let expected = format!("aa!\r\n{}", "a\r\n".repeat(13));
        assert_eq!(model.terminal_log.bytes, utf16le(&expected));
        model.cutoff_recording(1, 2, false).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
    }

    #[test]
    fn retirement_does_not_walk_a_line_before_a_separate_revision() {
        let mut model = Model::new(2, 40, 100_000, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        feed_large_recording_setup(&mut model, &vec![b'X'; 199_996]);
        model.feed(0, b"\r\nQ\r\n\x1b[39;1HZ\x1b[40;1H", 1).unwrap();

        // First keep the changed line on screen, then move it into history.
        for scroll in [b"\x1b[39S".as_slice(), b"\x1b[S".as_slice()] {
            model.history.row_visits.set(0);
            model.preflight(0, 0, scroll, 1).unwrap();
            assert!(model.history.row_visits.get() <= 8);
            model.history.row_visits.set(0);
            model.feed(0, scroll, 1).unwrap();
            assert!(model.history.row_visits.get() <= 256);
            assert!(model.terminal_log.bytes.is_empty());
            assert_eq!(model.history.terminal_pending().0, 1);
        }
        model.cutoff_recording(1, 2, false).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le("Z"));
    }

    #[test]
    fn restoring_submitted_text_keeps_retirement_work_bounded() {
        for (count, edit) in [
            (199_998, b"\x1b[39;1HZ\rX".as_slice()),
            (199_998, b"\x1b[39;2H\x1b[PX".as_slice()),
            (199_997, b"\x1b[39;2HZ\x1b[2G\x1b[X".as_slice()),
            (199_997, b"\x1b[39;2HZ\x1b[2G\x1b[P".as_slice()),
            (199_997, b"\x1b[39;2HZ\x1b[2G\x1b[@".as_slice()),
        ] {
            for grouped in [false, true] {
                let mut model = Model::new(2, 40, 100_000, 1);
                model.terminal_threshold = 0;
                model.begin_recording(1, 1).unwrap();
                feed_large_recording_setup(&mut model, &vec![b'X'; count]);
                model.feed(0, b"\r\n", 1).unwrap();
                let finish = b"\x1b[40;1H\x1b[40S";
                model.history.row_visits.set(0);
                if grouped {
                    model.feed(0, &[edit, finish].concat(), 1).unwrap();
                } else {
                    model.feed(0, edit, 1).unwrap();
                    model.feed(0, finish, 1).unwrap();
                }
                assert!(model.history.row_visits.get() <= 256);
                assert!(model.terminal_log.bytes.is_empty());
                model.cutoff_recording(1, 2, false).unwrap();
                let restored = if count == 199_998 { "X" } else { "" };
                assert_eq!(model.terminal_log.bytes, utf16le(restored));
            }
        }
    }

    #[test]
    fn restoring_a_format_in_a_later_receive_keeps_retirement_work_bounded() {
        let mut original = vec![b'X'; 199_997];
        original.extend_from_slice("\u{feff}\r\n".as_bytes());
        let restore = "\u{feff}\x1b[40;1H".as_bytes();
        for erase in [b"\x1b[39;2H\x1b[P".as_slice(), b"\x1b[39;2H\x1b[X".as_slice()] {
            let combined = [erase, restore].concat();
            for packets in [vec![combined.as_slice()], vec![erase, restore]] {
                let mut model = Model::new(2, 40, 100_000, 1);
                model.terminal_threshold = 0;
                model.begin_recording(1, 1).unwrap();
                feed_large_recording_setup(&mut model, &original);
                for packet in packets { model.feed(0, packet, 1).unwrap(); }
                model.set_limit(300_000_000).unwrap();
                let scroll = b"\x1b[40S";
                model.admit(0, 0, scroll, 1).unwrap();
                model.history.row_visits.set(0);
                model.feed(0, scroll, 1).unwrap();
                assert!(model.history.row_visits.get() <= 256);
                assert!(model.terminal_log.bytes.is_empty());
                model.feed(0, b"\r\n", 1).unwrap();
                assert_eq!(model.terminal_log.bytes, utf16le("\u{feff}\r\n"));
            }
        }
    }

    #[test]
    fn tabs_over_occupied_cells_and_restored_tabs_keep_retirement_work_bounded() {
        let mut occupied = vec![b'X'; 199_998];
        occupied.extend_from_slice(b"\r\n");
        let mut tabbed = vec![b'X'; 199_997];
        tabbed.extend_from_slice(b"\tX\r\n");
        let erase = b"\x1b[39;2H\x1b[2X";
        let restore = b"\t\x1b[40;1H";
        let combined = [erase.as_slice(), restore].concat();
        for (columns, retained, initial, edits) in [
            (2, 100_000, occupied.as_slice(), vec![b"\x1b[39;1H\t\x1b[40;1H".as_slice()]),
            (4, 50_000, tabbed.as_slice(), vec![combined.as_slice()]),
            (4, 50_000, tabbed.as_slice(), vec![erase.as_slice(), restore.as_slice()]),
        ] {
            let mut model = Model::new(columns, 40, retained, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            feed_large_recording_setup(&mut model, initial);
            for edit in edits { model.feed(0, edit, 1).unwrap(); }
            let scroll = b"\x1b[40S";
            model.set_limit(300_000_000).unwrap();
            model.admit(0, 0, scroll, 1).unwrap();
            model.history.row_visits.set(0);
            model.feed(0, scroll, 1).unwrap();
            assert!(model.history.row_visits.get() <= 256);
            assert!(model.terminal_log.bytes.is_empty());
            model.feed(0, b"\r\n", 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(if columns == 2 { "\r\n" } else { "\t\r\n" }));
        }
    }

    #[test]
    fn retiring_a_written_line_only_captures_its_new_tabs() {
        for (gap, edit) in [
            (b"\x1b[2C".as_slice(), b"\t".as_slice()),
            (b"\t".as_slice(), b"\x1b[2X".as_slice()),
            (b"\x1b[2C".as_slice(), b"\x1b[P\x1b[@\t".as_slice()),
            (b"\t".as_slice(), b"\x1b[P\x1b[@\x1b[39;3H\t".as_slice()),
            (b"\t".as_slice(), b"\x1b[P\x1b[39;3H\x1b[@".as_slice()),
        ] {
            let mut model = Model::new(4, 40, 50_000, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let mut line = vec![b'X'; 199_993];
            line.extend_from_slice(gap);
            line.extend_from_slice(b"Z\r\n");
            feed_large_recording_setup(&mut model, &line);
            model.feed(0, &[b"\x1b[39;2H".as_slice(), edit, b"\x1b[40;1H"].concat(), 1).unwrap();
            model.set_limit(300_000_000).unwrap();
            model.admit(0, 0, b"\x1b[S", 1).unwrap();
            model.feed(0, b"\x1b[S", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.history.row_visits.set(0);
            model.admit(0, 0, b"\x1b[39S", 1).unwrap();
            model.feed(0, b"\x1b[39S", 1).unwrap();
            assert!(model.history.row_visits.get() <= 256);
            assert!(model.terminal_log.bytes.is_empty());
            model.feed(0, b"\r\n", 1).unwrap();
            let expected = if edit.ends_with(b"\t") { "\t\r\n" } else { "\r\n" };
            assert_eq!(model.terminal_log.bytes, utf16le(expected));
        }
    }

    #[test]
    fn retiring_a_submitted_prefix_keeps_a_pending_suffix_without_rescanning() {
        for (suffix, edit, scroll, finish, expected) in [
            (b"c".as_slice(), b"".as_slice(), b"\x1b[38S".as_slice(), b"\x1b[1;4H\r\n".as_slice(), b"c\r\n".as_slice()),
            (b"c", b"\x1b[39;4H\x1b[X\x1b[40;1H", b"\x1b[38S", b"\r\n", b"\r\n"),
            (b"cd", b"", b"\x1b[36S", b"\x1b[?1049h\x1b[?1049l", b"cd"),
        ] {
            let mut model = Model::new(4, 40, 50_000, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            feed_large_recording_setup(&mut model, &vec![b'X'; 199_996]);
            model.feed(0, b"abc\x1b[?1049h\x1b[?1049l", 1).unwrap();
            model.feed(0, &[suffix, b"\x1b[40;1H"].concat(), 1).unwrap();
            model.set_limit(300_000_000).unwrap();
            model.feed(0, b"\x1b[S", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            if !edit.is_empty() { model.feed(0, edit, 1).unwrap(); }
            model.history.row_visits.set(0);
            model.feed(0, scroll, 1).unwrap();
            assert!(model.history.row_visits.get() <= 256, "suffix {suffix:?}, edit {edit:?}");
            assert!(model.terminal_log.bytes.is_empty());
            model.feed(0, finish, 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(expected).unwrap()));
        }
    }

    #[test]
    fn retiring_an_unchanged_finalized_prefix_keeps_shifted_cell_provenance() {
        for (advance, expected) in [
            (b"\x1b[S".as_slice(), b"".as_slice()),
            (b"\x1bD".as_slice(), b"".as_slice()),
            (b"\n".as_slice(), &[b'\n'; 39]),
            (b"ok\r\n".as_slice(), &b"ok\r\n".repeat(39)),
        ] {
            let mut model = Model::new(4, 40, 50_000, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            feed_large_recording_setup(&mut model, &vec![b'X'; 199_993]);
            model.feed(0, b"Z\r\n\x1b[39;3HZ\x1b[39;2H\x1b[P\x1b[40;1H", 1).unwrap();
            model.feed(0, b"\x1b[S", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            assert_eq!(model.screen[37].terminal_pending().0, 1);
            model.history.row_visits.set(0);
            model.feed(0, &advance.repeat(39), 1).unwrap();
            assert!(model.history.row_visits.get() <= 256, "advance {advance:?}");
            let drains = advance.ends_with(b"\n");
            let expected = std::str::from_utf8(expected).unwrap();
            let body = if drains && advance == b"\n" { format!("Z{expected}") }
                else if drains { format!("Z\r\n{expected}") } else { String::new() };
            assert_eq!(model.terminal_log.bytes, utf16le(&body));
            model.feed(0, b"\r\n", 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(if drains { "\r\n" } else { "Z\r\n" }));
        }
    }

    #[test]
    fn replaying_existing_tabs_and_graphemes_preserves_the_verified_scrollback_prefix() {
        let wrapped_rows = 400;
        for (prefix, width, split, control) in [(b"a\t".as_slice(), 8, 0, b"".as_slice()),
            ("e\u{0301}".as_bytes(), 1, 0, b""), ("e\u{0301}".as_bytes(), 1, 1, b""),
            ("e\u{0301}".as_bytes(), 1, 2, b""), ("e\u{0301}".as_bytes(), 1, 1, b"\0"),
            ("e\u{0301}".as_bytes(), 1, 1, b"\x07"), ("\u{2764}\u{fe0f}".as_bytes(), 2, 0, b""),
            ("\u{2764}\u{fe0f}".as_bytes(), 2, 4, b"")] {
            let mut model = Model::new(80, 24, wrapped_rows + 3, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let mut fragment = prefix.to_vec();
            fragment.extend(vec![b'a'; 80 - width]);
            model.feed(0, &fragment.repeat(wrapped_rows), 1).unwrap();
            model.feed(0, b"\r\n", 1).unwrap();
            for cell in [b'b', b'c'] {
                let mut line = vec![cell; 80];
                line.extend_from_slice(b"\r\n");
                model.feed(0, &line, 1).unwrap();
            }
            model.feed(0, b"\x1b[21;80Hab\x1b[22;80Hbc\x1b[22;1H\x1b[M\x1b[22;1H!\x1b[S", 1).unwrap();
            assert!(model.history.len() >= wrapped_rows - 24);
            model.history.row_visits.set(0);
            for _ in 0..14 {
                let mut redraw = b"\x1b[H".to_vec();
                let tail = if split == 0 { prefix } else {
                    let base = std::str::from_utf8(prefix).unwrap().chars().next().unwrap().len_utf8();
                    redraw.extend_from_slice(&prefix[..base]);
                    model.feed(0, &redraw, 1).unwrap();
                    assert!(model.terminal_log.bytes.is_empty());
                    if base < split {
                        model.feed(0, &prefix[base..split], 1).unwrap();
                        assert!(model.terminal_log.bytes.is_empty());
                    }
                    if !control.is_empty() {
                        model.feed(0, control, 1).unwrap();
                        assert!(model.terminal_log.bytes.is_empty());
                    }
                    redraw.clear();
                    &prefix[split..]
                };
                redraw.extend_from_slice(tail);
                redraw.extend_from_slice(b"\x1b[S");
                model.feed(0, &redraw, 1).unwrap();
                assert!(model.terminal_log.bytes.is_empty());
            }
            assert!(model.history.row_visits.get() <= 256, "{prefix:?}, split {split}, control {control:?}");
            model.cutoff_recording(1, 2, false).unwrap();
            let expected = format!("{}a!", std::str::from_utf8(prefix).unwrap().repeat(14));
            assert_eq!(model.terminal_log.bytes, utf16le(&expected));
        }
    }

    #[test]
    fn tab_separated_lines_do_not_reinspect_a_separate_finalized_line() {
        let mut model = Model::new(40, 40, 5_000, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        feed_large_recording_setup(&mut model, &vec![b'X'; 199_921]);
        model.feed(0, b"Z\r\n", 1).unwrap();
        model.feed(0, b"\x1b[39;3HZ\x1b[39;2H\x1b[P\x1b[40;1H\x1b[S", 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
        assert_eq!(model.screen[37].terminal_pending().0, 1);
        let input: String = (0..39).map(|line| format!("{:04}\ttests/native/line-{line:02}\r\n", line + 1)).collect();
        model.history.row_visits.set(0);
        model.feed(0, input.as_bytes(), 1).unwrap();
        assert!(model.history.row_visits.get() <= 256);
        assert_eq!(model.terminal_log.bytes, utf16le(&format!("Z\r\n{input}")));
        model.feed(0, b"next\r\n", 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le("next\r\n"));
    }

    #[test]
    fn erasing_progress_lines_does_not_reinspect_a_separate_finalized_line() {
        let expected: String = (0..39).map(|line| format!("PASS project-{line:02}\r\n")).collect();
        for erase in ["\x1b[2K", "\x1b[J"] {
            let mut model = Model::new(40, 40, 5_000, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            feed_large_recording_setup(&mut model, &vec![b'X'; 199_921]);
            model.feed(0, b"Z\r\n", 1).unwrap();
            model.feed(0, b"\x1b[39;3HZ\x1b[39;2H\x1b[P\x1b[40;1H\x1b[S", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            assert_eq!(model.screen[37].terminal_pending().0, 1);
            let input: String = (0..39).map(|line| format!("compile project-{line:02}\r{erase}PASS project-{line:02}\r\n")).collect();
            model.history.row_visits.set(0);
            model.feed(0, input.as_bytes(), 1).unwrap();
            assert!(model.history.row_visits.get() <= 256, "erase {erase:?}");
            assert_eq!(model.terminal_log.bytes, utf16le(&format!("Z\r\n{expected}")));
            model.feed(0, b"next\r\n", 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("next\r\n"));
        }
    }

    #[test]
    fn erasing_the_screen_keeps_the_written_scrollback_prefix_settled() {
        for erase in [b"\x1b[1J".as_slice(), b"\x1b[2J"] {
            let mut model = Model::new(40, 40, 5_000, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            feed_large_recording_setup(&mut model, &vec![b'X'; 199_921]);
            model.feed(0, b"Z\r\n", 1).unwrap();
            model.feed(0, b"\x1b[39;3HZ\x1b[39;2H\x1b[P\x1b[40;1H\x1b[S", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            assert!(model.history.len() >= 4900);
            assert!(model.screen.iter().any(|row| row.terminal_pending().0 > 0));
            model.feed(0, erase, 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.feed(0, b"\x1b[S", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.cutoff_recording(1, 2, false).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
        }
    }

    #[test]
    fn partial_scroll_does_not_keep_reading_archived_fragments() {
        let mut model = Model::new(80, 40, 2650, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        model.feed(0, b"status\x1b[2;1H", 1).unwrap();
        feed_large_recording_setup(&mut model, &vec![b'X'; 199_999]);
        model.feed(0, b"\r\n\x1b[2;39r\x1b[39;1H\x1b[40S", 1).unwrap();
        let compilation: String = (0..390).map(|line| format!("compiled module-{line:04}\r\n")).collect();
        model.history.row_visits.set(0);
        model.feed(0, compilation.as_bytes(), 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(&compilation));
        assert!(model.history.row_visits.get() <= 800, "read {} rows while printing progress", model.history.row_visits.get());

        let mut model = Model::new(20, 100, 50_000, 1);
        model.terminal_threshold = 0;
        // Keep the older rows written and the last screen unwritten at retirement.
        model.feed(0, &vec![b'X'; 997_960], 0).unwrap();
        model.begin_recording(1, 1).unwrap();
        model.feed(0, &vec![b'X'; 2_000], 1).unwrap();
        assert_eq!(model.history.terminal_pending().0, 0);
        model.feed(0, b"\x1b[1;99r", 1).unwrap();
        model.history.row_visits.set(0);
        model.feed(0, &b"\x1b[S".repeat(96), 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(&"X".repeat(2_000)));
        assert!(model.history.row_visits.get() <= 51_000, "read {} rows while scrolling", model.history.row_visits.get());
    }

    #[test]
    fn alternating_full_and_partial_scroll_does_not_rescan_the_open_recording_line() {
        let mut input = String::new();
        let mut expected = String::new();
        for record in 0..98 {
            input.push_str(&format!("\x1b[r\x1b[200;1H{record:02}\r\n\x1b[1;199r\x1b[S"));
            expected.push_str(&format!("{record:02}\r\n"));
        }
        for (prefix, resumed) in [(199_200, false), (199_996, true)] {
            let mut model = Model::new(4, 200, 50_000, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            feed_large_recording_setup(&mut model, &vec![b'P'; prefix]);
            model.feed(0, b"\r\n", 1).unwrap();
            if resumed {
                model.cutoff_recording(1, 2, false).unwrap();
                model.begin_recording(1, 3).unwrap();
            }
            model.history.row_visits.set(0);
            model.feed(0, input.as_bytes(), 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(&expected));
            assert!(model.history.row_visits.get() <= 51_000, "read {} rows while scrolling", model.history.row_visits.get());
            model.flush(1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
        }
    }

    #[test]
    fn repeated_line_deletion_only_inspects_the_archived_recording_line_once() {
        for redraw in ["", "X\x1b[HP"] {
            let mut model = Model::new(4, 200, 50_000, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            feed_large_recording_setup(&mut model, &vec![b'P'; 199_200]);
            model.feed(0, b"\r\n", 1).unwrap();
            let mut input = String::new();
            let mut expected = String::new();
            for record in 0..98 {
                input.push_str(&format!("\x1b[200;1H{record:02}\r\n\x1b[H{redraw}\x1b[M"));
                expected.push_str(&format!("{record:02}\r\n"));
            }
            model.history.row_visits.set(0);
            model.feed(0, input.as_bytes(), 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(&expected));
            assert!(model.history.row_visits.get() <= 51_000, "read {} rows while deleting", model.history.row_visits.get());
            model.flush(1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.flush(1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
        }
    }

    #[test]
    fn deleting_a_neighbor_after_lf_does_not_repeat_the_archived_prefix() {
        for submitted_prefix in [false, true] {
            let mut model = Model::new(4, 10, 50_000, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let pending = vec![b'P'; 199_200];
            if submitted_prefix {
                model.feed(0, b"AAAA\r\n", 1).unwrap();
                assert_eq!(model.terminal_log.bytes, utf16le("AAAA\r\n"));
                model.feed(0, b"\x1b[1;4HA", 1).unwrap();
            }
            let mut output = feed_large_recording_setup(&mut model, &pending);
            model.feed(0, b"\x1b[3S", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.history.row_visits.set(0);
            model.feed(0, &b"\x1b[8;1HX\r\n\x1b[7;4HPX\x1b[8;1H\x1b[M".repeat(98), 1).unwrap();
            assert_eq!(model.effects().recording_refused, 0);
            output.extend_from_slice(&model.terminal_log.bytes);
            assert!(model.history.row_visits.get() <= 51_000, "read {} rows while deleting", model.history.row_visits.get());
            let prefix = if submitted_prefix { "A" } else { "" };
            let expected = format!("{prefix}{}\r\nX\r\n{}", "P".repeat(pending.len()), "P\r\nX\r\n".repeat(97));
            assert_eq!(output, utf16le(&expected));
            model.cutoff_recording(1, 2, false).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("P"));
            model.flush(0).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
        }
    }

    #[test]
    fn partial_scroll_reuses_submitted_archive_prefix_for_pending_suffix() {
        for (appended, erase_screen) in [(384, false), (404, false), (404, true)] {
            let mut model = Model::new(4, 100, 50_000, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let mut prefix = feed_large_recording_setup(&mut model, &vec![b'P'; 199_616]);
            model.cutoff_recording(1, 2, false).unwrap();
            prefix.extend_from_slice(&model.terminal_log.bytes);
            assert_eq!(prefix, utf16le(&"P".repeat(199_616)));
            model.begin_recording(1, 3).unwrap();
            model.feed(0, &vec![b'X'; appended], 1).unwrap();
            if erase_screen {
                model.feed(0, b"\x1b[2J", 1).unwrap();
            }
            model.feed(0, b"\x1b[1;99r", 1).unwrap();
            model.history.row_visits.set(0);
            model.feed(0, &b"\x1b[S".repeat(96), 1).unwrap();
            // SD/SU insert blank rows inside the margin. The last four X
            // stay on the independent row below it once the first rows move.
            let retired = if erase_screen { String::new() } else {
                format!("{}\r\nXXXX", "X".repeat(appended - 4))
            };
            assert_eq!(model.terminal_log.bytes, utf16le(&retired));
            assert!(model.history.row_visits.get() <= 51_000, "read {} rows while scrolling", model.history.row_visits.get());
            model.cutoff_recording(1, 4, false).unwrap();
            let remaining = if erase_screen { 4 } else { 0 };
            assert_eq!(model.terminal_log.bytes, utf16le(&"X".repeat(remaining)));
            model.flush(0).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
        }
    }

    #[test]
    fn retiring_a_submitted_blank_prefix_reuses_its_continuation() {
        for scroll in [Some(b"\x1b[99S".to_vec()), Some(b"\x1b[?25l\x1b[S\x1b[?25h".repeat(99)), None] {
            let mut model = Model::new(1024, 100, 50_000, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            model.feed(0, &vec![b' '; 99_996], 1).unwrap();
            model.feed(0, b"X\r\n", 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(&format!("{}X\r\n", " ".repeat(99_996))));
            model.feed(0, b"\x1b[98;668H\x1b[1J", 1).unwrap();
            model.resize(2, 100).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.feed(0, b"\x1b[S", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            let mut visits = 0;
            if let Some(scroll) = scroll {
                model.history.row_visits.set(0);
                model.feed(0, &scroll, 1).unwrap();
                visits = model.history.row_visits.get();
            } else {
                for height in [99, 100].into_iter().cycle().take(40) {
                    model.resize(2, height).unwrap();
                    model.history.row_visits.set(0);
                    model.feed(0, b"\x1b[S", 1).unwrap();
                    visits += model.history.row_visits.get();
                    assert!(model.terminal_log.bytes.is_empty());
                }
            }
            assert!(visits <= 512, "retirement visited {visits} history rows");
            assert!(model.terminal_log.bytes.is_empty());
            assert!(model.cursor_visible);
            model.feed(0, b"\x1b[100;1HQ\r\n", 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("Q\r\n"));
        }
    }

    #[test]
    fn repainting_a_restored_cell_skips_distant_split_edits() {
        let width = 320;
        let mut model = Model::new(width, 24, 300, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        let mut text = Vec::new();
        for ch in b"ABCD" { text.extend(std::iter::repeat(*ch).take(width)); }
        text.extend_from_slice(b"\r\n");
        model.feed(0, &text, 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&text).unwrap()));
        let mut edits = b"\x1b[H".to_vec();
        edits.extend(std::iter::repeat(b'+').take(width));
        edits.extend_from_slice(b"\x1b[4;1H\x1b[L\x1b[H");
        edits.extend(std::iter::repeat(b'A').take(width - 1));
        model.feed(0, &edits, 1).unwrap();
        let mut redraw_visits = |count| {
            super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.set(0));
            model.feed(0, &b"\rA".repeat(count), 1).unwrap();
            super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.get())
        };
        let single = redraw_visits(1);
        let batch = redraw_visits(128);
        assert!(batch <= single + width, "{single} column visits for one redraw, {batch} for 128");
        model.feed(0, format!("\x1b[1;{width}H\x1b[X").as_bytes(), 1).unwrap();
        super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.set(0));
        model.feed(0, &b"\x1b[X".repeat(128), 1).unwrap();
        let visits = super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.get());
        assert!(visits <= width, "{visits} comparisons for 128 empty erases");
        model.feed(0, format!("\x1b[41m\x1b[1;{}H\x1b[2X\x1b[1;{width}H", width - 1).as_bytes(), 1).unwrap();
        for operation in [b"\x1b[P", b"\x1b[@"] {
            super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.set(0));
            model.feed(0, &operation.repeat(128), 1).unwrap();
            let visits = super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.get());
            assert!(visits <= width, "{visits} comparisons for 128 unchanged shifts {operation:?}");
            for column in [width - 1, width] {
                model.feed(0, format!("\x1b[1;{column}H").as_bytes(), 1).unwrap();
                let two = [b"\x1b[42m".as_slice(), operation, b"\x1b[41m", operation].concat();
                super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.set(0));
                model.feed(0, &two.repeat(64), 1).unwrap();
                let visits = super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.get());
                assert!(visits <= width, "{visits} comparisons moving erased cells at {column}");
            }
        }
        let swap = format!("\x1b[1;{width}HB\x1b[1;{left}HA\x1b[1;{left}HB\x1b[1;{width}HA", left = width - 1);
        super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.set(0));
        model.feed(0, swap.repeat(128).as_bytes(), 1).unwrap();
        super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| assert!(visits.get() <= 4096, "{} alternating comparisons", visits.get()));
        for (span, stride) in [(3, 1), (4, 1), (7, 1), (3, (width - 1) / 2)] {
            let mut rotate = String::new();
            for i in (0..span).rev() {
                let from = width - i * stride;
                let to = width - ((i + span - 1) % span) * stride;
                rotate.push_str(&format!("\x1b[1;{to}HB\x1b[1;{from}HA"));
            }
            model.feed(0, rotate.as_bytes(), 1).unwrap();
            super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.set(0));
            model.feed(0, rotate.repeat(128).as_bytes(), 1).unwrap();
            super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| {
                assert!(visits.get() < span * 128 * 32, "{} comparisons for {span} columns", visits.get());
            });
            model.feed(0, format!("\x1b[1;{width}HB\x1b[1;{}HA", width - (span - 1) * stride).as_bytes(), 1).unwrap();
        }
        model.feed(0, format!("\x1b[1;{}H\x1b[2X", width - 1).as_bytes(), 1).unwrap();
        let toggle = format!("\x1b[1;{width}HA\x1b[1;{width}H\x1b[P");
        super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| visits.set(0));
        model.feed(0, toggle.repeat(128).as_bytes(), 1).unwrap();
        super::super::SPLIT_EDIT_COLUMN_VISITS.with(|visits| assert!(visits.get() <= width * 8, "{} visits", visits.get()));
        assert!(model.terminal_log.bytes.is_empty());
        let row = "A".repeat(width - 2);
        assert_eq!(row_text(&mut model, 0), format!("{row}  "));
        model.cutoff_recording(1, 2, false).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(&row));
        model.flush(0).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
    }

    #[test]
    fn repainting_written_rows_makes_even_restored_cells_unwritten() {
        let mut model = Model::new(512, 40, 100, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        let initial = (vec![b'X'; 512].into_iter().chain(*b"\r\n")).collect::<Vec<_>>().repeat(4);
        model.feed(0, &initial, 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&initial).unwrap()));
        for value in [b'Z', b'X', b'Y'] {
            let mut paint = b"\x1b[H".to_vec();
            for row in 0..4 {
                paint.extend_from_slice(&[value; 512]);
                if row != 3 { paint.extend_from_slice(b"\x1b[1B\r"); }
            }
            model.feed(0, &paint, 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            let expected_row = (value as char).to_string().repeat(512);
            for index in 0..4 {
                assert_eq!(row_text(&mut model, index), expected_row);
                assert_eq!(model.screen[index].terminal_pending().0, 512);
            }
        }
        model.feed(0, b"\x1b[H\r\n", 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(&format!("{}\r\n", "Y".repeat(512)).repeat(4)));
        model.cutoff_recording(1, 2, false).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
    }

    #[test]
    fn retiring_a_revision_and_an_unchanged_continuation_reads_only_the_prefix() {
        let mut model = Model::new(2, 40, 100_000, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        model.feed(0, b"Q\r\n\x1b[HZ\x1b[2;1H", 1).unwrap();
        let mut body = feed_large_recording_setup(&mut model, &vec![b'X'; 199_996]);
        model.feed(0, b"\r\n", 1).unwrap();
        assert_eq!(model.effects().recording_refused, 0);
        body.extend_from_slice(&model.terminal_log.bytes);
        assert_eq!(body, utf16le(&format!("Z\r\n{}\r\n", "X".repeat(199_996))));
        model.history.row_visits.set(0);
        let limit = model.preflight(0, 0, b"\x1b[2S", 1).unwrap();
        assert!(model.history.row_visits.get() <= 8);
        model.set_limit(limit).unwrap();
        model.admit(0, 0, b"\x1b[2S", 1).unwrap();
        model.feed(0, b"\x1b[2S", 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
    }

    #[test]
    fn controls_without_a_text_edit_keep_a_verified_kana_redraw_across_receives() {
        let row = [&[0xb6, 0xde], &[b'a'; 79][..]].concat();
        let mut recorded = "ｶﾞ".as_bytes().to_vec();
        recorded.extend_from_slice(&[b'a'; 79]);
        for (prefix, final_byte) in [
            (b"\x1b".as_slice(), b'='), (b"\x1b", b'H'), (b"\x1b[", b'g'), (b"\x1b[3", b'g'),
            (b"\x1b(", b'B'), (b"\x1b)", b'0'), (b"\x1b[4", b'l'), (b"\x1b[?7", b'h'),
            (b"\x1b[?1049", b'l'), (b"\x1b[", b'u'), (b"\x1b[31", b'm'),
            (b"\x1b[", b'L'), (b"\x1b[", b'M'), (b"\x1b[24;2", b'r'), (b"\x1b[38;2;1", b'm'),
        ] {
            let mut model = Model::new(80, 24, 403, 1);
            model.terminal_threshold = 0;
            model.use_legacy_decoder(932, true).unwrap();
            model.begin_recording(1, 1).unwrap();
            model.feed(0, &row.repeat(400), 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.feed(0, b"\r\n", 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(&format!("{}\r\n", std::str::from_utf8(&recorded).unwrap().repeat(400))));
            model.feed(0, &[&[b'b'; 80][..], b"\r\n", &[b'c'; 80], b"\r\n"].concat(), 1).unwrap();
            model.feed(0, b"\x1b[21;80Hab\x1b[22;80Hbc\x1b[22;1H\x1b[M\x1b[22;1H!\x1b[S", 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());

            let outside_margins = matches!(final_byte, b'L' | b'M');
            let base = if outside_margins { b"\x1b[2;24r\x1b[H\xb6".as_slice() } else { b"\x1b[H\x1b[0m\xb6" };
            let voiced_and_scroll = if outside_margins { b"\xde\x1b[r\x1b[S".as_slice() } else { b"\xde\x1b[S" };
            model.history.row_visits.set(0);
            for _ in 0..4 {
                for input in [base, prefix, &[final_byte], voiced_and_scroll] {
                    model.feed(0, input, 1).unwrap();
                    assert!(model.terminal_log.bytes.is_empty());
                }
            }
            let visits = model.history.row_visits.get();
            assert!(visits <= 128, "escape {prefix:?} {final_byte:02x} visited {visits} history rows");
            model.cutoff_recording(1, 2, false).unwrap();
            let expected = format!("{}a!", "ｶﾞ".repeat(4));
            assert_eq!(model.terminal_log.bytes, utf16le(&expected));
        }
    }

    #[test]
    fn removing_the_first_revision_does_not_scan_for_the_next_one() {
        let mut history = Scrollback::new(4096);
        for index in 0..4096 {
            let mut row = Row::new(index, 2);
            row.write_received(0, &[b'X' as u16], 1, 2, Default::default(), 1, true).unwrap();
            row.submitted = Some(row.capture_submission(1, &[], false));
            row.accept_submission();
            history.push(row);
        }
        for index in [4095, 0] {
            history.edit(index, |row| row.write_received(0, &[b'Z' as u16], 1, 2, Default::default(), 2, true).unwrap());
        }
        assert_eq!(history.first_revised_line(), Some(0));
        history.pop_front(None).unwrap();
        history.row_visits.set(0);
        assert_eq!(history.first_revised_line(), Some(4094));
        assert!(history.row_visits.get() <= 2);
    }

    fn partial_recording_scroll_fixture() -> Model {
        let mut model = Model::new(2, 40, 256, 1);
        model.terminal_threshold = 0;
        model.begin_recording(1, 1).unwrap();
        let first_line = format!("A{}", "\u{301}".repeat(255)).repeat(80) + &"X".repeat(356) + "\r\n";
        model.feed(0, first_line.as_bytes(), 1).unwrap();
        let following = String::from("Q\r\n") + &"R\r\n".repeat(36);
        model.feed(0, following.as_bytes(), 1).unwrap();
        model.feed(0, b"\x1b[3;1HZ\x1b[H", 1).unwrap();
        model
    }

    #[test]
    fn partial_scroll_does_not_attach_a_separate_revision_to_history() {
        for (shift, control) in [
            (b"\x1b[1;39r\x1b[2S".as_slice(), b"\x1b[1;39r\x1b[2T".as_slice()),
            (b"\x1b[2;39r\x1b[S".as_slice(), b"\x1b[2;39r\x1b[T".as_slice()),
            (b"\x1b[2;39r\x1b[S\x1b7\x1b8".as_slice(), b"\x1b[2;39r\x1b[T\x1b7\x1b8".as_slice()),
            (b"\x1b[2;39r\x1b[S\x1b[15;1H\x1bM".as_slice(), b"\x1b[2;39r\x1b[T\x1b[15;1H\x1bM".as_slice()),
            (b"\x1b[2;39r\x1b[39;1H\x1bD".as_slice(), b"\x1b[2;39r\x1b[39;1H\x1bM".as_slice()),
            (b"\x1b[2;39r\x1b[39;1H\x1bE".as_slice(), b"\x1b[2;39r\x1b[39;1H\x1bM".as_slice()),
        ] {
            let mut model = partial_recording_scroll_fixture();
            let finish = b"\x1b[r\x1b[40S";
            let control = model.preflight(0, 0, &[control, finish].concat(), 1).unwrap();
            let input = [shift, finish].concat();
            let required = model.preflight(0, 0, &input, 1).unwrap();
            assert!(required <= control, "required: {required}, control: {control}");
            model.set_limit(control).unwrap();
            model.admit(0, 0, &input, 1).unwrap();
            model.feed(0, &input, 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.cutoff_recording(1, 2, false).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("Z"));
        }
    }

    #[test]
    fn successive_scrolls_do_not_join_a_revision_to_an_already_closed_line() {
        let short = b"\x1b[2S";
        let long = b"\x1b[40S";
        let ascending = [short.as_slice(), long].concat();
        let descending = [long.as_slice(), short].concat();
        for packets in [vec![ascending.as_slice()], vec![descending.as_slice()], vec![short.as_slice(), long.as_slice()]] {
            let mut model = partial_recording_scroll_fixture();
            model.set_limit(2_535_500).unwrap();
            for packet in packets {
                model.admit(0, 0, packet, 1).unwrap();
                model.feed(0, packet, 1).unwrap();
                assert!(model.terminal_log.bytes.is_empty());
            }
            model.feed(0, b"\r\n", 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("Z\r\n"));
            model.cutoff_recording(1, 2, false).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
        }
    }

    #[test]
    fn reversing_partial_scrolls_keeps_separate_recording_lines() {
        let shifts = b"\x1b[1;39r\x1b[2S\x1b[2T\x1b[r";
        let retire = b"\x1b[40S";
        let combined = [shifts.as_slice(), retire].concat();
        for packets in [vec![combined.as_slice()], vec![shifts.as_slice(), retire.as_slice()]] {
            let mut model = partial_recording_scroll_fixture();
            let control = b"\x1b[1;39r\x1b[2T\x1b[2T\x1b[r\x1b[40S";
            let limit = model.preflight(0, 0, control, 1).unwrap();
            model.set_limit(limit).unwrap();
            for packet in packets {
                model.admit(0, 0, packet, 1).unwrap();
                model.feed(0, packet, 1).unwrap();
                assert!(model.terminal_log.bytes.is_empty());
            }
            model.feed(0, b"\r\n", 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le("Z\r\n"));
        }
    }

    #[test]
    fn admission_covers_unwritten_graphemes_retiring_after_erasure() {
        let graphemes = format!("A{}", "\u{301}".repeat(255)).repeat(80);
        let input = format!("{graphemes}{}", "X".repeat(430));
        let edit_and_scroll = b"\x1b[1X\x1b[40S";
        for written in [false, true] {
            let mut model = Model::new(2, 40, 256, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            model.feed(0, input.as_bytes(), 1).unwrap();
            if written {
                model.feed(0, b"\r\n\x1b[H", 1).unwrap();
                assert_eq!(model.terminal_log.bytes, utf16le(&format!("{input}\r\n")));
            } else {
                model.feed(0, b"\x1bE\x1b[H", 1).unwrap();
                assert!(model.terminal_log.bytes.is_empty());
            }
            assert_eq!(model.history.len(), 216);
            let required = model.preflight(0, 0, edit_and_scroll, 1).unwrap();
            model.set_limit(required - 1).unwrap();
            assert_eq!(model.admit(0, 0, edit_and_scroll, 1), Err(super::super::UNSUPPORTED));
            model.set_limit(required).unwrap();
            model.admit(0, 0, edit_and_scroll, 1).unwrap();
            model.feed(0, edit_and_scroll, 1).unwrap();
            assert_eq!(model.effects().recording_refused, 0);
            // Of the 432 archived cells, 80 carry 256-code-unit graphemes.
            let retired = if written { String::new() } else { format!("{graphemes}{}", "X".repeat(352)) };
            assert_eq!(model.terminal_log.bytes, utf16le(&retired));
            assert!(model.quota_bytes() <= required);
            let limit = model.preflight(2, 0, &[], 1).unwrap();
            model.set_limit(limit).unwrap();
            model.cutoff_recording(1, 2, false).unwrap();
            let tail = if written { 0 } else { 430 - 352 - 1 };
            assert_eq!(model.terminal_log.bytes, utf16le(&"X".repeat(tail)));
        }
    }

    #[test]
    fn local_graphics_keep_their_budget_after_tabs_backspace_and_cluster_extension() {
        for (input, expected) in [
            ("\u{301}".as_bytes(), "A\u{301}\r\n".as_bytes()),
            (b"\x08B".as_slice(), b"B\r\n".as_slice()),
            (b"\tB".as_slice(), b"A\tB\r\n".as_slice()),
        ] {
            let mut model = Model::new(10, 40, 1024, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            model.feed(0, &vec![b'X'; 10240], 1).unwrap();
            model.feed(0, b"\r\nA", 1).unwrap();
            let limit = model.preflight(0, 0, &vec![0; input.len()], 1).unwrap();
            model.set_limit(limit).unwrap();
            model.history.row_visits.set(0);
            model.admit(0, 0, input, 1).unwrap();
            assert_eq!(model.history.row_visits.get(), 0);
            model.feed(0, input, 1).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            model.feed(0, b"\r\n", 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&expected).unwrap()));
        }
    }

    #[test]
    fn local_graphics_do_not_charge_scrollback_for_screen_wraps_or_in_place_writes() {
        for in_scrollback in [false, true] {
            let mut model = Model::new(2, 40, 8192, 1);
            model.terminal_threshold = 0;
            model.begin_recording(1, 1).unwrap();
            let input = if in_scrollback {
                model.feed(0, &vec![b'a'; 4097], 1).unwrap();
                b"B".as_slice()
            } else {
                model.feed(0, &vec![b'X'; 4096], 1).unwrap();
                model.feed(0, b"\r\n", 1).unwrap();
                model.feed(0, &b"\x1bE".repeat(40), 1).unwrap();
                model.feed(0, b"\x1b[10;1H", 1).unwrap();
                b"ABC\r\n".as_slice()
            };
            let control = if in_scrollback { b"\0".as_slice() } else { b"\0\0\0\r\n".as_slice() };
            let limit = model.preflight(0, 0, control, 1).unwrap();
            model.set_limit(limit).unwrap();
            model.admit(0, 0, input, 1).unwrap();
            model.feed(0, input, 1).unwrap();
            let expected = if in_scrollback { b"".as_slice() } else { b"ABC\r\n".as_slice() };
            assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&expected).unwrap()));
        }
    }

    #[test]
    fn saved_cursor_row_is_used_to_bound_row_shifts() {
        for (save, restore) in [("\x1b[s", "\x1b[u"), ("\x1b7", "\x1b8"), ("\x1b[?1048h", "\x1b[?1048l")] {
            let mut model = full_terminal_recording_grid();
            model.feed(0, b"\x1b[?1049h\x1b[?1049l\x1b[20;1H", 1).unwrap();
            let before: Vec<_> = model.screen.iter().take(19).map(|row| row.id).collect();
            let following = model.screen[20].id;

            let delete = format!("{save}{restore}\x1b[M");
            let insert = format!("{save}{restore}\x1b[L");
            let limit = model.preflight(0, 0, insert.as_bytes(), 1).unwrap();
            model.history.row_visits.set(0);
            assert_eq!(model.preflight(0, 0, delete.as_bytes(), 1).unwrap(), limit);
            assert_eq!(model.history.row_visits.get(), 0);
            model.set_limit(limit).unwrap();
            model.admit(0, 0, delete.as_bytes(), 1).unwrap();
            model.feed(0, delete.as_bytes(), 1).unwrap();
            assert_eq!(model.screen.iter().take(19).map(|row| row.id).collect::<Vec<_>>(), before);
            assert_eq!(model.screen[19].id, following);
            assert_eq!(model.history.len(), 4056);
            assert!(model.terminal_log.bytes.is_empty());

            model.feed(0, b"\x1b[H", 1).unwrap();
            let split_delete = format!("{restore}\x1b[M");
            let split_insert = format!("{restore}\x1b[L");
            let split_limit = model.preflight(0, 0, split_insert.as_bytes(), 1).unwrap();
            model.history.row_visits.set(0);
            assert_eq!(model.preflight(0, 0, split_delete.as_bytes(), 1).unwrap(), split_limit);
            assert_eq!(model.history.row_visits.get(), 0);

            // Explicit line edits reserve the same screen space in either direction.
            assert_eq!(model.preflight(0, 0, delete.as_bytes(), 1).unwrap(),
                model.preflight(0, 0, insert.as_bytes(), 1).unwrap());
            let following = model.screen[20].id;
            model.set_limit(split_limit).unwrap();
            model.admit(0, 0, split_delete.as_bytes(), 1).unwrap();
            model.feed(0, split_delete.as_bytes(), 1).unwrap();
            assert_eq!(model.cursor_row, 19);
            assert_eq!(model.screen[19].id, following);
            assert_eq!(model.screen.iter().take(19).map(|row| row.id).collect::<Vec<_>>(), before);
            assert!(model.terminal_log.bytes.is_empty());
        }
    }

    #[test]
    fn upward_row_shifts_only_charge_scrollback_when_they_can_retire_rows() {
        let mut model = full_terminal_recording_grid();
        model.feed(0, b"\x1b[?1049h", 1).unwrap();
        let return_and_insert = b"\x1b[?1049l\x1b[5;10r\x1b[20;1H\x1b[L";
        let return_and_delete = b"\x1b[?1049l\x1b[5;10r\x1b[20;1H\x1b[M";
        let limit = model.preflight(0, 0, return_and_insert, 1).unwrap();
        assert_eq!(model.preflight(0, 0, return_and_delete, 1).unwrap(), limit);
        model.feed(0, b"\x1b[?1049l\x1b[5;10r\x1b[20;1H", 1).unwrap();
        let visible = model.screen[19].id;
        let limit = model.preflight(0, 0, b"\x1b[L", 1).unwrap();
        model.history.row_visits.set(0);
        assert_eq!(model.preflight(0, 0, b"\x1b[M", 1).unwrap(), limit);
        assert_eq!(model.history.row_visits.get(), 0);
        model.set_limit(limit).unwrap();
        model.admit(0, 0, b"\x1b[M", 1).unwrap();
        model.feed(0, b"\x1b[M", 1).unwrap();
        assert_eq!(model.screen[19].id, visible);

        model.history.row_visits.set(0);
        let partial = model.preflight(0, 0, b"\x1b[2;39r\x1b[S", 1).unwrap();
        assert_eq!(model.history.row_visits.get(), 0);
        assert_eq!(model.preflight(0, 0, b"\x1b[2;39r\x1b[T", 1).unwrap(), partial);
        let full = model.preflight(0, 0, b"\x1b[1;40r\x1b[S", 1).unwrap();
        assert_eq!(full, partial);

        let mut pending = Model::new(2, 40, 40, 1);
        pending.terminal_threshold = 0;
        pending.begin_recording(1, 1).unwrap();
        pending.feed(0, &vec![b'Y'; 80], 1).unwrap();
        let input = b"\x1b[S";
        let limit = pending.preflight(0, 0, input, 1).unwrap();
        pending.set_limit(limit).unwrap();
        pending.admit(0, 0, input, 1).unwrap();
        pending.feed(0, input, 1).unwrap();
        assert_eq!(pending.terminal_log.bytes, [b'Y', 0].repeat(80));
    }

    #[test]
    fn saved_archived_cursor_still_resolves_after_front_retirement() {
        let mut model = Model::new(10, 2, 6, 1);
        model.feed(0, b"a\r\nb\r\nc\r\nd\r\ne\x1b[1;2H\x1b[s", 0).unwrap();
        let row_id = model.screen[0].id;
        model.resize(10, 1).unwrap();
        let before = model.saved_position.unwrap().archived.unwrap();
        assert_eq!(before.row_id, row_id);

        model.feed(0, b"\x1bE\x1bE\x1b[u", 0).unwrap();

        let restored = model.offscreen_cursor.unwrap();
        assert_eq!((restored.row, restored.column), (before.anchor.row - 1, 1));
        assert_eq!(model.history[restored.row].id, row_id);
    }

    #[test]
    fn combining_into_an_archived_row_keeps_the_indexed_prefix() {
        let mut model = Model::new(10, 2, 100, 1);
        let bases = [257, 263];
        model.feed(0, b"earlier\x1bEabcdefghij\x1b[2;1He", 2).unwrap();
        model.resize(3, 2).unwrap();
        let index = model.archived_cluster.unwrap().row;
        assert!(index > 0);
        model.prepare_history(bases, true).unwrap();
        let prefix = model.history_aggregate(0, index).unwrap();
        let before = model.history_aggregate(index, index + 1).unwrap();

        model.feed(0, "\u{301}".as_bytes(), 2).unwrap();

        assert_eq!(model.history.index.as_ref().unwrap().count(), index);
        assert!(matches!(model.history_aggregate(index, index + 1), Err(BUSY)));
        assert_eq!(String::from_utf16(&model.history[index].plain).unwrap(), "e\u{301}bc");
        model.prepare_history(bases, true).unwrap();
        assert_eq!(model.history_aggregate(0, index).unwrap(), prefix);
        assert_ne!(model.history_aggregate(index, index + 1).unwrap(), before);
        assert_scrollback_totals(&model);
    }

    #[test]
    fn retiring_an_edited_fragment_preserves_the_surviving_history_offsets() {
        for observe in 0..3 {
            let mut model = Model::new(10, 2, 100, 1);
            let bases = [257, 263];
            model.feed(0, b"abcdefghij\re", 0).unwrap();
            model.resize(3, 2).unwrap();
            let line = model.history[0].logical.id;
            model.feed(0, "\u{301}".as_bytes(), 0).unwrap();
            match observe {
                1 => { model.snapshot().unwrap(); }
                2 => { model.prepare_history(bases, true).unwrap(); }
                _ => {}
            }
            model.feed(0, b"\x1b[2;1H", 0).unwrap();
            model.feed(0, &b"\x1bE".repeat(97), 0).unwrap();
            model.prepare_history(bases, true).unwrap();
            for (index, (expected, utf16, stored)) in [("def", 4, 3), ("ghi", 7, 6), ("j", 10, 9)].into_iter().enumerate() {
                let row = model.history_row_view(index).unwrap();
                assert_eq!((row.logical_id, row.offset, row.cluster_offset), (line, utf16, stored));
                assert_eq!(String::from_utf16(&model.history[index].plain).unwrap(), expected);
            }
            assert_scrollback_totals(&model);
        }
    }

    #[test]
    fn retiring_an_inserted_hard_boundary_expires_the_old_history_position() {
        for observe in 0..3 {
            let mut model = Model::new(3, 3, 100, 1);
            let bases = [257, 263];
            model.feed(0, b"abcdefg", 0).unwrap();
            model.prepare_history(bases, true).unwrap();
            let old = model.point_at(1, 0).unwrap();
            model.feed(0, b"\x1b[2;1H\x1b[L", 0).unwrap();
            match observe {
                1 => { model.snapshot().unwrap(); }
                2 => { model.prepare_history(bases, true).unwrap(); }
                _ => {}
            }
            model.feed(0, b"\x1b[3;1H", 0).unwrap();
            model.feed(0, &b"\x1bE".repeat(99), 0).unwrap();
            model.prepare_history(bases, true).unwrap();
            let row = model.history_row_view(0).unwrap();
            assert_eq!(String::from_utf16(&model.history[0].plain).unwrap(), "def");
            assert_eq!((row.logical_id, row.offset, row.cluster_offset), (model.history[0].id, 0, 0));
            let mut fragments = [std::mem::MaybeUninit::uninit()];
            assert!(matches!(model.read_history_page(None, Some(old), 64, 256, &mut fragments), Err(RANGE_EVICTED)));
        }
    }

    #[test]
    fn clearing_scrollback_establishes_the_surviving_history_positions() {
        let bases = [257, 263];
        for observe in 0..3 {
            let mut model = Model::new(3, 3, 100, 1);
            model.feed(0, b"abcdefg", 0).unwrap();
            model.prepare_history(bases, true).unwrap();
            let old = model.point_at(1, 0).unwrap();
            model.feed(0, b"\x1b[2;1H\x1b[L", 0).unwrap();
            match observe {
                1 => { model.snapshot().unwrap(); }
                2 => { model.prepare_history(bases, true).unwrap(); }
                _ => {}
            }
            model.feed(0, b"\x1b[2S\x1b[3J", 0).unwrap();
            model.prepare_history(bases, true).unwrap();
            let row = model.history_row_view(0).unwrap();
            assert_eq!(String::from_utf16(&model.screen[0].plain).unwrap(), "def");
            assert_eq!((row.logical_id, row.offset, row.cluster_offset), (model.screen[0].id, 0, 0));
            let mut fragments = [std::mem::MaybeUninit::uninit()];
            assert!(matches!(model.read_history_page(None, Some(old), 64, 256, &mut fragments), Err(RANGE_EVICTED)));

            let mut model = Model::new(10, 2, 100, 1);
            model.feed(0, b"abcdefghij\re", 0).unwrap();
            model.resize(3, 2).unwrap();
            let line = model.history[0].logical.id;
            model.feed(0, "\u{301}".as_bytes(), 0).unwrap();
            match observe {
                1 => { model.snapshot().unwrap(); }
                2 => { model.prepare_history(bases, true).unwrap(); }
                _ => {}
            }
            model.feed(0, b"\x1b[3J", 0).unwrap();
            model.prepare_history(bases, true).unwrap();
            for (index, (utf16, stored)) in [(7, 6), (10, 9)].into_iter().enumerate() {
                let row = model.history_row_view(index).unwrap();
                assert_eq!((row.logical_id, row.offset, row.cluster_offset), (line, utf16, stored));
            }
        }
    }

    #[test]
    fn scrollback_moves_rows_and_charges_together() {
        let mut model = Model::new(4, 4, 6, 1);
        model.feed(0, b"ABCDEFGHIJKLMNOP", 2).unwrap();
        let original: Vec<_> = model.screen.iter().map(|row| row.id).collect();
        let bases = [257, 263];
        model.prepare_history(bases, true).unwrap();
        model.resize(4, 2).unwrap();
        assert_eq!(model.history.iter().map(|row| row.id).collect::<Vec<_>>(), original[..2]);
        assert!(model.history.pending_units() > 0);
        assert_scrollback_totals(&model);
        assert_eq!(model.prepare_history(bases, false), Ok(4));
        assert_eq!(model.history_line(original[0]), Ok(Some((0, 3))));
        model.resize(4, 4).unwrap();
        assert_eq!(model.screen.iter().map(|row| row.id).collect::<Vec<_>>(), original);
        assert_scrollback_totals(&model);
        assert_eq!(model.prepare_history(bases, false), Ok(4));
        let text: Vec<_> = model.screen.iter().flat_map(|row| row.plain.iter().copied()).collect();
        assert_eq!(String::from_utf16(&text).unwrap(), "ABCDEFGHIJKLMNOP");
        let start = model.point_at(0, 0).unwrap();
        let old = model.history_range(start, model.point_at(0, 4).unwrap()).unwrap();
        model.feed(0, b"QRSTUVWXYZ1234567", 2).unwrap();
        assert_scrollback_totals(&model);
        model.prepare_history(bases, false).unwrap();
        assert_eq!(model.verify_history_range(&old), Err(RANGE_EVICTED));
        model.resize(3, 4).unwrap();
        assert_scrollback_totals(&model);
        assert_eq!(model.prepare_history(bases, true), Ok(6));
        let archived = model.history_range(model.point_at(0, 0).unwrap(), model.point_at(0, 3).unwrap()).unwrap();
        let before = model.owned_bytes();
        model.feed(0, b"\x1b[3J", 2).unwrap();
        assert!(model.history.is_empty());
        assert_scrollback_totals(&model);
        assert!(model.owned_bytes() < before);
        assert_eq!(model.prepare_history(bases, true), Ok(4));
        assert_eq!(model.verify_history_range(&archived), Err(RANGE_EVICTED));
    }

    extern "C" fn ordinal_equals(left: *const u16, right: *const u16, length: u32) -> i32 {
        let length = length as usize;
        unsafe { (std::slice::from_raw_parts(left, length) == std::slice::from_raw_parts(right, length)) as i32 }
    }

    fn find_first(model: &Model, text: &str) -> HistoryPoint {
        let query: Vec<_> = text.encode_utf16().collect();
        let mut window = model.capture_history_search(None, query.len(), 0, 20).unwrap();
        window.scan(&query, true, 1, u32::MAX, 20, ordinal_equals).unwrap();
        let mut matches = [std::mem::MaybeUninit::uninit(); 1];
        assert_eq!(model.complete_history_search(&window, 0, 100, &mut matches).unwrap().count, 1);
        unsafe { matches[0].assume_init_ref().position }
    }

    #[test]
    fn height_resize_reuses_prepared_history_for_reads_and_searches() {
        let mut model = Model::new(12, 40, 100_000, 1);
        model.feed(0, b"needle\r\n", 0).unwrap();
        let chunk = b"row\r\n".repeat(1000);
        for _ in 0..99 { model.feed(0, &chunk, 0).unwrap(); }
        model.feed(0, &b"row\r\n".repeat(998), 0).unwrap();
        let bases = [257, 263];
        while model.prepare_history(bases, true) == Err(BUSY) {}
        assert_eq!(model.prepare_history(bases, false), Ok(100_000));
        assert_eq!(model.history.len(), 99_960);
        let moved_row = model.screen[0].id;
        let indexed = model.history.indexed_rows;
        let start = model.point_at(0, 0).unwrap();
        let range = model.history_range(start, model.point_at(0, 6).unwrap()).unwrap();

        for height in [39, 40] {
            let required = model.resize_required(12, height);
            model.set_limit(required).unwrap();
            model.resize(12, height).unwrap();
            assert!(model.quota_bytes() <= required);
            assert_eq!(model.history.len(), 100_000 - height);
            let moved = if height == 39 { model.history.back().unwrap() } else { &model.screen[0] };
            assert_eq!(moved.id, moved_row);
            assert_eq!(model.history.indexed_rows, indexed + 1);
            model.set_limit(u64::MAX).unwrap();
            assert_eq!(model.prepare_history(bases, false), Ok(100_000));
            let mut fragments = [std::mem::MaybeUninit::uninit(), std::mem::MaybeUninit::uninit()];
            let page = model.read_history_page(Some(&range), None, 100, 4096, &mut fragments).unwrap();
            assert_eq!(page.range.start, start);
            assert_eq!(page.count, 1);
            let fragment = unsafe { fragments[0].assume_init_ref() };
            assert_eq!(unsafe { std::slice::from_raw_parts(fragment.text, fragment.length as usize) },
                &"needle".encode_utf16().collect::<Vec<_>>());
            assert_eq!(find_first(&model, "needle"), start);
            assert_eq!(model.history.indexed_rows, indexed + 1);
        }
    }

    #[test]
    fn leaving_an_alternate_screen_reuses_prepared_history_after_a_height_change() {
        let bases = [257, 263];
        for mode in [47, 1047, 1049] {
            let mut model = Model::new(12, 40, 4096, 1);
            model.feed(0, b"needle\r\n", 0).unwrap();
            model.feed(0, &b"row\r\n".repeat(4054), 0).unwrap();
            model.feed(0, b"abcdefghijklMN\r\n", 0).unwrap();
            model.feed(0, &b"row\r\n".repeat(38), 0).unwrap();
            while model.prepare_history(bases, true) == Err(BUSY) {}
            assert_eq!(model.prepare_history(bases, false), Ok(4096));
            let boundary = 4056;
            assert_eq!(model.history.len(), boundary);
            let moved_row = model.screen[0].id;
            let moved_point = model.point_at(boundary, 0).unwrap();
            assert_eq!(moved_point.offset, 12);
            let range = model.history_range(model.point_at(boundary - 1, 0).unwrap(),
                model.point_at(boundary, 2).unwrap()).unwrap();
            let needle = model.point_at(0, 0).unwrap();
            let indexed = model.history.indexed_rows;
            let enter = format!("\x1b[?{mode}h");
            let leave = format!("\x1b[?{mode}l");

            for (parked_height, height) in [(40, 39), (39, 40)] {
                model.feed(0, enter.as_bytes(), 0).unwrap();
                model.resize(12, height).unwrap();
                assert_eq!(model.history.len(), 4096 - parked_height);
                model.history.row_visits.set(0);
                let required = model.preflight(0, 0, leave.as_bytes(), 0).unwrap();
                let estimate_visits = model.history.row_visits.replace(0);
                assert!(estimate_visits <= 2, "mode {mode}: estimated using {estimate_visits} rows");
                model.set_limit(required).unwrap();
                model.feed(0, leave.as_bytes(), 0).unwrap();
                let apply_visits = model.history.row_visits.get();
                assert!(apply_visits <= 2, "mode {mode}: applied using {apply_visits} rows");
                assert!(model.quota_bytes() <= required);
                assert_eq!(model.prepare_history(bases, false), Ok(4096), "mode {mode}, height {height}");
                assert_eq!(model.history.len(), 4096 - height);
                let moved = if height == 39 { model.history.back().unwrap() } else { &model.screen[0] };
                assert_eq!(moved.id, moved_row, "mode {mode}, height {height}");
                assert_eq!(model.history.indexed_rows, indexed + 1);

                let mut fragments = [std::mem::MaybeUninit::uninit(), std::mem::MaybeUninit::uninit()];
                let page = model.read_history_page(Some(&range), None, 100, 4096, &mut fragments).unwrap();
                assert_eq!(page.count, 2);
                let fragment = unsafe { fragments[1].assume_init_ref() };
                assert_eq!(fragment.position, moved_point);
                assert_eq!(unsafe { std::slice::from_raw_parts(fragment.text, fragment.length as usize) },
                    &[u16::from(b'M'), u16::from(b'N')]);
                assert_eq!(find_first(&model, "needle"), needle);
                model.set_limit(u64::MAX).unwrap();
            }
        }
    }

    #[test]
    fn row_text_positions_search_and_range_proofs_agree() {
        let mut model = Model::new(16, 3, 100, 1);
        model.feed(0, "ABC\r\nA界B\r\nA\u{feff}\u{feff}BZ".as_bytes(), 0).unwrap();
        let snapshot = model.snapshot().unwrap();
        let rows = unsafe { std::slice::from_raw_parts(snapshot.rows, snapshot.row_count as usize) };
        assert_eq!(rows[0].position_count, 0);
        let positions = |row: usize| unsafe {
            let view = &rows[row];
            std::slice::from_raw_parts(view.positions, view.position_count as usize)
        };
        assert_eq!((positions(1)[2].start, positions(1)[2].column), (2, 3));
        assert_eq!((positions(2)[3].start, positions(2)[3].column), (3, 1));
        let text = unsafe { std::slice::from_raw_parts(rows[2].text, rows[2].text_length as usize) };
        assert_eq!(String::from_utf16(text).unwrap(), "A\u{feff}\u{feff}BZ");
        let bases = [257, 263];
        model.prepare_history(bases, true).unwrap();
        let start = model.point_at(2, 3).unwrap();
        assert_eq!(find_first(&model, "BZ"), start);
        let range = model.history_range(start, model.point_at(2, 4).unwrap()).unwrap();
        model.feed(0, b"\x1b[3;3HD", 0).unwrap();
        model.prepare_history(bases, false).unwrap();
        assert_eq!(model.verify_history_range(&range), Ok(()));
        model.feed(0, b"\x1b[3;2HZ\x1b[3;2HB", 0).unwrap();
        model.prepare_history(bases, false).unwrap();
        assert_eq!(model.verify_history_range(&range), Err(RANGE_CHANGED));
    }

    #[test]
    fn observation_can_catch_up_when_output_evicts_a_full_build_slice() {
        let mut model = Model::new(80, 24, 5000, 1);
        for _ in 0..5000 {
            model.feed(0, b"initial\r\n", 0).unwrap();
        }
        let bases = [257, 263];
        assert_eq!(model.prepare_history(bases, true), Err(BUSY));
        for _ in 0..2400 {
            model.feed(0, b"streaming\r\n", 0).unwrap();
        }
        assert_eq!(model.prepare_history(bases, true), Ok(5000));
        for _ in 0..2400 {
            model.feed(0, b"continued\r\n", 0).unwrap();
        }
        assert_eq!(model.prepare_history(bases, false), Ok(5000));
    }
}
