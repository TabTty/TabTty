use super::{CellShift, HistoryTail, Model, Row, RowContinuation};
use std::collections::{HashMap, VecDeque};
use std::ops::Index;
use std::mem::size_of;
use std::time::{Duration, Instant};

const BUILD_ROWS: usize = 2048;
pub(super) const BUSY: i32 = 6;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct HistoryProof {
    first: u64,
    second: u64,
    first_power: u64,
    second_power: u64,
    length: i64,
    revision: i64,
}

const RANGE_EVICTED: i32 = 7;
const RANGE_CHANGED: i32 = 8;
const CURSOR_EXPIRED: i32 = 10;

// Count work on the calling thread without retaining terminal positions.
std::thread_local! {
    static ENDPOINT_LOOKUPS: std::cell::Cell<u64> = std::cell::Cell::new(0);
    #[cfg(test)]
    static ROW_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    #[cfg(test)]
    pub(super) static SPAN_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[no_mangle]
pub extern "C" fn tc_history_endpoint_lookups() -> u64 {
    ENDPOINT_LOOKUPS.with(std::cell::Cell::get)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct HistoryPoint {
    pub line: i64,
    pub offset: i64,
}

impl HistoryPoint {
    fn at(row: &Row, offset: usize) -> Self {
        Self { line: row.logical.id, offset: row.logical.utf16 + offset as i64 }
    }
}

// Aggregates need powers to concatenate adjacent spans. An issued proof
// instead carries an occurrence reference in those two machine words.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpanProof {
    first: u64,
    second: u64,
    slot: u64,
    generation: u64,
    length: i64,
    revision: i64,
}

impl SpanProof {
    fn new(proof: HistoryProof, slot: usize, generation: u64) -> Self {
        Self { first: proof.first, second: proof.second, slot: slot as u64, generation,
            length: proof.length, revision: proof.revision }
    }

    fn matches(self, proof: HistoryProof) -> bool {
        self.first == proof.first && self.second == proof.second
            && self.length == proof.length && self.revision == proof.revision
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct HistoryRange {
    pub start: HistoryPoint,
    pub end: HistoryPoint,
    pub proof: SpanProof,
    pub end_boundary: u32,
}

enum PageTarget { Latest, Earlier }

// These physical positions belong to one ordered operation. Only HistoryPoint
// and its proof survive a change of geometry or retention.
#[derive(Clone, Copy)]
struct HistoryLocation {
    point: HistoryPoint,
    row: usize,
    offset: usize,
    line_first: usize,
    break_revision: Option<i64>,
}

#[derive(Clone, Copy)]
struct HistoryBounds {
    start: HistoryLocation,
    end: HistoryLocation,
}

impl HistoryBounds {
    fn occurrence_anchor(&self, row: &Row, hard_end: bool) -> Option<JoinAnchor> {
        let start = self.start;
        if start.point == self.end.point && !hard_end { return None; }
        // A leading break follows the final fragment, independently of
        // changes to the length or retention of preceding text.
        if start.offset == row.history_text().len() { return Some(JoinAnchor::hard_break(row)); }
        // The logical line ID identifies the first cell, but not a
        // break on an empty continuation at the same offset.
        if start.point.offset == 0 { return None; }
        Some(JoinAnchor::at(row, start.offset))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Endpoint {
    Start,
    End,
}

// A point at a wrap has two physical positions. Resolve each role once
// per operation and keep the proof and hard-ending checks independent.
type EndpointMap = HashMap<(HistoryPoint, Endpoint), HistoryLocation>;
pub(crate) const MAX_DEPENDENCIES: usize = 203;
// A search page can also need checkpoint, coverage, prefix and progress.
const ENDPOINT_CAPACITY: usize = 2 * MAX_DEPENDENCIES + 1;

struct HistoryEndpoints<'a> {
    model: &'a Model,
    archive: &'a Archive,
    positions: std::cell::RefMut<'a, EndpointMap>,
    // Only the current operation may borrow physical rows. Keep them ordered
    // by index so different offsets and endpoint roles can share a row.
    rows: [(usize, Option<&'a Row>); ENDPOINT_CAPACITY],
    row_count: usize,
    // Keep one candidate while searching or checking an invalidated position.
    candidate: Option<(usize, &'a Row)>,
    protected: ProtectedSlots,
}

impl Drop for HistoryEndpoints<'_> {
    fn drop(&mut self) {
        // Retain the storage, never the locations of a previous operation.
        self.positions.clear();
    }
}

impl<'a> HistoryEndpoints<'a> {
    fn new(model: &'a Model) -> Result<Self, i32> {
        let archive = model.prepared_history_index()?;
        let positions = archive.endpoints.try_borrow_mut().map_err(|_| BUSY)?;
        Ok(Self { model, archive, positions, rows: [(0, None); ENDPOINT_CAPACITY], row_count: 0,
            candidate: None, protected: ProtectedSlots::default() })
    }

    fn row_slot(&self, index: usize) -> Result<usize, usize> {
        self.rows[..self.row_count].binary_search_by_key(&index, |&(at, _)| at)
    }

    fn row(&self, index: usize) -> Result<&'a Row, i32> {
        if let Some((at, row)) = self.candidate {
            if at == index { return Ok(row); }
        }
        match self.row_slot(index) {
            Ok(slot) => self.rows[slot].1.ok_or(1),
            Err(_) => self.model.history_row(index),
        }
    }

    fn remember(&mut self, index: usize, row: &'a Row) -> Result<(), i32> {
        if let Err(slot) = self.row_slot(index) {
            if self.row_count == self.rows.len() { return Err(RESOURCE); }
            self.rows.copy_within(slot..self.row_count, slot + 1);
            self.rows[slot] = (index, Some(row));
            self.row_count += 1;
        }
        Ok(())
    }

    fn candidate_row(&mut self, index: usize) -> Result<&'a Row, i32> {
        let row = self.row(index)?;
        self.candidate = Some((index, row));
        Ok(row)
    }

    fn line_at(&mut self, index: usize) -> Result<(usize, usize), i32> {
        let line = self.candidate_row(index)?.logical.id;
        self.archive.line(line)?.ok_or(RANGE_EVICTED)
    }

    fn context_start(&mut self, mut first: usize, context: usize) -> Result<usize, i32> {
        for _ in 0..context {
            if first == 0 { break; }
            first = self.line_at(first - 1)?.0;
        }
        Ok(first)
    }

    fn point_at(&mut self, index: usize, endpoint: Endpoint) -> Result<HistoryPoint, i32> {
        let row = self.candidate_row(index)?;
        let offset = match endpoint {
            Endpoint::Start => 0,
            Endpoint::End => row.history_text().len(),
        };
        Ok(HistoryPoint::at(row, offset))
    }

    fn resolve_row(&mut self, index: usize, endpoint: Endpoint) -> Result<HistoryLocation, i32> {
        let point = self.point_at(index, endpoint)?;
        self.resolve(point, endpoint)
    }

    fn resolve(&mut self, point: HistoryPoint, endpoint: Endpoint) -> Result<HistoryLocation, i32> {
        if let Some(location) = self.positions.get(&(point, endpoint)) { return Ok(*location); }
        let (location, row) = self.locate(point, endpoint)?;
        self.remember(location.row, row)?;
        self.positions.insert((point, endpoint), location);
        Ok(location)
    }

    fn retirement_status(&self, anchor: JoinAnchor) -> i32 {
        // A logical line can outlive its physical head. A continuation
        // still indexed under its physical ID is also evidence of survival.
        match self.archive.line(anchor.row) {
            Ok(Some((first, _))) => match self.row(first) {
                Ok(row) if row.id == anchor.row => RANGE_CHANGED,
                Ok(_) => RANGE_EVICTED,
                Err(error) => error,
            },
            Ok(None) => RANGE_EVICTED,
            Err(error) => error,
        }
    }

    fn locate(&mut self, point: HistoryPoint, endpoint: Endpoint) -> Result<(HistoryLocation, &'a Row), i32> {
        let archive = self.archive;
        ENDPOINT_LOOKUPS.with(|count| count.set(count.get().wrapping_add(1)));
        let (mut first, mut last) = match archive.line(point.line) {
            Ok(Some(bounds)) => bounds,
            missing @ (Ok(None) | Err(RANGE_CHANGED)) => {
                let table = self.model.history.observations().borrow();
                if let Some(anchor) = table.head(point.line) {
                    return Err(self.retirement_status(anchor));
                }
                return Err(missing.err().unwrap_or_else(|| table.missing_line_status(point.line)));
            }
            Err(error) => return Err(error),
        };
        let (line_first, line_last) = (first, last);
        // Keep the row at the current upper bound when the search narrows.
        let mut upper = None;
        while first < last {
            let middle = first + (last - first) / 2;
            let row = self.row(middle)?;
            let stop = row.logical.utf16 + row.history_text().len() as i64;
            if stop < point.offset || (endpoint == Endpoint::Start && stop == point.offset) { first = middle + 1; }
            else { last = middle; upper = Some(row); }
        }
        let row = match upper { Some(row) => row, None => self.row(first)? };
        // Retirement checks can need this row even when the saved offset is no longer a boundary.
        self.candidate = Some((first, row));
        if first == line_first && point.offset < row.logical.utf16 { return Err(RANGE_EVICTED); }
        let offset = point.offset.checked_sub(row.logical.utf16).ok_or(RANGE_CHANGED)?;
        if !(0..=row.history_text().len() as i64).contains(&offset) { return Err(RANGE_CHANGED); }
        let offset = offset as usize;
        // A saved UTF-16 offset may now fall inside a replacement cluster.
        if !row.stored_at(offset).boundary { return Err(RANGE_CHANGED); }
        // The end belongs to the preceding fragment, but zero-length
        // continuations can put its explicit break on the last fragment.
        let break_revision = if endpoint == Endpoint::End && line_last + 1 < self.model.history_len() && offset == row.history_text().len() {
            let tail = if first == line_last { row } else { self.row(line_last)? };
            (!tail.soft && point.offset == tail.logical.utf16 + tail.history_text().len() as i64)
                .then_some(tail.break_revision)
        } else { None };
        Ok((HistoryLocation { point, row: first, offset, line_first, break_revision }, row))
    }

    fn aggregate(&self, mut start: usize, end: usize) -> Result<HistoryProof, i32> {
        let mut result = HistoryProof::EMPTY;
        if start > end || end > self.model.history_len() {
            return Err(1);
        }
        if start < self.model.history.len() {
            let archived_end = end.min(self.model.history.len());
            result = self.archive.archived_proof(start, archived_end);
            start = archived_end;
        }
        for index in start..end {
            result = result.append(whole(self.row(index)?, self.archive.bases));
        }
        Ok(result)
    }

    fn range_proof(&self, bounds: HistoryBounds, hard_end: bool)
        -> Result<(HistoryProof, Option<JoinAnchor>), i32>
    {
        let (first, from) = (bounds.start.row, bounds.start.offset);
        let (last, to) = (bounds.end.row, bounds.end.offset);
        let bases = self.archive.bases;
        let row = self.row(first)?;
        let part = |row: &Row, from: usize, to: usize| {
            if from > to || to > row.history_text().len() { return Err(1); }
            Ok(fragment(row, bases, from, to))
        };
        let newline = |revision| HistoryProof::text(bases, &[10], revision);
        let mut proof = if first > last && bounds.start.point == bounds.end.point {
            HistoryProof::EMPTY
        } else if first > last || first == last && from > to {
            return Err(RANGE_CHANGED);
        } else if first == last {
            part(row, from, to)?
        } else {
            let last_row = self.row(last)?;
            let mut leading = part(row, from, row.history_text().len())?;
            if !row.soft { leading = leading.append(newline(row.break_revision)); }
            let mut trailing = part(last_row, 0, to)?;
            trailing.revision = trailing.revision.max(last_row.entry_revision);
            leading.append(self.aggregate(first + 1, last)?).append(trailing)
        };
        if hard_end {
            proof = proof.append(newline(bounds.end.break_revision.ok_or(RANGE_CHANGED)?));
        }
        Ok((proof, bounds.occurrence_anchor(row, hard_end)))
    }

    fn bounds(&mut self, start: HistoryPoint, end: HistoryPoint) -> Result<HistoryBounds, i32> {
        Ok(HistoryBounds { start: self.resolve(start, Endpoint::Start)?, end: self.resolve(end, Endpoint::End)? })
    }

    fn verified(&mut self, range: &HistoryRange) -> Result<HistoryBounds, i32> {
        let observed = if range.proof.generation != 0 {
            let anchor = self.model.history.observations().borrow().resolve(range)?;
            self.protected.insert(range.proof.slot as usize);
            Some(anchor)
        } else { None };
        let result = self.bounds(range.start, range.end).and_then(|bounds| {
            // Identical glyphs from one input batch also share a revision.
            let (proof, anchor) = self.range_proof(bounds, range.end_boundary != 0)?;
            if anchor != observed || !range.proof.matches(proof) { return Err(RANGE_CHANGED); }
            Ok(bounds)
        });
        match (result, observed) {
            (Err(RANGE_CHANGED | RANGE_EVICTED | CURSOR_EXPIRED), Some(anchor)) =>
                Err(self.retirement_status(anchor)),
            (result, _) => result,
        }
    }

    fn tail(&mut self, target: PageTarget, last: usize, end: Option<usize>, limit: usize, byte_limit: u32) -> Result<HistoryBounds, i32> {
        let last_row = self.row(last)?;
        self.remember(last, last_row)?;
        let end = end.unwrap_or_else(|| last_row.history_text().len());
        let mut first = (last, last_row);
        let end_point = HistoryPoint::at(last_row, end);
        let mut start = end_point;
        let mut remaining = byte_limit;
        for index in (last.saturating_add(1).saturating_sub(limit)..=last).rev() {
            let row = if index == last { last_row } else { self.row(index)? };
            let to = if index == last { end } else { row.history_text().len() };
            let offset = suffix_start(row, to, &mut remaining);
            let from = if offset == 0 || offset < to {
                offset
            } else if remaining == byte_limit && HistoryPoint::at(row, to) == end_point {
                // Only empty soft fragments follow this excluded cluster.
                // An Earlier reference can name it for a larger request.
                if matches!(target, PageTarget::Latest) { return Err(RESOURCE); }
                row.spans(0, to).next_back().ok_or(RESOURCE)?.start
            } else { break };
            first = (index, row);
            start = HistoryPoint::at(row, from);
            if offset != 0 { break; }
        }
        self.remember(first.0, first.1)?;
        self.bounds(start, end_point)
    }

    fn range_from_bounds(&mut self, bounds: HistoryBounds, include_break: bool) -> Result<HistoryRange, i32> {
        let hard_end = include_break && bounds.end.break_revision.is_some();
        let (proof, anchor) = self.range_proof(bounds, hard_end)?;
        let start = bounds.start;
        let (slot, generation) = if let Some(anchor) = anchor {
            let key = self.model.history.observations().borrow_mut().record_anchor(start.point, anchor, &self.protected);
            self.protected.insert(key.0);
            key
        } else { (0, 0) };
        Ok(HistoryRange { start: start.point, end: bounds.end.point,
            proof: SpanProof::new(proof, slot, generation), end_boundary: hard_end as u32 })
    }

    fn match_context(&mut self, line: i64, context: usize, verified: HistoryBounds) -> Result<HistoryRange, i32> {
        let (first, mut right) = self.archive.line(line)?.ok_or(RANGE_EVICTED)?;
        let left = self.context_start(first, context)?;
        // Empty soft fragments can precede the resolved start at exactly
        // the same logical point. A newly inserted prefix cannot.
        let start = if left <= verified.start.row {
            if left < verified.start.row && self.point_at(left, Endpoint::Start)? != verified.start.point {
                return Err(RANGE_CHANGED);
            }
            verified.start
        } else {
            self.resolve_row(left, Endpoint::Start)?
        };
        for _ in 0..context {
            if right >= verified.end.row { break; }
            right = self.line_at(right + 1)?.1;
        }
        let fixed_end = right >= verified.end.row;
        let end = if fixed_end { verified.end }
            else { self.resolve_row(right, Endpoint::End)? };
        self.range_from_bounds(HistoryBounds { start, end }, !fixed_end)
    }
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
    pub remaining: SpanProof,
}

impl HistorySearchCheckpoint {
    fn range(self) -> HistoryRange {
        HistoryRange { start: self.position, end: self.end, proof: self.remaining, end_boundary: 0 }
    }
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

struct ScannedRow<'a> {
    index: usize,
    row: &'a Row,
    end_offset: usize,
}

#[derive(Default)]
struct SearchPart {
    text: Vec<u16>,
    boundaries: Vec<usize>,
    start: HistoryPoint,
    next: HistoryPoint,
    owned: usize,
}

enum SearchExtent<'a> {
    Window(&'a mut u32),
    Overlap(usize),
}

impl SearchPart {
    fn push<'a>(&mut self, index: usize, row: &'a Row, from: usize, to: usize,
        extent: SearchExtent<'_>) -> ScannedRow<'a>
    {
        let offset = self.text.len();
        if self.boundaries.is_empty() { self.boundaries.push(0); }
        let mut record = |end| self.boundaries.push(offset + (end - from));
        let end_offset = match extent {
            SearchExtent::Window(utf8) => prefix_end(row, from, to, utf8, None, record),
            SearchExtent::Overlap(units) => {
                let mut end = from;
                for span in row.spans(from, to) {
                    end = span.end;
                    record(end);
                    if end - from >= units { break; }
                }
                end
            }
        };
        self.text.extend_from_slice(&row.history_text()[from..end_offset]);
        ScannedRow { index, row, end_offset }
    }

    fn set_progress(&mut self, next: HistoryPoint) {
        self.owned = self.text.len();
        self.next = next;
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

    fn append(self, suffix: Self) -> Self {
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

fn utf8_bytes(text: &[u16]) -> u32 {
    char::decode_utf16(text.iter().copied())
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER).len_utf8() as u32)
        .sum()
}

fn prefix_end(row: &Row, from: usize, to: usize, utf8: &mut u32, mut json: Option<&mut u32>,
    mut record: impl FnMut(usize)) -> usize
{
    let text = row.history_text();
    for span in row.spans(from, to) {
        let cluster = &text[span.clone()];
        let size = utf8_bytes(cluster);
        if size > *utf8 { return span.start; }
        if let Some(remaining) = json.as_deref_mut() {
            let cost = json_cost(cluster);
            if cost > *remaining { return span.start; }
            *remaining -= cost;
        }
        *utf8 -= size;
        record(span.end);
    }
    to
}

fn suffix_start(row: &Row, to: usize, utf8: &mut u32) -> usize {
    let text = row.history_text();
    for span in row.spans(0, to).rev() {
        let size = utf8_bytes(&text[span.clone()]);
        if size > *utf8 { return span.end; }
        *utf8 -= size;
    }
    0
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

// Reflow replaces physical continuation IDs. Keep one bounded page
// of distinct absorbed history points across those rebuilds. A surviving target
// distinguishes an edit from losing the retained line itself.
const JOIN_LIMIT: usize = 512;

struct JoinedLine {
    former: HistoryPoint,
    anchor: JoinAnchor,
    generation: u64,
}

impl JoinedLine {
    // Only issued observations have a generation. A break at offset zero
    // can share its logical point with the original head of a joined line.
    fn is_head(&self) -> bool { self.generation == 0 }
}

// The first cell of a range moves with its fragment. Its logical
// line and UTF-16 offset may both change as preceding rows are edited.
#[derive(Clone, Copy, PartialEq, Eq)]
struct JoinAnchor {
    row: i64,
    column: u16,
    item: AnchorItem,
    // Keep the placement (including the format rank) after removal.
    // Further reflows still need it to classify retirement.
    removed: bool,
}

// Marks precede the cell at a column. An erased occurrence still follows
// the row for eviction, but must never identify a surviving neighbour.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AnchorItem {
    Format(u16),
    Cell,
    HardBreak,
    ErasedTail,
}

impl AnchorItem {
    fn follows_cell(self) -> bool { matches!(self, Self::Cell | Self::Format(_)) }
}

impl JoinAnchor {
    fn hard_break(row: &Row) -> Self {
        Self { row: row.id, column: 0, item: AnchorItem::HardBreak, removed: false }
    }

    fn placement(&mut self, line: i64, offset: i64, wide_tail: Option<(usize, i64)>) -> HistoryPoint {
        // The trailing column of a wide glyph has no cell occurrence.
        // Marks at that column still have their own positions.
        if let Some((column, lead)) = wide_tail {
            if self.column as usize == column && !matches!(self.item, AnchorItem::Format(_)) {
                self.removed = true;
                return HistoryPoint { line, offset: lead };
            }
        }
        HistoryPoint { line, offset }
    }

    fn at(row: &Row, offset: usize) -> Self {
        let (column, format) = row.column_and_format(offset);
        let item = format.map_or(AnchorItem::Cell, AnchorItem::Format);
        JoinAnchor { row: row.id, column, item, removed: false }
    }
}

// A retained line spans at most 100,000 rows of 1,024 columns.
// Count from its end so dropping a prefix cannot move a surviving slot.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct ColumnsFromEnd(u32);

impl ColumnsFromEnd {
    fn through(self, row: &Row) -> Self {
        if row.soft { Self(self.0 + u32::from(row.display_wrap_columns)) }
        else { Self(row.reflow_columns() as u32) }
    }

    fn at_column(self, column: u16) -> Self { Self(self.0.saturating_sub(u32::from(column))) }

    fn column_of(self, slot: Self) -> u16 { self.0.saturating_sub(slot.0) as u16 }
}

// Both coordinates fit in the existing bounded AI scratch entry.
// The join table has at most JOIN_LIMIT (512) slots.
struct Placement {
    slot: u16,
    point: HistoryPoint,
    display: ColumnsFromEnd,
}

impl Placement {
    fn slot(&self) -> usize { usize::from(self.slot) }
    fn text_key(&self) -> (i64, i64) { (self.point.line, self.point.offset) }
    fn display_key(&self) -> (i64, ColumnsFromEnd) { (self.point.line, self.display) }
}

// A single page or search must not evict its own dependencies while
// staging earlier pages, contexts or a continuation. Protection lasts
// only for this operation and never changes the age of an observation.
#[derive(Default)]
struct ProtectedSlots([u64; JOIN_LIMIT / 64]);

impl ProtectedSlots {
    fn insert(&mut self, slot: usize) { self.0[slot / 64] |= 1 << (slot % 64); }
    fn contains(&self, slot: usize) -> bool { self.0[slot / 64] & (1 << (slot % 64)) != 0 }
}

#[derive(Default)]
struct JoinTable {
    joins: Vec<JoinedLine>,
    placements: Vec<Placement>,
    next_join: usize,
    generation: u64,
    expired_joins: Option<std::ops::RangeInclusive<i64>>,
}

impl JoinTable {
    const BUDGET: usize = size_of::<std::cell::RefCell<Self>>()
        + JOIN_LIMIT * (size_of::<JoinedLine>() + size_of::<Placement>());

    fn new() -> Self {
        Self {
            joins: Vec::with_capacity(JOIN_LIMIT),
            placements: Vec::with_capacity(JOIN_LIMIT),
            ..Self::default()
        }
    }

    fn owned_bytes(&self) -> usize {
        size_of::<std::cell::RefCell<Self>>() + self.joins.capacity() * size_of::<JoinedLine>()
            + self.placements.capacity() * size_of::<Placement>()
    }

    fn head(&self, line: i64) -> Option<JoinAnchor> {
        self.joins.iter().find(|entry| entry.is_head() && entry.former.line == line)
            .map(|entry| entry.anchor)
    }

    fn resolve(&self, range: &HistoryRange) -> Result<JoinAnchor, i32> {
        self.joins.get(range.proof.slot as usize)
            .filter(|entry| entry.generation == range.proof.generation && entry.former == range.start)
            .map(|entry| entry.anchor).ok_or(CURSOR_EXPIRED)
    }

    // Translate the *current* occurrences at application time. A page can
    // be captured after preparation, and intervening edits before the resize
    // can change UTF-16 lengths without changing the physical column.
    fn reflow<'a>(&mut self, source: impl DoubleEndedIterator<Item = &'a Row> + Clone, target: &VecDeque<Row>) {
        if self.joins.is_empty() { return; }
        let joins = &mut self.joins;
        let placements = &mut self.placements;
        placements.clear();
        for slot in 0..joins.len() {
            placements.push(Placement { slot: slot as u16, point: HistoryPoint::default(), display: ColumnsFromEnd::default() });
        }
        placements.sort_unstable_by_key(|item| {
            let anchor = joins[item.slot()].anchor;
            (anchor.row, !anchor.item.follows_cell(), anchor.column, anchor.item)
        });
        let mut rows = source.clone().peekable();
        let mut line = rows.peek().map(|row| HistoryPoint::at(row, 0));
        for row in rows {
            let start = line.unwrap_or(HistoryPoint { line: row.id, offset: 0 });
            let first = placements.partition_point(|item| joins[item.slot()].anchor.row < row.id);
            let rest = &mut placements[first..];
            let count = rest.partition_point(|item| joins[item.slot()].anchor.row == row.id);
            if count != 0 {
                Self::locate_occurrences(row, start, &mut rest[..count], joins);
            }
            line = match row.retiring_continuation() {
                RowContinuation::HardBreak => None,
                RowContinuation::SoftWrap(end) => Some(HistoryPoint {
                    line: start.line, offset: start.offset + end.utf16 - row.logical.utf16,
                }),
            };
        }
        // Erased tails share a UTF-16 offset with their successor. Project
        // their display slots separately, using the same bounded scratch.
        let erased = |p: &Placement| joins[p.slot()].anchor.item == AnchorItem::ErasedTail;
        placements.sort_unstable_by_key(|p| {
            if erased(p) { (true, (joins[p.slot()].anchor.row, 0)) } else { (false, p.text_key()) }
        });
        let text_count = placements.partition_point(|p| !erased(p));
        let (placements, blanks) = placements.split_at_mut(text_count);
        if !blanks.is_empty() {
            Self::reflow_erased_tails(source.rev(), target, blanks, joins);
        }
        for row in target {
            let start = row.logical.utf16;
            let len = row.history_text().len();
            let first = placements.partition_point(|item| item.text_key() < (row.logical.id, start));
            for item in &placements[first..] {
                if item.point.line != row.logical.id { break; }
                let offset = (item.point.offset - start) as usize;
                if offset > len || row.soft && offset == len { break; }
                let anchor = &mut joins[item.slot()].anchor;
                if anchor.item == AnchorItem::HardBreak {
                    anchor.row = row.id;
                } else {
                    *anchor = JoinAnchor { removed: anchor.removed, ..JoinAnchor::at(row, offset) };
                }
            }
        }
    }

    // Count columns from the retained end. This also handles a width
    // reduction that discarded a prefix while projecting the line.
    fn reflow_erased_tails<'a>(
        source: impl Iterator<Item = &'a Row>,
        target: &VecDeque<Row>,
        blanks: &mut [Placement],
        joins: &mut [JoinedLine],
    ) {
        let mut tail = ColumnsFromEnd::default();
        let mut first_retained = None;
        for row in source {
            first_retained = Some(row.id);
            tail = tail.through(row);
            let first = blanks.partition_point(|item| joins[item.slot()].anchor.row < row.id);
            for item in &mut blanks[first..] {
                let anchor = joins[item.slot()].anchor;
                if anchor.row != row.id { break; }
                item.display = tail.at_column(anchor.column);
            }
        }
        blanks.sort_unstable_by_key(Placement::display_key);
        for row in target.iter().rev() {
            if !row.soft { tail = ColumnsFromEnd::default(); }
            let end = tail.through(row);
            // A second erase can collapse an observed slot onto the line
            // end (distance zero). Only the final fragment owns that end.
            // At internal wrap boundaries the following fragment owns it.
            let first = if row.soft {
                blanks.partition_point(|item| item.display_key() <= (row.logical.id, tail))
            } else {
                blanks.partition_point(|item| item.point.line < row.logical.id)
            };
            // Reflow keeps the first source row's ID for each line, even
            // when its original prefix was already gone. A surviving head
            // absorbs collapsed padding at column zero. A new continuation
            // at the retention limit must not inherit discarded slots.
            let kept_head = row.id == row.logical.id || Some(row.id) == first_retained;
            for item in &blanks[first..] {
                if item.point.line != row.logical.id || item.display > end && !kept_head { break; }
                let anchor = &mut joins[item.slot()].anchor;
                anchor.row = row.id;
                anchor.column = end.column_of(item.display);
            }
            tail = end;
        }
    }

    fn locate_occurrences(row: &Row, start: HistoryPoint, pending: &mut [Placement], joins: &mut [JoinedLine]) {
        let mut offset = start.offset;
        let mut last_span = start;
        let mut next = 0;
        let mut previous = None;
        let mut wide_tail = None;
        let mut rank = 0;
        // A dirty row has no usable position cache. Visit its display items
        // directly, without materializing plain text or mutating the row.
        // Trailing display padding contributes no history positions.
        // An erased wrap with no stored span keeps its display slot.
        let end_column = row.visit_history(|text, column, width| {
            if previous != Some(column) { rank = 0; }
            let kind = if width == 0 { AnchorItem::Format(rank) } else { AnchorItem::Cell };
            while let Some(item) = pending.get_mut(next) {
                let anchor = &mut joins[item.slot()].anchor;
                if !anchor.item.follows_cell() { break; }
                // A removed occurrence still follows the covering cell for
                // retirement. It cannot match a live occurrence again.
                let key = (anchor.column as usize, anchor.item);
                if key > (column, kind) { break; }
                if key != (column, kind) { anchor.removed = true; }
                item.point = anchor.placement(start.line, offset, wide_tail);
                next += 1;
            }
            if width == 0 { rank += 1; }
            previous = Some(column);
            if width == 2 { wide_tail = Some((column + 1, offset)); }
            last_span.offset = offset;
            offset += text.len() as i64;
        });
        for item in &mut pending[next..] {
            let anchor = &mut joins[item.slot()].anchor;
            // A trailing cell can disappear independently of the prefix.
            // Keep its display slot even when it stood in for a removed LF.
            let erased_tail = anchor.item.follows_cell() && usize::from(anchor.column) >= end_column;
            if anchor.item == AnchorItem::ErasedTail || row.soft && (erased_tail || offset == start.offset) {
                if row.soft {
                    let last = row.display_wrap_columns.saturating_sub(1);
                    anchor.column = if anchor.item == AnchorItem::HardBreak { last } else { anchor.column.min(last) };
                }
                anchor.item = AnchorItem::ErasedTail;
                anchor.removed = true;
                item.point = start;
            } else if anchor.item == AnchorItem::HardBreak && row.soft {
                // The former end also starts the next fragment. Retire
                // the break with the last stored span on this side.
                anchor.item = AnchorItem::Cell;
                anchor.removed = true;
                item.point = last_span;
            } else if anchor.item == AnchorItem::HardBreak {
                item.point = HistoryPoint { line: start.line, offset };
            } else {
                if anchor.item != AnchorItem::Cell { anchor.removed = true; }
                item.point = anchor.placement(start.line, offset, wide_tail);
            }
        }
    }

    fn shift_joins(&mut self, row: &Row, shift: CellShift) {
        for join in &mut self.joins {
            if join.anchor.row == row.id && join.anchor.item.follows_cell() {
                join.anchor.column = shift.project(join.anchor.column as usize) as u16;
            }
        }
    }

    fn missing_line_status(&self, line: i64) -> i32 {
        if self.expired_joins.as_ref().map_or(false, |ids| ids.contains(&line)) {
            CURSOR_EXPIRED
        } else {
            RANGE_EVICTED
        }
    }

    fn record_head(&mut self, row: i64) {
        let anchor = JoinAnchor { row, column: 0, item: AnchorItem::Cell, removed: false };
        if let Some(head) = self.joins.iter_mut().find(|entry| entry.is_head() && entry.former.line == row) {
            head.anchor = anchor;
            return;
        }
        let former = HistoryPoint { line: row, offset: 0 };
        self.insert(JoinedLine { former, anchor, generation: 0 }, &ProtectedSlots::default());
    }

    fn record_anchor(&mut self, former: HistoryPoint, anchor: JoinAnchor, protected: &ProtectedSlots) -> (usize, u64) {
        if let Some((slot, existing)) = self.joins.iter().enumerate()
            .find(|(_, entry)| !entry.is_head() && entry.former == former && entry.anchor == anchor)
        {
            return (slot, existing.generation);
        }
        self.generation += 1;
        let join = JoinedLine { former, anchor, generation: self.generation };
        (self.insert(join, protected), self.generation)
    }

    fn insert(&mut self, join: JoinedLine, protected: &ProtectedSlots) -> usize {
        if self.joins.len() < JOIN_LIMIT {
            self.joins.push(join);
            self.joins.len() - 1
        } else {
            // At most MAX_DEPENDENCIES entries belong to one response.
            while protected.contains(self.next_join) { self.next_join = (self.next_join + 1) % JOIN_LIMIT; }
            let slot = self.next_join;
            let lost = self.joins[slot].former;
            // Partial spans carry a generation. Only a missing head needs
            // the discarded ID interval to distinguish expiry from eviction.
            if self.joins[slot].is_head() {
                self.expired_joins = Some(match &self.expired_joins {
                    None => lost.line..=lost.line,
                    Some(ids) => lost.line.min(*ids.start())..=lost.line.max(*ids.end()),
                });
            }
            self.joins[slot] = join;
            self.next_join = (slot + 1) % JOIN_LIMIT;
            slot
        }
    }
}

pub(super) struct Scrollback {
    joined: Option<Box<std::cell::RefCell<JoinTable>>>,
    rows: VecDeque<Row>,
    charge: RowCharge,
    index: Option<Archive>,
    #[cfg(test)]
    indexed_rows: usize,
    #[cfg(test)]
    row_visits: std::cell::Cell<usize>,
}

#[derive(Default)]
struct RowCharge {
    bytes: usize,
    terminal_cells: u64,
    terminal_items: usize,
    erased_wraps: usize,
    cell_capacity: u64,
}

impl RowCharge {
    fn for_row(row: &Row) -> Self {
        let (terminal_cells, terminal_items) = row.terminal_pending();
        Self {
            bytes: row.bytes(),
            terminal_cells,
            terminal_items,
            erased_wraps: usize::from(row.erased_wrap()),
            cell_capacity: row.cells.capacity() as u64,
        }
    }

    fn include(&mut self, row: &Row) {
        let row = Self::for_row(row);
        self.bytes += row.bytes;
        self.terminal_cells += row.terminal_cells;
        self.terminal_items += row.terminal_items;
        self.erased_wraps += row.erased_wraps;
        self.cell_capacity += row.cell_capacity;
    }

    fn exclude(&mut self, row: &Row) {
        let row = Self::for_row(row);
        self.bytes -= row.bytes;
        self.terminal_cells -= row.terminal_cells;
        self.terminal_items -= row.terminal_items;
        self.erased_wraps -= row.erased_wraps;
        self.cell_capacity -= row.cell_capacity;
    }

}

impl Scrollback {
    pub(super) fn new(retained: usize) -> Self {
        Self {
            rows: VecDeque::with_capacity(retained),
            charge: RowCharge::default(),
            index: None,
            joined: Default::default(),
            #[cfg(test)]
            indexed_rows: 0,
            #[cfg(test)]
            row_visits: std::cell::Cell::new(0),
        }
    }


    fn observations(&self) -> &std::cell::RefCell<JoinTable> {
        self.joined.as_deref().expect("Prepared history owns an observation table")
    }

    pub(super) fn reflow_joins(&mut self, screen: &VecDeque<Row>, target: &VecDeque<Row>) {
        if let Some(table) = &mut self.joined {
            table.get_mut().reflow(self.rows.iter().chain(screen), target);
        }
    }

    pub(super) fn record_join(&mut self, row: i64) {
        if let Some(table) = &mut self.joined {
            table.get_mut().record_head(row);
        }
    }

    pub(super) fn shift_joins(&mut self, row: &Row, shift: CellShift) {
        if let Some(table) = &mut self.joined { table.get_mut().shift_joins(row, shift); }
    }

    pub(super) fn owned_bytes(&self, retained: usize) -> u64 {
        (super::row_ring_bytes(&self.rows) + self.charge.bytes) as u64
            + self.index.as_ref().map_or(0, |_| Archive::required(retained))
    }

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
    pub(super) fn cell_capacity(&self) -> u64 { self.charge.cell_capacity }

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

    pub(super) fn len(&self) -> usize { self.rows.len() }
    pub(super) fn is_empty(&self) -> bool { self.rows.is_empty() }
    pub(super) fn has_erased_wraps(&self) -> bool { self.charge.erased_wraps != 0 }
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

    pub(super) fn index_is_current(&self) -> bool {
        self.index.as_ref().map_or(false, |index| index.count() == self.rows.len())
    }

    pub(super) fn push(&mut self, mut row: Row) {
        row.archived_preceding_soft = self.rows.back().map_or(0, Self::next_soft_distance);
        self.charge.include(&row);
        self.rows.push_back(row);
    }

    pub(super) fn pop_front(&mut self, first_screen_row: Option<&mut Row>) -> Option<Row> {
        let row = self.rows.pop_front()?;
        if let Some(index) = &mut self.index {
            index.remove_front(&row);
        }
        self.charge.exclude(&row);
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
        if let Some(index) = &mut self.index {
            if index.count() > self.rows.len() {
                index.remove_back(&row);
            }
        }
        self.charge.exclude(&row);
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
            let mut prior = first.checked_sub(1).map(|index| self.rows[index].continuation());
            for row in self.rows.range_mut(first..) {
                if let Some(prior) = prior { row.start_after(prior); }
                prior = Some(row.retiring_continuation());
            }
            if let Some(prior) = prior { next.start_after(prior); }
        }
        self.rows.clear();
        self.index = None;
        self.charge = RowCharge::default();
    }

    pub(super) fn replace(&mut self, mut rows: VecDeque<Row>) {
        self.charge = RowCharge::default();
        let mut preceding = 0;
        for row in &mut rows {
            row.archived_preceding_soft = preceding;
            preceding = Self::next_soft_distance(row);
            self.charge.include(row);
        }
        self.rows = rows;
        self.index = None;
    }

    pub(super) fn edit<T>(&mut self, index: usize, edit: impl FnOnce(&mut Row) -> T) -> T {
        #[cfg(test)]
        self.count_row_visit();
        let row = &mut self.rows[index];
        let soft = row.soft;
        self.charge.exclude(row);
        let result = edit(row);
        self.charge.include(row);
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

    // The visible continuation may be the only text following a gap
    // that starts in scrollback. Invalidate just the affected suffix.
    pub(super) fn update_tail(&mut self, end: usize, mut follows: HistoryTail, stamp: i64) {
        for index in (0..end).rev() {
            let row = &self[index];
            if !row.soft || row.history_tail() == follows { break; }
            let anchored = row.has_history_content();
            self.edit_content(index, |row| row.set_history_tail(follows, Some(stamp)));
            if anchored { break; }
            follows = self[index].history_start();
        }
    }

    pub(super) fn edit_content<T>(&mut self, index: usize, edit: impl FnOnce(&mut Row) -> T) -> T {
        // This row and its successors can have different proofs and offsets.
        // Keep the indexed prefix available for the next preparation.
        if let Some(archive) = &mut self.index {
            while archive.count() > index {
                archive.remove_back(&self.rows[archive.count() - 1]);
            }
        }
        self.edit(index, |row| {
            let result = edit(row);
            row.refresh_plain();
            result
        })
    }

    pub(super) fn edit_rows(&mut self, mut edit: impl FnMut(&mut Row)) {
        for row in &mut self.rows {
            let before = row.bytes();
            edit(row);
            self.charge.bytes = self.charge.bytes - before + row.bytes();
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
        let mut prior = indexed.checked_sub(1).map(|i| self.rows[i].continuation());
        for row in self.rows.range_mut(indexed..).take(maximum) {
            let before = row.bytes();
            row.prepare_position(&mut prior);
            self.charge.bytes = self.charge.bytes - before + row.bytes();
            archive.append(row, whole(row, archive.bases));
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

// A row can stop being the start of a logical line without leaving
// retention. Keep that distinction in the existing bounded row index.
#[derive(Clone, Copy)]
enum LineEntry<T> {
    Bounds(T, T),
    Joined,
}

impl<T: Copy> LineEntry<T> {
    fn index(map: &mut HashMap<i64, Self>, row: &Row, at: T) {
        map.entry(row.logical.id).and_modify(|entry| {
            if let Self::Bounds(_, last) = entry { *last = at; }
        }).or_insert(Self::Bounds(at, at));
        if row.id != row.logical.id {
            map.insert(row.id, Self::Joined);
        }
    }

    fn bounds(&self) -> Result<(T, T), i32> {
        match *self {
            Self::Bounds(first, last) => Ok((first, last)),
            Self::Joined => Err(RANGE_CHANGED),
        }
    }
}

struct Archive {
    prepared_generation: u64,
    endpoints: std::cell::RefCell<EndpointMap>,
    capacity: usize,
    tree: Vec<HistoryProof>,
    lines: HashMap<i64, LineEntry<u64>>,
    head: u64,
    tail: u64,
    page: HashMap<i64, LineEntry<usize>>,
    bases: [u64; 2],
}

impl Archive {
    pub(super) fn required(limit: usize) -> u64 {
        let tree = 2 * limit.next_power_of_two() * size_of::<HistoryProof>();
        (tree + limit * 96 + 512 * 96) as u64
    }

    fn new(limit: usize, bases: [u64; 2]) -> Self {
        let capacity = limit.next_power_of_two();
        Self {
            capacity,
            prepared_generation: 0,
            endpoints: std::cell::RefCell::new(HashMap::with_capacity(ENDPOINT_CAPACITY)),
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

    fn append(&mut self, row: &Row, proof: HistoryProof) {
        LineEntry::index(&mut self.lines, row, self.tail);
        let mut leaf = self.capacity + self.slot(self.tail);
        self.tree[leaf] = proof;
        self.tail += 1;
        while leaf > 1 {
            leaf /= 2;
            self.tree[leaf] = self.tree[leaf * 2].append(self.tree[leaf * 2 + 1]);
        }
    }

    fn remove_front(&mut self, row: &Row) {
        if self.head == self.tail { return; }
        self.head += 1;
        self.remove_row(row);
    }

    fn remove_back(&mut self, row: &Row) {
        self.tail -= 1;
        self.remove_row(row);
    }

    fn remove_row(&mut self, row: &Row) {
        if row.id != row.logical.id { self.lines.remove(&row.id); }
        let line = row.logical.id;
        match self.lines.get_mut(&line) {
            Some(LineEntry::Bounds(first, last)) if *first != *last => {
                *first = (*first).max(self.head);
                *last = (*last).min(self.tail - 1);
            }
            Some(LineEntry::Bounds(..)) => { self.lines.remove(&line); }
            _ => unreachable!("indexed history line is present"),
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

fn whole(row: &Row, bases: [u64; 2]) -> HistoryProof {
    let mut proof = fragment(row, bases, 0, row.history_text().len());
    proof.revision = proof.revision.max(row.entry_revision);
    if row.soft {
        proof
    } else {
        proof.append(HistoryProof::text(bases, &[10], row.break_revision))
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
    HistoryProof::text(bases, &row.history_text()[from..to], revision)
}

impl Model {
    fn prepared_history_index(&self) -> Result<&Archive, i32> {
        self.history.index.as_ref().filter(|index| index.count() == self.history.len()).ok_or(BUSY)
    }

    // This storage is owned by the archive but used exclusively by AI.
    // The caller reserves it separately before creating the index.
    const fn endpoint_budget() -> u64 {
        // Allow for bucket rounding, control bytes and alignment.
        (2 * ENDPOINT_CAPACITY * (size_of::<((HistoryPoint, Endpoint), HistoryLocation)>() + 2)) as u64
    }

    pub const fn history_cache_budget() -> u64 {
        Self::endpoint_budget() + JoinTable::BUDGET as u64
    }

    pub fn history_cache_bytes(&self) -> u64 {
        // The observation table follows the content through index rebuilds.
        let endpoints = if self.history.index.is_some() { Self::endpoint_budget() } else { 0 };
        endpoints + self.history.joined.as_ref().map_or(0, |table| table.borrow().owned_bytes() as u64)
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
        self.history.joined.get_or_insert_with(|| Box::new(std::cell::RefCell::new(JoinTable::new())));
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
        let mut prior = self.history.rows.back().map(Row::continuation);
        archive.page.clear();
        let page = self
            .parked
            .as_mut()
            .map_or(&mut self.screen, |parked| &mut parked.screen);
        let used = Row::used_rows(page);
        for (index, row) in page.iter_mut().take(used).enumerate() {
            row.prepare_position(&mut prior);
            LineEntry::index(&mut archive.page, row, index);
        }
        let count = self.history.len() + used;
        self.update_accounting();
        self.history.index.as_mut().unwrap().prepared_generation = self.generation;
        Ok(count)
    }

    fn normal_rows(&self) -> std::collections::vec_deque::Iter<'_, Row> {
        let screen = self.parked.as_ref().map_or(&self.screen, |parked| &parked.screen);
        screen.range(..Row::used_rows(screen))
    }

    fn history_row(&self, index: usize) -> Result<&Row, i32> {
        #[cfg(test)]
        ROW_READS.set(ROW_READS.get() + 1);
        if index < self.history.len() {
            self.history.get(index)
        } else {
            self.parked
                .as_ref()
                .map_or(&self.screen, |parked| &parked.screen)
                .get(index - self.history.len())
                .filter(|row| row.used())
        }
        .ok_or(1)
    }

    fn history_len(&self) -> usize { self.history.len() + self.normal_rows().len() }

    #[cfg(test)]
    fn point_at(&self, row: usize, offset: usize) -> Result<HistoryPoint, i32> {
        Ok(HistoryPoint::at(self.history_row(row)?, offset))
    }

    #[cfg(test)]
    fn history_range(&self, start: HistoryPoint, end: HistoryPoint) -> Result<HistoryRange, i32> {
        let mut endpoints = HistoryEndpoints::new(self)?;
        let bounds = endpoints.bounds(start, end)?;
        endpoints.range_from_bounds(bounds, true)
    }

    #[cfg(test)]
    fn verify_history_range(&self, range: &HistoryRange) -> Result<(), i32> {
        self.verify_history_ranges(std::slice::from_ref(range), 100, &std::sync::atomic::AtomicU32::new(0))
    }

    pub fn verify_history_ranges(&self, ranges: &[HistoryRange], milliseconds: u32,
        cancelled: &std::sync::atomic::AtomicU32) -> Result<(), i32>
    {
        let deadline = Instant::now() + Duration::from_millis(u64::from(milliseconds));
        let mut endpoints = HistoryEndpoints::new(self)?;
        if endpoints.archive.prepared_generation != self.generation { return Err(BUSY); }
        for range in ranges {
            if cancelled.load(std::sync::atomic::Ordering::Relaxed) != 0 || Instant::now() >= deadline {
                return Err(BUSY);
            }
            endpoints.verified(range)?;
        }
        Ok(())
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
        // Current and previous page, plus a distinct continuation if present.
        let mut endpoints = HistoryEndpoints::new(self)?;
        let (bounds, range) = if let Some(range) = requested {
            (endpoints.verified(range)?, *range)
        } else {
            let tail = endpoints.tail(PageTarget::Latest, count - 1, None, fragments.len(), byte_limit)?;
            (tail, endpoints.range_from_bounds(tail, true)?)
        };
        let end_at = (bounds.end.row, bounds.end.offset);
        let start = match position {
            Some(point) if point != range.start => {
                let cursor = endpoints.resolve(point, Endpoint::Start)?;
                let at = (cursor.row, cursor.offset);
                if at < (bounds.start.row, bounds.start.offset) || (at > end_at && point != range.end) {
                    return Err(RANGE_CHANGED);
                }
                cursor
            }
            _ => bounds.start,
        };
        let (first, offset) = (start.row, start.offset);
        // Equal logical points can resolve to different empty soft fragments.
        // A continuation at the end still owns the final break, just like
        // a page that starts there.
        let (last, end) = if start.point == range.end { (first, offset) } else { end_at };
        let mut utf8 = byte_limit;
        let mut json = output_budget;
        page.range = range;
        page.flags = PAGE_HAS_RANGE;
        let first_retained = endpoints.row(0)?.logical;
        for index in first..=last {
            let row = endpoints.row(index)?;
            let from = if index == first { offset } else { 0 };
            let to = if index == last { end } else { row.history_text().len() };
            if page.count as usize == fragments.len() || json < FRAGMENT_COST {
                if page.count == 0 { return Err(RESOURCE); }
                page.next = HistoryPoint::at(row, from);
                page.flags |= PAGE_HAS_NEXT;
                break;
            }
            json -= FRAGMENT_COST;
            let cut = prefix_end(row, from, to, &mut utf8, Some(&mut json), |_| {});
            if cut == from && to != from && page.count == 0 { return Err(RESOURCE); }
            if cut != from || to == from {
                let line_end = cut == row.history_text().len() && (index < last && !row.soft || index == last && range.end_boundary != 0);
                let position = HistoryPoint::at(row, from);
                let before = row.stored_before(from);
                let flags = u32::from(line_end) * FRAGMENT_LINE_END
                    | u32::from(position.offset > 0) * FRAGMENT_CONTINUES_BEFORE
                    | u32::from(cut < row.history_text().len() || row.soft && !line_end) * FRAGMENT_CONTINUES_AFTER
                    | u32::from(first_retained.id == row.logical.id && first_retained.utf16 > 0) * FRAGMENT_PREFIX_MISSING
                    | u32::from(index + 1 == count && row.soft) * FRAGMENT_SUFFIX_MISSING;
                fragments[page.count as usize].write(HistoryFragmentView { position, cluster_offset: row.logical.stored + before as i64,
                    text: row.history_text()[from..cut].as_ptr(), length: (cut - from) as u32, flags });
                page.count += 1;
            }
            if cut != to {
                page.next = HistoryPoint::at(row, cut);
                page.flags |= PAGE_HAS_NEXT;
                break;
            }
        }
        // A run of empty soft fragments can share the page start. Jump to
        // the preceding content, leaving the break with the current page.
        let start = bounds.start;
        let previous = if start.offset != 0 {
            Some((start.row, Some(start.offset)))
        } else {
            let edge = if start.row > start.line_first {
                endpoints.resolve(start.point, Endpoint::End)?
            } else { start };
            if edge.offset != 0 { Some((edge.row, Some(edge.offset))) }
            else if edge.row > 0 { Some((edge.row - 1, None)) }
            else { None }
        };
        if let Some((earlier, end)) = previous {
            let prior = endpoints.tail(PageTarget::Earlier, earlier, end, fragments.len(), byte_limit)?;
            if prior.start.point != page.range.start || prior.end.point != page.range.end {
                // If this page starts on an empty continuation it already
                // owns the break at the shared logical position.
                page.earlier = endpoints.range_from_bounds(prior, prior.end.point != page.range.start)?;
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
        // Search interval, context prefix and the end of the captured window.
        let mut endpoints = HistoryEndpoints::new(self)?;
        let (bounds, remaining) = if let Some(cursor) = checkpoint {
            (endpoints.verified(&cursor.range())?, cursor.remaining)
        } else {
            let bounds = HistoryBounds {
                start: endpoints.resolve_row(0, Endpoint::Start)?,
                end: endpoints.resolve_row(last_index, Endpoint::End)?,
            };
            (bounds, endpoints.range_from_bounds(bounds, false)?.proof)
        };
        let (start, end) = (bounds.start.point, bounds.end.point);
        let (first, offset) = (bounds.start.row, bounds.start.offset);
        let (last, end_offset) = (bounds.end.row, bounds.end.offset);
        let context_first = endpoints.context_start(bounds.start.line_first, context)?;
        let context_start = endpoints.point_at(context_first, Endpoint::Start)?;
        let context_prefix = if context_start == start { None }
            else {
                let prefix = endpoints.bounds(context_start, start)?;
                Some(endpoints.range_from_bounds(prefix, true)?)
            };
        let mut parts = Vec::new();
        let (mut progress, mut utf8) = (start, SEARCH_BYTES);
        // Progress can point to the next row while coverage ends on this one.
        let mut covered = None;
        let mut overlap_start = (first, offset);
        let mut part: Option<SearchPart> = None;
        for index in first..=last.min(first + SEARCH_ROWS - 1) {
            if index > first && Instant::now() >= slice_deadline { break; }
            let row = endpoints.row(index)?;
            let from = if index == first { offset } else { 0 };
            let to = if index == last { end_offset } else { row.history_text().len() };
            let starts_part = part.is_none();
            let current = part.get_or_insert_with(|| SearchPart { start: HistoryPoint::at(row, from), ..SearchPart::default() });
            let scanned = current.push(index, row, from, to, SearchExtent::Window(&mut utf8));
            let cut = scanned.end_offset;
            if cut == from && cut != to {
                if starts_part { part = None; }
                break;
            }
            covered = Some(scanned);
            progress = if cut < to { HistoryPoint::at(row, cut) }
                else if index == last { end }
                else { endpoints.point_at(index + 1, Endpoint::Start)? };
            overlap_start = if cut < to { (index, cut) } else { (index + 1, 0) };
            if cut == to && (!row.soft || index == last) {
                current.set_progress(progress);
                parts.push(part.take().unwrap());
            }
            if cut < to || utf8 == 0 { break; }
        }
        if let Some(mut partial) = part {
            partial.set_progress(progress);
            let (mut index, mut from) = overlap_start;
            while index <= last && partial.text.len() - partial.owned < query_length - 1 {
                let row = endpoints.row(index)?;
                if row.logical.id != partial.start.line { break; }
                let to = if index == last { end_offset } else { row.history_text().len() };
                let units = query_length - 1 - (partial.text.len() - partial.owned);
                covered = Some(partial.push(index, row, from, to, SearchExtent::Overlap(units)));
                if !row.soft { break; }
                index += 1;
                from = 0;
            }
            parts.push(partial);
        }
        let covered = if let Some(scanned) = covered {
            endpoints.remember(scanned.index, scanned.row)?;
            HistoryPoint::at(scanned.row, scanned.end_offset)
        } else { start };
        let coverage = if start == covered {
            None
        } else if covered == end {
            Some(HistoryRange { start, end, proof: remaining, end_boundary: 0 })
        } else {
            let end = endpoints.resolve(covered, Endpoint::End)?;
            Some(endpoints.range_from_bounds(HistoryBounds { start: bounds.start, end }, true)?)
        };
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
        // Two endpoints per context, plus checkpoint, coverage, prefix and progress.
        let mut endpoints = HistoryEndpoints::new(self)?;
        let bounds = endpoints.verified(&start.range())?;
        let mut coverage_end = bounds.end;
        if let Some(covered) = window.covered {
            if covered.end != start.end {
                coverage_end = endpoints.verified(&covered)?.end;
            }
            page.covered = covered;
            page.flags |= SEARCH_HAS_COVERAGE;
        }
        let mut verified = bounds;
        if !window.matches.is_empty() {
            if let Some(prefix) = &window.context_prefix {
                verified.start = endpoints.verified(prefix)?.start;
            }
        }
        if matches.len() < window.matches.len() { return Err(1); }
        // Matches are in receive order. All matches on a logical line share its context.
        let mut last_context = None;
        for (output, found) in matches.iter_mut().zip(&window.matches) {
            if Instant::now() >= deadline { return Err(BUSY); }
            let part = &window.parts[found.part];
            let position = part.position(found.offset);
            let range = match last_context {
                Some((line, range)) if line == position.line => range,
                _ => {
                    let range = endpoints.match_context(position.line, context, verified)?;
                    last_context = Some((position.line, range));
                    range
                }
            };
            output.write(HistoryMatchView { position, context: range, text: part.text[found.offset..].as_ptr(),
                length: window.query_length as u32 });
        }
        if window.progress != start.position {
            page.scanned = if window.progress == start.end {
                start.range()
            } else if window.progress == coverage_end.point {
                page.covered
            } else {
                let end = endpoints.resolve(window.progress, Endpoint::End)?;
                endpoints.range_from_bounds(HistoryBounds { start: bounds.start, end }, true)?
            };
            page.flags |= SEARCH_HAS_SCANNED;
        }
        if window.progress != start.end {
            if window.progress == start.position && window.matches.is_empty() { return Err(BUSY); }
            if window.progress != start.position {
                let next = HistoryBounds { start: endpoints.resolve(window.progress, Endpoint::Start)?, end: bounds.end };
                page.next = HistorySearchCheckpoint { position: window.progress, end: start.end,
                    remaining: endpoints.range_from_bounds(next, false)?.proof };
            }
            page.flags |= SEARCH_HAS_NEXT;
        }
        if Instant::now() >= deadline { return Err(BUSY); }
        Ok(page)
    }

    #[cfg(test)]
    fn history_aggregate(&self, start: usize, end: usize) -> Result<HistoryProof, i32> {
        HistoryEndpoints::new(self)?.aggregate(start, end)
    }

}

impl Archive {
    fn line(&self, line: i64) -> Result<Option<(usize, usize)>, i32> {
        let mut bounds = self.lines.get(&line).map(LineEntry::bounds).transpose()?.map(|(first, last)| {
            (
                (first - self.head) as usize,
                (last - self.head) as usize,
            )
        });
        if let Some(entry) = self.page.get(&line) {
            let (first, last) = entry.bounds()?;
            let count = self.count();
            bounds = Some((bounds.map_or(first + count, |old| old.0), last + count));
        }
        Ok(bounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{row_text, utf16le};

    fn prepare(model: &mut Model) {
        model.prepare_history([31337, 65537], true).unwrap();
    }

    fn check_retained_prefix(model: &Model, line: i64, expected: &[(i64, i64, &str)]) {
        let mut fragments = [const { std::mem::MaybeUninit::uninit() }; 100];
        let page = model.read_history_page(None, None, 256 * 1024, 384 * 1024, &mut fragments).unwrap();
        assert_eq!(page.count as usize, model.history_len());
        assert!(expected.len() <= page.count as usize);
        for (slot, &(offset, stored, text)) in fragments.iter().zip(expected) {
            // The prepared page remains borrowed until the next model mutation.
            let fragment = unsafe { slot.assume_init_ref() };
            assert_eq!(fragment.position, HistoryPoint { line, offset });
            assert_eq!(fragment.cluster_offset, stored);
            assert_eq!(fragment.length as usize, text.encode_utf16().count());
            assert!(!fragment.text.is_null());
            let actual = unsafe { std::slice::from_raw_parts(fragment.text, fragment.length as usize) };
            assert_eq!(String::from_utf16(actual).unwrap(), text);
        }
    }

    #[test]
    fn history_keeps_logical_offsets_after_retirement() {
        let mut model = Model::new(4, 1, 100, 1);
        let line = model.screen[0].id;
        let row = "e\u{301}ABC";
        model.feed(0, row.repeat(130).as_bytes(), 0).unwrap();
        assert_eq!(model.prepare_history([101, 103], true).unwrap(), 100);
        let expected: Vec<_> = (0..100).map(|i| (150 + 5 * i, 120 + 4 * i, row)).collect();
        check_retained_prefix(&model, line, &expected);
    }

    fn observed_second_line(input: &[u8]) -> (Model, HistoryRange) {
        let mut model = Model::new(4, 5, 100, 1);
        model.feed(0, input, 0).unwrap();
        prepare(&mut model);
        let range = model.history_range(model.point_at(1, 0).unwrap(), model.point_at(1, 1).unwrap()).unwrap();
        (model, range)
    }

    #[test]
    fn joined_line_compares_requested_offsets_to_the_retained_prefix() {
        for (count, expected) in [(16, RANGE_CHANGED), (19, RANGE_CHANGED), (20, RANGE_EVICTED)] {
            let (mut model, old) = observed_second_line(b"ABCD\r\nE");
            model.feed(0, b"\x1b[1;4HDE", 0).unwrap();
            model.feed(0, &vec![b'F'; count], 0).unwrap();
            model.feed(0, b"\x1b[3J", 0).unwrap();
            for width in [4, 8, 4] {
                model.resize(width, 5).unwrap();
                prepare(&mut model);
                assert_eq!(model.verify_history_range(&old), Err(expected), "count={count} width={width}");
            }
        }
    }

    #[test]
    fn joined_line_retains_repeated_evidence_and_expires_displaced_metadata() {
        for distinct in [false, true] {
            let (mut model, old) = observed_second_line(b"ABCD\r\nE\r\nGHIJ\r\nK");
            model.feed(0, b"\x1b[1;4HDE", 0).unwrap();
            for _ in 0..=JOIN_LIMIT {
                if distinct { model.feed(0, b"\x1b[4;1H\x1b[LK", 0).unwrap(); }
                model.feed(0, b"\x1b[3;4HJK\x1b[3;1H\r\nK", 0).unwrap();
            }
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&old), Err(RANGE_CHANGED));
            model.resize(8, 5).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&old), Err(if distinct { CURSOR_EXPIRED } else { RANGE_CHANGED }));
        }
    }

    #[test]
    fn joined_retention_follows_the_fragment_after_prefix_edits() {
        for (edit, width, retire, expected) in [
            ("A\u{301}", 4, "\x1b[S\x1b[3J", RANGE_CHANGED),
            ("\u{feff}A", 4, "\x1b[S\x1b[3J", RANGE_CHANGED),
            ("界界", 2, "\x1b[3;2HFFFF\x1b[3S\x1b[3J", RANGE_EVICTED),
            ("界界", 2, "\x1b[3;2HFFFF\x1b[2S\x1b[3J", RANGE_CHANGED),
        ] {
            let (mut model, old) = observed_second_line(b"ABCD\r\nE");
            model.feed(0, format!("\x1b[1;4HDE\x1b[1;1H{edit}").as_bytes(), 0).unwrap();
            model.resize(8, 5).unwrap();
            model.resize(width, 5).unwrap();
            model.feed(0, retire.as_bytes(), 0).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&old), Err(expected), "{edit:?}");
        }
    }

    fn joined_three_lines(rows: usize) -> impl Iterator<Item = (Model, HistoryRange)> {
        [b"\x1b[2;4HHI\x1b[1;4HDE", b"\x1b[1;4HDE\x1b[2;4HHI"].into_iter().map(move |join| {
            let mut model = Model::new(4, rows, 100, 1);
            model.feed(0, b"ABCD\r\nEFGH\r\nI", 0).unwrap();
            prepare(&mut model);
            let tail = model.history_range(model.point_at(2, 0).unwrap(), model.point_at(2, 1).unwrap()).unwrap();
            model.feed(0, join, 0).unwrap();
            (model, tail)
        })
    }

    #[test]
    fn joined_retention_follows_the_suffix_when_the_head_splits_off() {
        for (mut model, old) in joined_three_lines(5) {
            model.feed(0, b"\x1b[1;1H\r\n\x1b[S\x1b[3J", 0).unwrap();
            model.resize(8, 5).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&old), Err(RANGE_CHANGED));
        }
    }

    #[test]
    fn joined_retention_keeps_the_unretired_part_of_a_long_fragment() {
        for resize in [false, true] {
            let mut model = Model::new(4, 5, 100, 1);
            model.feed(0, b"ABCD\r\nEFGHI", 0).unwrap();
            prepare(&mut model);
            let first = model.history_range(model.point_at(1, 0).unwrap(), model.point_at(1, 4).unwrap()).unwrap();
            let last = model.history_range(model.point_at(2, 0).unwrap(), model.point_at(2, 1).unwrap()).unwrap();
            model.feed(0, b"\x1b[1;4HDE", 0).unwrap();
            if resize {
                model.resize(8, 5).unwrap();
                model.resize(4, 5).unwrap();
            }
            model.feed(0, b"\x1b[2S\x1b[3J", 0).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&first), Err(RANGE_EVICTED));
            assert_eq!(model.verify_history_range(&last), Err(RANGE_CHANGED));
        }
    }

    #[test]
    fn joined_retention_tracks_shifts_inside_the_reflowed_row() {
        for (shift, width, expected) in [
            ("\x1b[@", 5, RANGE_CHANGED),
            ("\x1b[2@", 5, RANGE_CHANGED),
            ("\x1b[2@\x1b[P", 5, RANGE_CHANGED),
            ("\x1b[2@\x1b[2P", 5, RANGE_EVICTED),
            ("\x1b[4hX\x1b[4l", 5, RANGE_CHANGED),
        ] {
            let (mut model, old) = observed_second_line(b"ABCD\r\nE");
            model.feed(0, b"\x1b[1;4HDE", 0).unwrap();
            model.resize(8, 5).unwrap();
            model.feed(0, format!("\x1b[1;1H{shift}").as_bytes(), 0).unwrap();
            model.resize(width, 5).unwrap();
            model.feed(0, b"\x1b[S\x1b[3J", 0).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&old), Err(expected), "{shift:?}");
        }
    }

    #[test]
    fn history_dependency_limit_agrees_with_managed_publication() {
        let mut model = Model::new(4, 3, 100, 1);
        model.feed(0, b"A", 0).unwrap();
        prepare(&mut model);
        let mut buffer = [std::mem::MaybeUninit::uninit()];
        let range = model.read_history_page(None, None, 256, 384 * 1024, &mut buffer).unwrap().range;
        let cancelled = std::sync::atomic::AtomicU32::new(0);
        for case in include_str!("../../../tests/fixtures/history-dependencies.txt").lines() {
            let (count, accepted) = case.split_once(' ').unwrap();
            let ranges = vec![range; count.parse().unwrap()];
            let status = unsafe {
                crate::tc_history_verify((&mut model as *mut Model).cast(), ranges.as_ptr(),
                    ranges.len() as u32, 100, &cancelled)
            };
            let expected = match accepted { "1" => 0, "0" => 1, _ => panic!("Invalid case: {case}") };
            assert_eq!(status, expected, "{case}");
        }
    }

    fn capture_tail(columns: usize, input: &[u8], limit: u32) -> (Model, HistoryPageView) {
        let mut model = Model::new(columns, 5, 100, 1);
        model.feed(0, input, 0).unwrap();
        let page = latest_page(&mut model, limit);
        (model, page)
    }

    fn captured_page(input: &[u8], limit: u32) -> (Model, HistoryRange) {
        let (model, page) = capture_tail(4, input, limit);
        (model, page.range)
    }

    fn latest_page(model: &mut Model, limit: u32) -> HistoryPageView {
        prepare(model);
        let mut buffer = [std::mem::MaybeUninit::uninit()];
        model.read_history_page(None, None, limit, 384 * 1024, &mut buffer).unwrap()
    }

    fn latest_fragment(model: &mut Model, limit: u32) -> HistoryRange {
        latest_page(model, limit).range
    }

    fn first_checkpoint(model: &Model, query: u16) -> HistorySearchCheckpoint {
        let mut window = model.capture_history_search(None, 1, 0, 100).unwrap();
        let mut out = [std::mem::MaybeUninit::uninit()];
        window.scan(&[query], true, 1, 4096, 100, ordinal_equals).unwrap();
        let page = model.complete_history_search(&window, 0, 100, &mut out).unwrap();
        assert_ne!(page.flags & SEARCH_HAS_NEXT, 0);
        page.next
    }

    fn saved_penultimate_byte(columns: usize, input: &str) -> (Model, HistoryRange) {
        let (model, page) = capture_tail(columns, input.as_bytes(), 1);
        assert_ne!(page.flags & PAGE_HAS_EARLIER, 0);
        (model, page.earlier)
    }

    fn before_and_after_resize(model: &mut Model, columns: usize, mut check: impl FnMut(&Model)) {
        prepare(model);
        check(model);
        model.resize(columns, 5).unwrap();
        prepare(model);
        check(model);
    }

    fn narrowed_tab_tail(columns: usize) -> Model {
        let mut model = Model::new(columns, 5, 100, 1);
        model.feed(0, b"\x1b[3gA\t", 0).unwrap();
        model.resize(2, 5).unwrap();
        model
    }

    #[test]
    fn empty_tail_excludes_appended_text_without_following_a_cell() {
        for (width, rows) in [(8, 1), (202, 200)] {
            let mut model = narrowed_tab_tail(width);
            prepare(&mut model);
            let mut buffer: [_; 200] = std::array::from_fn(|_| std::mem::MaybeUninit::uninit());
            let out = &mut buffer[..rows];
            let saved = model.read_history_page(None, None, 65536, 384 * 1024, out).unwrap().range;
            assert_eq!((saved.start.offset, saved.end.offset, saved.end_boundary), (1, 1, 0));
            model.feed(0, b"B", 0).unwrap();
            before_and_after_resize(&mut model, 7, |model| {
                assert_eq!(model.verify_history_range(&saved), Ok(()));
                let page = model.read_history_page(Some(&saved), None, 65536, 384 * 1024, out).unwrap();
                assert_eq!(page.count, 1);
                let fragment = unsafe { out[0].assume_init_ref() };
                assert_eq!((fragment.position, fragment.length, fragment.flags & FRAGMENT_LINE_END), (saved.start, 0, 0));
            });
        }
    }

    #[test]
    fn pages_starting_with_a_break_do_not_move_with_inserted_blank_cells() {
        let mut model = Model::new(8, 5, 100, 1);
        model.feed(0, b"A\t\r\nB", 0).unwrap();
        model.resize(3, 5).unwrap();
        prepare(&mut model);
        let mut out: [_; 2] = std::array::from_fn(|_| std::mem::MaybeUninit::uninit());
        let saved = model.read_history_page(None, None, 2, 384 * 1024, &mut out[..1]).unwrap().earlier;
        let longer = model.read_history_page(None, None, 2, 384 * 1024, &mut out).unwrap().range;
        assert_eq!(longer.start, saved.start);
        assert_ne!(longer.end, saved.end);
        assert_eq!((saved.start.offset, saved.end.offset, saved.end_boundary), (1, 1, 1));
        model.feed(0, b"\x1b[3;1H\x1b[@", 0).unwrap();
        before_and_after_resize(&mut model, 7, |model| {
            assert_eq!(model.verify_history_range(&saved), Ok(()));
            assert_eq!(model.verify_history_range(&longer), Ok(()));
            let page = model.read_history_page(Some(&saved), None, 2, 384 * 1024, &mut out).unwrap();
            assert_eq!(page.count, 1);
            let fragment = unsafe { out[0].assume_init_ref() };
            assert_eq!((fragment.length, fragment.flags & FRAGMENT_LINE_END), (0, FRAGMENT_LINE_END));
        });
    }

    #[test]
    fn byte_limit_cannot_hide_a_cluster_behind_empty_soft_fragments() {
        for (text, cost) in [("界", 3), ("A\u{301}", 3), ("🍀", 4)] {
            let mut model = Model::new(8, 5, 100, 1);
            model.feed(0, format!("\x1b[3g{text}\t").as_bytes(), 0).unwrap();
            model.resize(2, 5).unwrap();
            prepare(&mut model);
            let mut out: [_; 5] = std::array::from_fn(|_| std::mem::MaybeUninit::uninit());
            for limit in 1..cost {
                assert_eq!(model.read_history_page(None, None, limit, 384 * 1024, &mut out).err(), Some(RESOURCE));
                // The last display row alone is genuinely empty.
                let last = model.read_history_page(None, None, limit, 384 * 1024, &mut out[..1]).unwrap();
                assert_eq!(last.range.start, last.range.end);
                assert_ne!(last.flags & PAGE_HAS_EARLIER, 0);
                let earlier = Some(&last.earlier);
                assert_eq!(model.read_history_page(earlier, None, limit, 384 * 1024, &mut out).err(), Some(RESOURCE));
            }
            let page = model.read_history_page(None, None, cost, 384 * 1024, &mut out).unwrap();
            assert_eq!((page.range.start.offset, page.range.end.offset), (0, text.encode_utf16().count() as i64));
        }
    }

    #[test]
    fn erased_cells_in_padding_stay_changed_until_the_line_retires() {
        for erase in ["\x1b[J", "\x1b[2X\x1b[3;1H\x1b[3X", "\x1b[K\x1b[3;1H\x1b[K"] {
            let (mut model, saved) = saved_penultimate_byte(3, "ABCDFFG");
            let mut out = [std::mem::MaybeUninit::uninit()];
            assert_eq!((saved.start.offset, saved.end.offset), (5, 6));
            let next = first_checkpoint(&model, u16::from(b'F'));
            assert_eq!(next.position, saved.start);
            model.feed(0, format!("\x1b[2;2H{erase}").as_bytes(), 0).unwrap();
            for width in [None, Some(9), Some(3), Some(9)] {
                if let Some(columns) = width { model.resize(columns, 5).unwrap(); }
                prepare(&mut model);
                assert_eq!(model.verify_history_range(&saved), Err(RANGE_CHANGED), "{erase:?} {width:?}");
                assert_eq!(model.read_history_page(Some(&saved), None, 1, 384 * 1024, &mut out).err(), Some(RANGE_CHANGED));
                assert_eq!(model.capture_history_search(Some(&next), 1, 0, 100).err(), Some(RANGE_CHANGED));
            }
            model.feed(0, b"\x1b[S\x1b[3J", 0).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&saved), Err(RANGE_EVICTED));
            assert_eq!(model.capture_history_search(Some(&next), 1, 0, 100).err(), Some(RANGE_EVICTED));
        }
    }

    #[test]
    fn saved_empty_page_rejects_a_point_inside_a_new_cluster() {
        for (replacement, expected) in [
            ("😀", Err(RANGE_CHANGED)),
            ("A\u{301}", Err(RANGE_CHANGED)),
            ("👩‍💻", Err(RANGE_CHANGED)),
            ("Z", Ok(())),
            ("AB", Ok(())),
            ("界", Ok(())),
            ("é", Ok(())),
        ] {
            let mut model = narrowed_tab_tail(8);
            let saved = latest_fragment(&mut model, 65536);
            assert_eq!((saved.start.offset, saved.end.offset), (1, 1));
            model.feed(0, format!("\x1b[H{replacement}").as_bytes(), 0).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&saved), expected, "{replacement}");
            let mut out = [std::mem::MaybeUninit::uninit()];
            let read = model.read_history_page(Some(&saved), None, 65536, 384 * 1024, &mut out);
            assert_eq!(read.map(|_| ()), expected);
        }
    }

    #[test]
    fn continuation_emits_the_last_break_of_an_empty_wrapped_line_once() {
        let mut model = Model::new(4, 5, 100, 1);
        model.feed(0, b"ABC\r\n\t\r\nX\r\nY", 0).unwrap();
        prepare(&mut model);
        let mut out: [_; 2] = std::array::from_fn(|_| std::mem::MaybeUninit::uninit());
        let earlier = model.read_history_page(None, None, 65536, 384 * 1024, &mut out).unwrap().earlier;
        let mut window = model.capture_history_search(None, 1, 1, 100).unwrap();
        window.scan(&[u16::from(b'A')], true, 1, 4096, 100, ordinal_equals).unwrap();
        let mut matches = [std::mem::MaybeUninit::uninit()];
        let results = model.complete_history_search(&window, 1, 100, &mut matches).unwrap();
        assert_eq!(results.count, 1);
        let context = unsafe { matches[0].assume_init_ref() }.context;
        model.resize(2, 5).unwrap();
        prepare(&mut model);
        for saved in [earlier, context] {
            let first = model.read_history_page(Some(&saved), None, 65536, 384 * 1024, &mut out).unwrap();
            assert_eq!(first.count, 2);
            assert_ne!(first.flags & PAGE_HAS_NEXT, 0);
            assert_eq!(first.next, saved.end);
            assert_ne!(unsafe { out[1].assume_init_ref() }.flags & FRAGMENT_LINE_END, 0);
            let last = model.read_history_page(Some(&saved), Some(first.next), 65536, 384 * 1024, &mut out).unwrap();
            assert_eq!((last.count, last.flags & PAGE_HAS_NEXT), (1, 0));
            let line = unsafe { out[0].assume_init_ref() };
            assert_eq!((line.length, line.flags & FRAGMENT_LINE_END), (0, FRAGMENT_LINE_END));
        }
    }

    fn saved_tab_break(prefix: &str, offset: i64) -> (Model, HistoryRange) {
        let mut model = Model::new(8, 5, 100, 1);
        model.feed(0, format!("{prefix}\t\r\nX").as_bytes(), 0).unwrap();
        model.resize(4, 5).unwrap();
        let saved = latest_page(&mut model, 65536).earlier;
        assert_eq!((saved.start.offset, saved.end.offset, saved.end_boundary), (offset, offset, 1));
        (model, saved)
    }

    fn assert_stale_page(model: &mut Model, saved: &HistoryRange, status: i32) {
        prepare(model);
        assert_prepared_stale_page(model, saved, status);
    }

    fn assert_prepared_stale_page(model: &Model, saved: &HistoryRange, status: i32) {
        assert_eq!(model.verify_history_range(saved), Err(status));
        let mut out = [std::mem::MaybeUninit::uninit()];
        let read = model.read_history_page(Some(saved), None, 65536, 384 * 1024, &mut out);
        assert_eq!(read.err(), Some(status));
    }

    #[test]
    fn edited_break_survives_retirement_of_the_preceding_fragment() {
        for (edit, expected) in [("A\u{301}", Err(RANGE_CHANGED)), ("A\u{feff}", Err(RANGE_CHANGED)), ("Z", Ok(()))] {
            let (mut model, saved) = saved_tab_break("A", 1);
            model.feed(0, format!("\x1b[H{edit}").as_bytes(), 0).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&saved), expected);
            model.feed(0, b"\x1b[S\x1b[3J", 0).unwrap();
            before_and_after_resize(&mut model, 8, |model| {
                assert_eq!(model.verify_history_range(&saved), expected);
                let mut out = [std::mem::MaybeUninit::uninit()];
                assert_eq!(model.read_history_page(Some(&saved), None, 65536, 384 * 1024, &mut out).map(|_| ()), expected);
            });
            model.feed(0, b"\x1b[S\x1b[3J", 0).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&saved), Err(RANGE_EVICTED));
        }
    }

    fn break_ranges(model: &Model, saved: HistoryRange) -> [HistoryRange; 3] {
        let mut out: [_; 2] = std::array::from_fn(|_| std::mem::MaybeUninit::uninit());
        let longer = model.read_history_page(None, None, 65536, 384 * 1024, &mut out).unwrap().range;
        assert_eq!(longer.start, saved.start);
        let mut window = model.capture_history_search(None, 1, 1, 100).unwrap();
        window.scan(&[u16::from(b'X')], true, 1, 4096, 100, ordinal_equals).unwrap();
        let mut matches = [std::mem::MaybeUninit::uninit()];
        let results = model.complete_history_search(&window, 1, 100, &mut matches).unwrap();
        assert_eq!(results.count, 1);
        let context = unsafe { matches[0].assume_init_ref() }.context;
        assert_eq!(context.start, saved.start);
        [saved, longer, context]
    }

    fn width_round_trip(model: &mut Model, width: usize) {
        model.resize(width, 5).unwrap();
        model.resize(4, 5).unwrap();
    }

    #[test]
    fn zero_offset_break_tracks_the_retained_fragment_for_pages_and_context() {
        let (mut model, saved) = saved_tab_break("", 0);
        let ranges = break_ranges(&model, saved);
        model.feed(0, b"\x1b[HA", 0).unwrap();
        // A new observation of the line head must not replace the break.
        prepare(&mut model);
        let mut all: [_; 5] = std::array::from_fn(|_| std::mem::MaybeUninit::uninit());
        let head = model.read_history_page(None, None, 65536, 384 * 1024, &mut all).unwrap().range;
        assert_eq!(head.start, saved.start);
        model.feed(0, b"\x1b[S\x1b[3J", 0).unwrap();
        prepare(&mut model);
        for old in ranges { assert_stale_page(&mut model, &old, RANGE_CHANGED); }
        assert_eq!(model.verify_history_range(&head), Err(RANGE_EVICTED));
    }

    #[test]
    fn replaced_break_retires_with_its_preceding_cells_after_reflow() {
        for edit in ["BCDEF", "BC界F", "BC🍀F", "BCDE\u{301}F", "BCDE\u{feff}F"] {
            for separate in [false, true] {
                for width in [2, 3, 8, 12] {
                    let (mut model, saved) = saved_tab_break("A", 1);
                    model.feed(0, format!("\x1b[2;1H{edit}").as_bytes(), 0).unwrap();
                    width_round_trip(&mut model, width);
                    if separate { model.feed(0, b"\x1b[2;1H\r\n", 0).unwrap(); }
                    for status in [RANGE_CHANGED, RANGE_EVICTED, RANGE_EVICTED] {
                        model.feed(0, b"\x1b[S\x1b[3J", 0).unwrap();
                        assert_stale_page(&mut model, &saved, status);
                    }
                }
            }
        }
    }

    #[test]
    fn erased_wrap_retires_an_overwritten_break_with_its_empty_fragment() {
        for (prefix, offset) in [("", 0), ("A", 1), ("AB", 2)] {
            for erase in ["\x1b[J", "\x1b[K\x1b[3;1H\x1b[K", "\x1b[4X\x1b[3;1H\x1b[X", "\x1b[4P\x1b[3;1H\x1b[P"] {
                for before in [false, true] {
                    for width in [2, 3, 5, 8, 10] {
                        let (mut model, saved) = saved_tab_break(prefix, offset);
                        model.feed(0, b"\x1b[2;1HBCDEF", 0).unwrap();
                        if before {
                            width_round_trip(&mut model, 8);
                        }
                        model.feed(0, format!("\x1b[2;1H{erase}").as_bytes(), 0).unwrap();
                        width_round_trip(&mut model, width);
                        model.feed(0, b"\x1b[2;1H\r\nZ", 0).unwrap();
                        for status in [RANGE_CHANGED, RANGE_EVICTED] {
                            model.feed(0, b"\x1b[S\x1b[3J", 0).unwrap();
                            assert_stale_page(&mut model, &saved, status);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_mark_shifted_to_the_start_stays_on_its_own_fragment() {
        for width in [2, 3, 5, 8, 12] {
            let (mut model, saved) = saved_tab_break("", 0);
            model.feed(0, "\x1b[2;1HBCDE\u{feff}F\x1b[2;1H\x1b[4P\x1b[3;1H\x1b[P".as_bytes(), 0).unwrap();
            width_round_trip(&mut model, width);
            model.feed(0, b"\x1b[2;1H\r\nZ\x1b[S\x1b[3J", 0).unwrap();
            assert_stale_page(&mut model, &saved, RANGE_CHANGED);
            let mut out: [_; 5] = std::array::from_fn(|_| std::mem::MaybeUninit::uninit());
            let page = model.read_history_page(None, None, 65536, 384 * 1024, &mut out).unwrap();
            assert!(page.count >= 2);
            let first = unsafe { out[0].assume_init_ref() };
            assert_eq!(first.length, 1);
            assert_eq!(unsafe { *first.text }, 0xfeff);
            model.feed(0, b"\x1b[S\x1b[3J", 0).unwrap();
            assert_stale_page(&mut model, &saved, RANGE_EVICTED);
        }
    }

    #[test]
    fn erased_slots_survive_collapsing_format_padding_until_their_line_retires() {
        for mark in ["\u{feff}", "\u{200b}", "B", "界", ""] {
            for bytes in 1..=4 {
                let (mut model, page) = capture_tail(4, b"ABCDEFGHI", bytes);
                let saved = page.earlier;
                assert_eq!((saved.start.offset, saved.end.offset), (8 - i64::from(bytes), 8));
                check_collapsed_padding(&mut model, &[saved], mark, b"\x1b[HABCDEFGHI");
            }
            let (mut model, page) = capture_tail(4, b"\r\nX", 65536);
            let ranges = break_ranges(&model, page.earlier);
            model.feed(0, b"\x1b[HABCDEFGHI", 0).unwrap();
            check_collapsed_padding(&mut model, &ranges, mark, b"\x1b[H\x1b[K\r\nX");
        }
    }

    fn check_collapsed_padding(model: &mut Model, ranges: &[HistoryRange], mark: &str, restore: &[u8]) {
        let erase = format!("\x1b[H\x1b[K\x1b[2;1H\x1b[K\x1b[3;1H\x1b[K\x1b[2;1H\x1b[K{mark}");
        model.feed(0, erase.as_bytes(), 0).unwrap();
        model.resize(2, 5).unwrap();
        model.feed(0, b"\x1b[3;1H\x1b[KA", 0).unwrap();
        before_and_after_resize(model, 4, |model| {
            for old in ranges { assert_prepared_stale_page(model, old, RANGE_CHANGED); }
        });
        model.feed(0, restore, 0).unwrap();
        for old in ranges { assert_stale_page(model, old, RANGE_CHANGED); }
        model.feed(0, b"\x1b[H\r\nZ\x1b[3S\x1b[3J", 0).unwrap();
        for old in ranges { assert_stale_page(model, old, RANGE_EVICTED); }
    }

    #[test]
    fn erased_slots_do_not_transfer_to_a_retained_suffix_after_truncation() {
        let (mut model, saved) = saved_penultimate_byte(4, "ABCDX");
        model.feed(0, b"\x1b[1;2H\x1b[K\x1b[2;2H", 0).unwrap();
        model.feed(0, &[b'Y'; 200], 0).unwrap();
        assert_stale_page(&mut model, &saved, RANGE_CHANGED);
        model.resize(2, 5).unwrap();
        assert_stale_page(&mut model, &saved, RANGE_EVICTED);
        model.resize(4, 5).unwrap();
        assert_stale_page(&mut model, &saved, RANGE_EVICTED);
    }

    #[test]
    fn erased_cells_retire_with_their_own_fragment() {
        for bytes in 1..=4 {
            for width in [2, 3, 5, 8] {
                let (mut model, page) = capture_tail(4, b"ABCDX", bytes);
                let saved = page.earlier;
                assert_eq!((saved.start.offset, saved.end.offset), (4 - i64::from(bytes), 4));
                model.feed(0, b"\x1b[H\x1b[K\x1b[2;1H\x1b[K", 0).unwrap();
                assert_stale_page(&mut model, &saved, RANGE_CHANGED);
                width_round_trip(&mut model, width);
                assert_stale_page(&mut model, &saved, RANGE_CHANGED);
                model.feed(0, b"\x1b[H\r\nZ\x1b[S\x1b[3J", 0).unwrap();
                assert_stale_page(&mut model, &saved, RANGE_EVICTED);
            }
        }
    }

    #[test]
    fn erasing_again_during_reflow_keeps_restored_ranges_changed_until_retirement() {
        for second_erase in ["\x1b[2;1H\x1b[K", "\x1b[2;1H\x1b[X", "\x1b[2;1H\x1b[P", "\x1b[H\x1b[J", "\x1b[H\x1b[K", ""] {
            for observe in [false, true] {
                let (mut model, saved) = saved_penultimate_byte(4, "ABCDX");
                assert_eq!((saved.start.offset, saved.end.offset), (3, 4));
                check_second_erase(&mut model, &[saved], second_erase, observe, b"\x1b[HABCDX");

                let (mut model, page) = capture_tail(4, b"\r\nX", 65536);
                let ranges = break_ranges(&model, page.earlier);
                model.feed(0, b"\x1b[HBCDEF", 0).unwrap();
                check_second_erase(&mut model, &ranges, second_erase, observe, b"\x1b[H\r\nX");
            }
        }
    }

    fn check_second_erase(model: &mut Model, ranges: &[HistoryRange], erase: &str, observe: bool, restore: &[u8]) {
        let check = |model: &mut Model, status| {
            for old in ranges { assert_stale_page(model, old, status); }
        };
        model.feed(0, b"\x1b[H\x1b[K\x1b[2;1H\x1b[K", 0).unwrap();
        model.resize(3, 5).unwrap();
        if !erase.is_empty() { model.feed(0, erase.as_bytes(), 0).unwrap(); }
        if observe { check(model, RANGE_CHANGED); }
        model.resize(4, 5).unwrap();
        if observe { check(model, RANGE_CHANGED); }
        model.feed(0, restore, 0).unwrap();
        check(model, RANGE_CHANGED);
        model.feed(0, b"\x1b[H\r\nZ\x1b[2S\x1b[3J", 0).unwrap();
        check(model, RANGE_EVICTED);
    }

    #[test]
    fn partially_erased_wrap_retires_the_break_with_the_remaining_prefix() {
        for keep in 1..=3 {
            for erase in ["K", "4X", "4P"] {
                let (mut model, page) = capture_tail(4, b"\r\nX", 65536);
                let saved = page.earlier;
                let ranges = break_ranges(&model, saved);
                model.feed(0, b"\x1b[HBCDEF", 0).unwrap();
                width_round_trip(&mut model, 8);
                let edit = format!("\x1b[1;{}H\x1b[{erase}\x1b[2;1H\x1b[K", keep + 1);
                model.feed(0, edit.as_bytes(), 0).unwrap();
                for old in ranges { assert_stale_page(&mut model, &old, RANGE_CHANGED); }
                width_round_trip(&mut model, 8);
                model.feed(0, b"\x1b[H\r\nZ\x1b[S\x1b[3J", 0).unwrap();
                for old in ranges { assert_stale_page(&mut model, &old, RANGE_EVICTED); }
            }
        }
    }

    #[test]
    fn erased_first_row_does_not_pass_its_break_to_the_next_line() {
        let (mut model, page) = capture_tail(4, b"\r\nX", 65536);
        let saved = page.earlier;
        model.feed(0, b"\x1b[HBCDEF\x1b[H\x1b[K\x1b[2;1H\x1b[K", 0).unwrap();
        width_round_trip(&mut model, 8);
        model.feed(0, b"\x1b[H\r\nZ\x1b[S\x1b[3J", 0).unwrap();
        assert_stale_page(&mut model, &saved, RANGE_EVICTED);
    }

    #[test]
    fn joined_head_and_zero_offset_break_retire_independently() {
        let (mut model, saved) = saved_tab_break("ABCD\r\n", 0);
        model.feed(0, b"\x1b[2;1HA", 0).unwrap();
        prepare(&mut model);
        let head = model.history_range(saved.start, HistoryPoint { offset: 1, ..saved.start }).unwrap();
        model.feed(0, b"\x1b[1;4HDE\x1b[2S\x1b[3J", 0).unwrap();
        prepare(&mut model);
        assert_eq!(model.verify_history_range(&head), Err(RANGE_EVICTED));
        assert_eq!(model.verify_history_range(&saved), Err(RANGE_CHANGED));
    }

    #[test]
    fn wide_overwrite_cannot_replace_a_saved_occurrence_during_reflow() {
        for (input, column, replacement, expected) in [
            ("ABCC", 2, "界", Err(RANGE_CHANGED)),
            ("AAAA", 2, "Ｂ", Err(RANGE_CHANGED)),
            ("ABCCC", 3, "界", Err(RANGE_CHANGED)),
            ("ABCC", 2, "Z", Ok(())),
        ] {
            let (mut model, saved) = saved_penultimate_byte(4, input);
            let mut out = [std::mem::MaybeUninit::uninit()];
            assert_eq!((saved.start.offset, saved.end.offset), (column, column + 1));
            model.feed(0, format!("\x1b[1;{column}H{replacement}").as_bytes(), 0).unwrap();
            for width in [8, 2, 4] {
                model.resize(width, 5).unwrap();
                prepare(&mut model);
                assert_eq!(model.verify_history_range(&saved), expected, "{input} {replacement} {width}");
                for limit in [1, 65536] {
                    let read = model.read_history_page(Some(&saved), None, limit, 384 * 1024, &mut out);
                    assert_eq!(read.map(|_| ()), expected);
                }
            }
        }
    }

    #[test]
    fn overwritten_cell_retires_with_the_covering_glyph() {
        for replacement in ["界", "🍀", "ZZ"] {
            for middle in [None, Some(8)] {
                let (mut model, saved) = saved_penultimate_byte(4, "ABCC");
                model.feed(0, format!("\x1b[2G{replacement}").as_bytes(), 0).unwrap();
                if let Some(width) = middle { model.resize(width, 5).unwrap(); }
                model.resize(3, 5).unwrap();
                prepare(&mut model);
                assert_eq!(model.verify_history_range(&saved), Err(RANGE_CHANGED));
                model.feed(0, b"\x1b[S\x1b[3J", 0).unwrap();
                prepare(&mut model);
                assert_eq!(model.verify_history_range(&saved), Err(RANGE_EVICTED), "{replacement} {middle:?}");
            }
        }
    }

    #[test]
    fn empty_unfinished_tail_reports_retired_prefix_on_read_and_reread() {
        for (head, units) in [("A", 1), ("界", 1), ("A\u{301}", 2)] {
            let mut model = Model::new(202, 5, 100, 1);
            model.feed(0, format!("\x1b[3g{head}\t").as_bytes(), 0).unwrap();
            let old = latest_fragment(&mut model, 65536);
            model.resize(2, 5).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&old), Err(RANGE_EVICTED));
            let mut saved = None;
            // Read, reread, then expand without receiving any new input.
            for expand in [false, false, true] {
                if expand {
                    model.resize(202, 5).unwrap();
                    prepare(&mut model);
                }
                let mut out = [std::mem::MaybeUninit::uninit()];
                let page = model.read_history_page(saved.as_ref(), None, 1, FRAGMENT_COST, &mut out).unwrap();
                assert_eq!((page.count, page.flags), (1, PAGE_HAS_RANGE));
                assert_eq!(page.range.start, page.range.end);
                assert_eq!(model.verify_history_range(&page.range), Ok(()));
                let fragment = unsafe { out[0].assume_init_ref() };
                assert_eq!((fragment.position.offset, fragment.cluster_offset, fragment.length), (units, 1, 0));
                assert_eq!(fragment.flags, FRAGMENT_PREFIX_MISSING | FRAGMENT_CONTINUES_BEFORE);
                saved = Some(page.range);
            }
        }
    }

    #[test]
    fn erased_prefix_preserves_distinct_format_occurrences_on_shrink() {
        let mut model = Model::new(4, 5, 100, 1);
        model.feed(0, "ABCDE\r\x1b[1J\u{feff}\u{feff}\u{feff}\u{feff}".as_bytes(), 0).unwrap();
        prepare(&mut model);
        let mut out = [std::mem::MaybeUninit::uninit()];
        let old = model.read_history_page(None, None, 6, 384 * 1024, &mut out).unwrap().earlier;
        assert_eq!((old.start.offset, old.end.offset), (4, 6));
        model.resize(2, 5).unwrap();
        prepare(&mut model);
        let resized = model.verify_history_range(&old);
        model.feed(0, "\x1b[H界界".as_bytes(), 0).unwrap();
        prepare(&mut model);
        assert_eq!((resized, model.verify_history_range(&old)), (Ok(()), Err(RANGE_CHANGED)));
    }

    #[test]
    fn unchanged_format_page_and_continuation_survive_a_narrower_erased_line() {
        let (mut model, page) = captured_page("ABCDE\r\x1b[1J\u{feff}\u{feff}".as_bytes(), 65536);
        let next = first_checkpoint(&model, 0xfeff);
        let mut out = [std::mem::MaybeUninit::uninit()];
        model.resize(3, 5).unwrap();
        prepare(&mut model);
        assert_eq!(model.verify_history_range(&page), Ok(()));
        let mut tail = model.capture_history_search(Some(&next), 1, 0, 100).unwrap();
        tail.scan(&[0xfeff], true, 1, 4096, 100, ordinal_equals).unwrap();
        assert_eq!(model.complete_history_search(&tail, 0, 100, &mut out).unwrap().count, 1);
        assert_eq!(unsafe { out[0].assume_init_ref() }.position.offset, 5);
    }

    #[test]
    fn fresh_search_context_includes_empty_soft_fragments() {
        let mut model = Model::new(8, 5, 100, 1);
        model.feed(0, b"\t\r\nX", 0).unwrap();
        model.resize(4, 5).unwrap();
        prepare(&mut model);
        let mut window = model.capture_history_search(None, 1, 2, 100).unwrap();
        let mut out = [std::mem::MaybeUninit::uninit()];
        window.scan(&[88], true, 1, 4096, 100, ordinal_equals).unwrap();
        assert_eq!(model.complete_history_search(&window, 2, 100, &mut out).unwrap().count, 1);
        let context = unsafe { out[0].assume_init_ref() }.context;
        assert_eq!(context.start, model.point_at(0, 0).unwrap());
        assert_eq!(context.proof.length, 2);
        assert_eq!(model.verify_history_range(&context), Ok(()));
    }

    #[test]
    fn retiring_tab_padding_does_not_advance_history_offsets() {
        for (prefix, units, clusters) in [("", 0, 0), ("A", 1, 1), ("界", 1, 1), ("A\u{301}", 2, 1)] {
            let mut model = Model::new(200, 5, 100, 1);
            model.feed(0, format!("{prefix}\x1b[3g\t\r\nX").as_bytes(), 0).unwrap();
            prepare(&mut model);
            let mut out = [std::mem::MaybeUninit::uninit()];
            let earlier = model.read_history_page(None, None, 65536, 384 * 1024, &mut out).unwrap().earlier;
            model.resize(2, 5).unwrap();
            prepare(&mut model);
            let first = model.history_row(0).unwrap();
            assert_eq!((first.logical.utf16, first.logical.stored), (units, clusters), "{prefix:?}");
            let expected = if units == 0 { Ok(()) } else { Err(RANGE_EVICTED) };
            assert_eq!(model.verify_history_range(&earlier), expected);
        }
    }

    #[test]
    fn adjacent_format_marks_keep_their_own_page_and_search_occurrence() {
        for erase in [false, true] {
            let (mut model, range) = captured_page("ABCD\u{feff}E\x1b[2;1H\x1b[K\u{feff}".as_bytes(), 65536);
            let next = first_checkpoint(&model, 0xfeff);
            assert_eq!(next.position.offset, 5);
            let expected = if erase {
                model.feed(0, "\x1b[2;1H\x1b[K\x1b[HA\u{301}".as_bytes(), 0).unwrap();
                Err(RANGE_CHANGED)
            } else { Ok(()) };
            for width in [4, 8, 4, 9] {
                model.resize(width, 5).unwrap();
                prepare(&mut model);
                assert_eq!(model.verify_history_range(&range), expected, "erase={erase}, width={width}");
                assert_eq!(model.capture_history_search(Some(&next), 1, 0, 100).map(|_| ()), expected);
            }
        }
    }

    #[test]
    fn format_mark_within_a_wide_cell_survives_reflow() {
        for column in [2, 3] {
            let (mut model, range) = captured_page(format!("界B\x1b[{column}G\u{feff}").as_bytes(), 4);
            assert_eq!(range.start.offset, 1);
            model.resize(8, 5).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&range), Ok(()));
        }
    }

    #[test]
    fn break_only_page_is_independent_of_tab_padding() {
        let mut model = Model::new(8, 5, 100, 1);
        model.feed(0, b"A\t\r\nB", 0).unwrap();
        model.resize(4, 5).unwrap();
        prepare(&mut model);
        let mut out = [std::mem::MaybeUninit::uninit()];
        let old = model.read_history_page(None, None, 65536, 384 * 1024, &mut out).unwrap().earlier;
        assert_eq!(old.start, old.end);
        assert_eq!(old.end_boundary, 1);
        for width in [5, 3, 8] {
            model.resize(width, 5).unwrap();
            prepare(&mut model);
            let page = model.read_history_page(Some(&old), None, 65536, 384 * 1024, &mut out).unwrap();
            assert_eq!(page.count, 1);
            assert_ne!(unsafe { out[0].assume_init_ref() }.flags & FRAGMENT_LINE_END, 0);
        }
    }

    #[test]
    fn staging_earlier_preserves_the_requested_page_at_capacity() {
        let mut model = Model::new(1024, 5, 100, 1);
        model.feed(0, &[b'A'; 1024], 0).unwrap();
        prepare(&mut model);
        let mut out = [std::mem::MaybeUninit::uninit()];
        let mut read = |requested, limit| model.read_history_page(requested, None, limit, 384 * 1024, &mut out).unwrap();
        let old = read(None, 1).range;
        for bytes in (3..=511).step_by(2) { read(None, bytes); }
        let result = read(Some(&old), 3);
        assert_eq!(model.verify_history_range(&result.range), Ok(()));
        assert_eq!(model.verify_history_range(&result.earlier), Ok(()));
        assert_eq!(read(Some(&old), 3).count, 1);
    }

    #[test]
    fn partial_observation_does_not_increase_terminal_reflow_budget() {
        let (mut model, _) = captured_page(b"ABCD", 4);
        let required = model.resize_required(8, 5);
        let old = latest_fragment(&mut model, 2);
        assert_eq!(model.resize_required(8, 5), required);
        model.feed(0, b"\x1b[?1049h", 0).unwrap();
        model.resize(8, 5).unwrap();
        model.feed(0, b"\x1b[?1049l", 0).unwrap();
        prepare(&mut model);
        assert_eq!(model.verify_history_range(&old), Ok(()));
    }

    #[test]
    fn identical_glyphs_do_not_replace_an_evicted_or_edited_occurrence() {
        for (input, limit, earlier) in [(b"ABCDIIIII".as_slice(), 65536, true),
            (b"ABCDII", 1, true), (b"ABCDII", 1, false)] {
            let (mut model, page) = captured_page(input, limit);
            let mut output = [std::mem::MaybeUninit::uninit()];
            let old = if earlier {
                model.read_history_page(None, None, limit, 384 * 1024, &mut output).unwrap().earlier
            } else { page };
            let expected = if earlier {
                model.feed(0, "\x1b[H界".as_bytes(), 0).unwrap();
                model.resize(5, 5).unwrap();
                model.feed(0, b"\x1b[S\x1b[3J", 0).unwrap();
                RANGE_EVICTED
            } else {
                model.feed(0, b"\x1b[2;2H\x1b[K\x1b[HA\xcc\x81", 0).unwrap();
                RANGE_CHANGED
            };
            let fresh = latest_fragment(&mut model, limit);
            assert_eq!(model.verify_history_range(&fresh), Ok(()));
            assert_eq!(model.verify_history_range(&old), Err(expected), "{input:?}");
            assert_eq!(model.read_history_page(Some(&old), None, limit, 384 * 1024, &mut output).err(), Some(expected));
        }
    }

    #[test]
    fn a_page_read_between_resize_preparation_and_application_survives() {
        let mut model = Model::new(4, 5, 100, 1);
        model.feed(0, b"ABCDE", 0).unwrap();
        prepare(&mut model);
        let plan = model.prepare_resize(8, 5).unwrap();
        let mut fragments = [std::mem::MaybeUninit::uninit()];
        let page = model.read_history_page(None, None, 65536, 384 * 1024, &mut fragments).unwrap().range;
        model.apply_resize(plan).unwrap();
        prepare(&mut model);
        assert_eq!(model.verify_history_range(&page), Ok(()));
    }

    #[test]
    fn recycled_partial_anchor_slots_report_expiry_even_if_content_matches() {
        let (mut model, page) = captured_page(b"ABCDE", 65536);
        for line in 1..=JOIN_LIMIT { model.history.record_join(100000 + line as i64); }
        let fresh = latest_fragment(&mut model, 65536);
        assert_eq!(model.verify_history_range(&page), Err(CURSOR_EXPIRED));
        assert_eq!(model.verify_history_range(&fresh), Ok(()));
    }

    #[test]
    fn format_anchor_follows_the_mark_across_a_wrap() {
        for glyph in ["E", "界", "🙂"] {
            for marks in ["\u{feff}", "\u{feff}\u{feff}"] {
                let prefix = if glyph == "E" { "ABCD" } else { "ABC" };
                let mut model = Model::new(4, 5, 100, 1);
                model.feed(0, format!("{prefix}{marks}{glyph}").as_bytes(), 0).unwrap();
                model.resize(8, 5).unwrap();
                let page = latest_fragment(&mut model, (marks.len() + glyph.len()) as u32);
                model.resize(4, 5).unwrap();
                prepare(&mut model);
                assert_eq!(model.verify_history_range(&page), Ok(()));
                model.feed(0, b"\x1b[S\x1b[3J", 0).unwrap();
                prepare(&mut model);
                assert_eq!(model.verify_history_range(&page), Err(RANGE_EVICTED));
            }
        }
    }

    #[test]
    fn continuation_and_inflight_search_follow_the_same_occurrence() {
        for (edit, expected) in [("A\u{301}", RANGE_CHANGED), ("界界\x1b[2;2HFFFF", RANGE_EVICTED)] {
            let (mut model, _) = captured_page(b"EBCDE", 65536);
            let checkpoint = first_checkpoint(&model, u16::from(b'E'));
            let mut output = [std::mem::MaybeUninit::uninit()];
            assert_eq!(checkpoint.position.offset, 4);
            let mut pending = model.capture_history_search(Some(&checkpoint), 1, 0, 100).unwrap();
            pending.scan(&[69], true, 1, 4096, 100, ordinal_equals).unwrap();
            model.feed(0, format!("\x1b[H{edit}").as_bytes(), 0).unwrap();
            if expected == RANGE_EVICTED { model.resize(5, 5).unwrap(); }
            model.feed(0, b"\x1b[S\x1b[3J", 0).unwrap();
            prepare(&mut model);
            assert_eq!(model.capture_history_search(Some(&checkpoint), 1, 0, 100).err(), Some(expected));
            assert_eq!(model.complete_history_search(&pending, 0, 100, &mut output).err(), Some(expected));
        }
    }

    #[test]
    fn intervening_page_with_same_start_preserves_both_retirement_decisions() {
        for (limit, edit, first_width, second_limit, width, scroll, old_status, other_status) in [
            (65536, "界", 5, 65536, 9, 1, RANGE_EVICTED, RANGE_CHANGED),
            (1, "E\u{301}", 4, 2, 3, 3, RANGE_CHANGED, RANGE_EVICTED),
        ] {
            let (mut model, old) = captured_page(b"ABCD\r\nEFGHIJ", limit);
            model.feed(0, format!("\x1b[2;1H{edit}").as_bytes(), 0).unwrap();
            if first_width != 4 { model.resize(first_width, 5).unwrap(); }
            let other = latest_fragment(&mut model, second_limit);
            assert_eq!(old.start, other.start);
            if first_width != 4 { model.resize(4, 5).unwrap(); }
            model.feed(0, b"\x1b[1;4HDE", 0).unwrap();
            model.resize(width, 5).unwrap();
            model.feed(0, format!("\x1b[{scroll}S\x1b[3J").as_bytes(), 0).unwrap();
            prepare(&mut model);
            for (range, status) in [(old, old_status), (other, other_status)] {
                assert_eq!(model.verify_history_range(&range), Err(status));
                assert_eq!(model.read_history_page(Some(&range), None, 65536, 384 * 1024,
                    &mut [std::mem::MaybeUninit::uninit()]).err(), Some(status));
            }
        }
    }

    #[test]
    fn ordinary_wrap_tracks_retirement_after_prefix_length_changes() {
        for (prefix, width, status) in [
            ("A\u{301}", 4, RANGE_CHANGED), ("\u{feff}A", 4, RANGE_CHANGED),
            ("界界\x1b[2;2HFFFF", 5, RANGE_EVICTED), ("界CD\x1b[2;2HFFFF", 5, RANGE_EVICTED),
        ] {
            let (mut model, old) = captured_page(b"ABCDE", 65536);
            model.feed(0, format!("\x1b[1;1H{prefix}").as_bytes(), 0).unwrap();
            if width != 4 { model.resize(width, 5).unwrap(); }
            model.feed(0, b"\x1b[S\x1b[3J", 0).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&old), Err(status), "{prefix:?}");
        }
    }

    #[test]
    fn joined_tail_page_tracks_the_requested_fragment_only() {
        for (edit, width, clear, expected) in [
            ("E\u{301}", 4, "\x1b[2S\x1b[3J", RANGE_CHANGED),
            ("\u{feff}E", 4, "\x1b[2S\x1b[3J", RANGE_CHANGED),
            ("\r\n", 8, "\x1b[2S\x1b[3J", RANGE_CHANGED),
            ("界界\x1b[3;2HFFFF", 5, "\x1b[2S\x1b[3J", RANGE_EVICTED),
            ("EFGH\x1b[3;2HFFFF", 5, "\x1b[2S\x1b[3J", RANGE_EVICTED),
        ] {
            let (mut model, page) = captured_page(b"ABCD\r\nEFGHI", 65536);
            let mut buffer = [std::mem::MaybeUninit::uninit()];
            let whole = model.history_range(model.point_at(1, 0).unwrap(), page.end).unwrap();
            assert_eq!((page.start.offset, page.end.offset), (4, 5));
            model.feed(0, format!("\x1b[1;4HDE\x1b[2;1H{edit}").as_bytes(), 0).unwrap();
            if width != 4 { model.resize(width, 5).unwrap(); }
            if width == 8 { model.resize(4, 5).unwrap(); }
            model.feed(0, clear.as_bytes(), 0).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&page), Err(expected), "{edit:?}");
            assert_eq!(model.read_history_page(Some(&page), None, 65536, 384 * 1024, &mut buffer).err(), Some(expected));
            assert_eq!(model.verify_history_range(&whole), Err(RANGE_EVICTED));
        }
    }

    #[test]
    fn joined_tail_page_tracks_retirement_without_a_clear() {
        for edit in ["F\u{301}", "\u{feff}F", "\r\n"] {
            for (count, expected) in [(395, RANGE_CHANGED), (399, RANGE_CHANGED), (403, RANGE_EVICTED)] {
                let (mut model, tail) = captured_page(b"ABCD\r\nEFGHI", 65536);
                model.feed(0, format!("\x1b[1;4HDE\x1b[2;2H{edit}\x1b[3;2H{}", "X".repeat(count)).as_bytes(), 0).unwrap();
                prepare(&mut model);
                assert_eq!(model.verify_history_range(&tail), Err(expected), "{count} {edit:?}");
            }
        }
    }

    #[test]
    fn joined_tail_page_preserves_a_start_inside_the_fragment() {
        let (mut model, tail) = captured_page(b"ABCD\r\nEFGHIJ", 1);
        assert_eq!((tail.start.offset, tail.end.offset), (5, 6));
        model.feed(0, b"\x1b[1;4HDE\x1b[2;1HE\xcc\x81", 0).unwrap();
        model.resize(3, 5).unwrap();
        model.feed(0, b"\x1b[3S\x1b[3J", 0).unwrap();
        prepare(&mut model);
        assert_eq!(model.history_row(0).unwrap().history_text(), &[b'J' as u16]);
        assert_eq!(model.verify_history_range(&tail), Err(RANGE_CHANGED));
    }

    #[test]
    fn joined_line_tracks_both_orders_across_reflow() {
        for (mut model, last) in joined_three_lines(8) {
            prepare(&mut model);
            let fresh = model.history_range(model.point_at(0, 0).unwrap(), model.point_at(2, 1).unwrap()).unwrap();
            for width in [4, 12, 3, 4] {
                model.resize(width, 8).unwrap();
                prepare(&mut model);
                assert_eq!(model.verify_history_range(&last), Err(RANGE_CHANGED));
                assert_eq!(model.verify_history_range(&fresh), Ok(()));
            }
        }
    }

    #[test]
    fn restored_break_after_empty_wraps_stays_changed() {
        for (body, row) in [("ABCDE", 2), ("ABCDEFGHI", 3)] {
            let mut model = Model::new(4, 5, 100, 1);
            model.feed(0, format!("{body}\x1b[1;2H\x1b[J\x1b[{row};1H\r\nZ").as_bytes(), 0).unwrap();
            prepare(&mut model);
            let from = model.point_at(0, 0).unwrap();
            let to = model.point_at(row, 1).unwrap();
            let whole = model.history_range(from, to).unwrap();
            let first = model.history_range(from, model.point_at(0, 1).unwrap()).unwrap();
            model.feed(0, b"\x1b[1;2HX\x1b[1;2H\x1b[K", 0).unwrap();
            prepare(&mut model);
            let fresh = model.history_range(from, to).unwrap();
            for width in [4, 8, 4] {
                model.resize(width, 5).unwrap();
                prepare(&mut model);
                assert_eq!(model.verify_history_range(&whole), Err(RANGE_CHANGED));
                assert_eq!(model.verify_history_range(&first), Err(RANGE_CHANGED));
                assert_eq!(model.verify_history_range(&fresh), Ok(()));
            }
        }
    }

    #[test]
    fn restoring_a_joined_line_does_not_revive_its_old_range() {
        let mut model = Model::new(4, 5, 100, 1);
        model.feed(0, b"ABCD\r\nE\r\nZ", 0).unwrap();
        prepare(&mut model);
        let line = |model: &Model, row| {
            model.history_range(model.point_at(row, 0).unwrap(), model.point_at(row, 1).unwrap()).unwrap()
        };
        let joined = line(&model, 1);
        let other = line(&model, 2);
        model.feed(0, b"\x1b[1;4HDE\x1b[H\r\nE", 0).unwrap();
        prepare(&mut model);
        assert_eq!(model.verify_history_range(&other), Ok(()));
        assert_eq!(model.verify_history_range(&joined), Err(RANGE_CHANGED));
    }

    #[test]
    fn join_evidence_is_reserved_only_when_history_is_observed() {
        let mut model = Model::new(4, 5, 100, 1);
        let initial = model.owned();
        for id in 1..=600 {
            model.history.record_join(id);
        }
        assert_eq!(model.owned(), initial);
        let required = model.history_required();
        prepare(&mut model);
        assert!(model.owned() <= required);
        assert_eq!(model.history_cache_bytes(), Model::history_cache_budget());
        let prepared = model.owned();
        for id in 1..=1200 {
            model.history.record_join(id);
        }
        assert_eq!(model.owned(), prepared);
        assert!(model.history.observations().borrow().head(1200).is_some());
        assert!(model.history.observations().borrow().head(3).is_none());
        model.history.record_join(1200);
        assert!(model.history.observations().borrow().head(1200).is_some());
    }

    #[test]
    fn a_joined_line_is_changed_until_its_content_retires() {
        let mut model = Model::new(4, 5, 100, 1);
        model.feed(0, b"ABCD\r\nE", 0).unwrap();
        prepare(&mut model);
        let start = model.point_at(0, 0).unwrap();
        let end = model.point_at(1, 1).unwrap();
        let whole = model.history_range(start, end).unwrap();
        let second = model.history_range(model.point_at(1, 0).unwrap(), end).unwrap();
        model.feed(0, b"\x1b[1;4HDE", 0).unwrap();
        prepare(&mut model);
        for old in [whole, second] {
            assert_eq!(model.verify_history_range(&old), Err(RANGE_CHANGED));
        }
        let fresh = model.history_range(start, model.point_at(1, 1).unwrap()).unwrap();
        for width in [8, 3, 4] {
            model.resize(width, 5).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&second), Err(RANGE_CHANGED));
            assert_eq!(model.verify_history_range(&fresh), Ok(()));
        }
        model.feed(0, b"\r\nZ\r\nZ\r\nZ\r\nZ\r\nZ", 0).unwrap();
        prepare(&mut model);
        assert_eq!(model.verify_history_range(&second), Err(RANGE_CHANGED));
        assert_eq!(model.verify_history_range(&fresh), Ok(()));
        model.feed(0, b"\x1b[3J", 0).unwrap();
        prepare(&mut model);
        assert_eq!(model.verify_history_range(&second), Err(RANGE_EVICTED));
        assert_eq!(model.verify_history_range(&whole), Err(RANGE_EVICTED));
    }

    #[test]
    fn reverting_a_line_insertion_only_invalidates_ranges_crossing_the_edit() {
        let mut model = Model::new(4, 5, 100, 1);
        model.feed(0, b"A\r\nE\r\n\r\n\r\nZ", 0).unwrap();
        prepare(&mut model);
        let range = |model: &Model, start, end| {
            model.history_range(model.point_at(start, 0).unwrap(), model.point_at(end, 1).unwrap()).unwrap()
        };
        let first = range(&model, 0, 0);
        let second = range(&model, 1, 1);
        let pair = range(&model, 0, 1);
        let whole = range(&model, 0, 4);
        model.feed(0, b"\x1b[1;3r\x1b[2;1H\x1b[LX\x1b[2;1H\x1b[M", 0).unwrap();
        prepare(&mut model);
        let fresh = range(&model, 0, 4);
        for width in [4, 8, 4] {
            model.resize(width, 5).unwrap();
            prepare(&mut model);
            for valid in [first, second, fresh] {
                assert_eq!(model.verify_history_range(&valid), Ok(()));
            }
            for old in [pair, whole] {
                assert_eq!(model.verify_history_range(&old), Err(RANGE_CHANGED));
            }
        }
    }

    #[test]
    fn edits_leave_evidence_after_restoring_the_original_text() {
        for (initial, edit, first_end, last_end, earlier_changed) in [
            ("A   E", "\x1b[1;4HX\x1b[1;4H\x1b[P", 4, 1, true),
            ("A\r\nE", "\x1b[1;2HX\x1b[1;2H\x1b[K", 1, 1, true),
            ("A\r\nE", "\x1b[1;3H\u{feff}\x1b[1;3H\x1b[X", 1, 1, true),
            ("A\r\nE", "\x1b[1;3H\u{754c}\x1b[1;3H\x1b[2P", 1, 1, true),
            ("ABCD\r\nE", "\x1b[1;4HDX\x1b[1;1H\r\nE", 4, 1, true),
            ("ABC\u{754c}", "\x1b[1;4HX\x1b[1;4H\x1b[X", 3, 1, false),
            ("ABCDE\x1b[1;2H\x1b[K", "\x1b[1;2H\u{feff}\x1b[1;2H\x1b[X", 4, 1, true),
        ] {
            let mut model = Model::new(4, 5, 100, 1);
            model.feed(0, b"A", 0).unwrap();
            prepare(&mut model);
            let prefix = model.history_range(model.point_at(0, 0).unwrap(), model.point_at(0, 1).unwrap()).unwrap();
            model.feed(0, &initial.as_bytes()[1..], 0).unwrap();
            prepare(&mut model);
            let start = model.point_at(0, 0).unwrap();
            let earlier = model.history_range(start, model.point_at(0, first_end).unwrap()).unwrap();
            let whole = model.history_range(start, model.point_at(1, last_end).unwrap()).unwrap();
            model.feed(0, edit.as_bytes(), 0).unwrap();
            prepare(&mut model);
            let expected = if earlier_changed { Err(RANGE_CHANGED) } else { Ok(()) };
            assert_eq!(model.verify_history_range(&prefix), Ok(()));
            assert_eq!(model.verify_history_range(&earlier), expected, "{initial:?}");
            assert_eq!(model.verify_history_range(&whole), Err(RANGE_CHANGED), "{initial:?}");
            let fresh = model.history_range(start, model.point_at(1, last_end).unwrap()).unwrap();
            model.resize(8, 5).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&fresh), Ok(()), "{initial:?}");
            assert_eq!(model.verify_history_range(&earlier), expected);
            assert_eq!(model.verify_history_range(&whole), Err(RANGE_CHANGED));
        }
    }

    #[test]
    fn reappearing_gap_keeps_the_old_prefix_invalid_across_reflow() {
        for (body, anchor, erase_width, erase, width, restore) in [
            ("ABCDEFGHI", "2;2HE", 4, "2;2H\x1b[K", 8, "1;6HE"),
            ("ABCDE", "2;1H\u{feff}", 4, "2;1H\x1b[K", 2, "3;1HE"),
            ("ABCDE", "2;1H\u{feff}", 4, "2;1H\x1b[K", 8, "1;2H\u{feff}\x1b[1;5H\u{feff}\x1b[1;2H\x1b[X"),
            ("ABCDEFGHI", "2;4H界", 4, "2;4H\x1b[J", 8, "1;8H界"),
            ("ABCDEFGHIJKLM", "4;2HE", 4, "4;2H\x1b[K", 7, "2;7HE"),
            ("ABCDEFGHI", "2;2HE", 8, "1;6H\x1b[K", 8, "1;6HE"),
        ] {
            let mut model = Model::new(4, 5, 100, 1);
            model.feed(0, format!("{body}\x1b[1;2H\x1b[J\x1b[{anchor}").as_bytes(), 0).unwrap();
            prepare(&mut model);
            let prefix = model.history_range(model.point_at(0, 0).unwrap(), model.point_at(0, 1).unwrap()).unwrap();
            let gap = model.history_range(model.point_at(0, 0).unwrap(), model.point_at(0, 4).unwrap()).unwrap();
            assert_eq!(model.verify_history_range(&gap), Ok(()));
            if erase_width != 4 {
                model.resize(erase_width, 5).unwrap();
                prepare(&mut model);
                assert_eq!(model.verify_history_range(&gap), Ok(()));
            }
            model.feed(0, format!("\x1b[{erase}").as_bytes(), 0).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&gap), Err(RANGE_CHANGED));
            if width != erase_width {
                model.resize(width, 5).unwrap();
                prepare(&mut model);
            }
            model.feed(0, format!("\x1b[{restore}").as_bytes(), 0).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&prefix), Ok(()));
            assert_eq!(model.verify_history_range(&gap), Err(RANGE_CHANGED));
            let restored = model.history_range(model.point_at(0, 0).unwrap(),
                model.point_at(4 / width, 4 % width).unwrap()).unwrap();
            assert_eq!(model.verify_history_range(&restored), Ok(()));
            model.resize(4, 5).unwrap();
            prepare(&mut model);
            assert_eq!(model.verify_history_range(&restored), Ok(()));
            assert_eq!(model.verify_history_range(&gap), Err(RANGE_CHANGED));
        }
    }

    #[test]
    fn retains_erased_wide_wrap_gap_with_a_write_after_reflow() {
        let mut model = Model::new(4, 5, 100, 1);
        model.feed(0, "ABC界  界XYZ1\x1b[2;1H\x1b[J".as_bytes(), 0).unwrap();
        model.resize(5, 5).unwrap();
        model.feed(0, b"\x1b[3;2HX", 0).unwrap();
        for width in [5, 11, 4] {
            model.resize(width, 5).unwrap();
            prepare(&mut model);
            let mut text = String::new();
            for row in &model.screen {
                text.push_str(&String::from_utf16(row.history_text()).unwrap());
            }
            assert_eq!(text, "ABC        X");
        }
    }

    #[test]
    fn erasing_the_visible_continuation_updates_the_archived_gap() {
        let mut model = Model::new(4, 2, 100, 1);
        model.feed(0, b"ABCDE\x1b[1;3H\x1b[K\x1b[S", 0).unwrap();
        for (edit, expected) in [(b"".as_slice(), "AB  "), (b"\r\x1b[K", "AB"), (b"X", "AB  ")] {
            model.feed(0, edit, 0).unwrap();
            prepare(&mut model);
            assert_eq!(String::from_utf16(model.history[0].history_text()).unwrap(), expected);
        }
    }

    #[test]
    fn history_reads_do_not_change_snapshot_offsets_after_erasing_and_rewriting() {
        let mut model = Model::new(4, 5, 100, 1);
        for (input, expected) in [
            (b"ABCDE\x1b[1;3H\x1b[K\x1b[2;1H\x1b[K".as_slice(), 2),
            (b"\x1b[2;1HX", 4),
        ] {
            model.feed(0, input, 0).unwrap();
            model.snapshot().unwrap();
            let before = model.view_rows[1].logical_offset;
            prepare(&mut model);
            model.snapshot().unwrap();
            assert_eq!((before, model.view_rows[1].logical_offset), (expected, expected));
        }
    }

    #[test]
    fn publication_rejects_mutation_after_index_preparation() {
        let mut model = Model::new(8, 6, 500, 1);
        model.feed(0, b"line", 0).unwrap();
        prepare(&mut model);
        let range = model.history_range(model.point_at(0, 0).unwrap(), model.point_at(0, 4).unwrap()).unwrap();
        model.feed(0, b"\rX", 0).unwrap();
        assert_eq!(model.verify_history_range(&range), Err(BUSY));
        model.prepare_history([31337, 65537], false).unwrap();
        assert_eq!(model.verify_history_range(&range), Err(RANGE_CHANGED));
    }

    #[test]
    fn changed_occurrence_reuses_its_boundary_row_for_retirement() {
        // Change the selected text or put its start inside a replacement grapheme.
        for edit in ["\x08X", "\re\u{301}"] {
            let mut model = Model::new(8, 1, 500, 1);
            model.feed(0, b"line", 0).unwrap();
            prepare(&mut model);
            let range = model.history_range(model.point_at(0, 1).unwrap(), model.point_at(0, 4).unwrap()).unwrap();
            model.feed(0, edit.as_bytes(), 0).unwrap();
            prepare(&mut model);
            ROW_READS.set(0);
            assert_eq!(model.verify_history_range(&range), Err(RANGE_CHANGED));
            assert_eq!(ROW_READS.get(), 1, "edit {edit:?}");
        }
    }

    #[test]
    fn initial_search_reuses_its_boundary_row_for_both_points_and_text() {
        let mut model = Model::new(8, 1, 500, 1);
        model.feed(0, b"Q", 0).unwrap();
        prepare(&mut model);
        ROW_READS.set(0);
        let window = model.capture_history_search(None, 1, 0, 100).unwrap();
        assert_eq!(window.parts[0].text, [b'Q' as u16]);
        assert_eq!(ROW_READS.get(), 1);
    }

    #[test]
    fn search_visits_each_grapheme_once_in_the_window_and_overlap() {
        let mut model = Model::new(4, 2, 2000, 1);
        let input = format!("{}e\u{301}🍀Z", "a".repeat(4 * 1024));
        model.feed(0, input.as_bytes(), 0).unwrap();
        prepare(&mut model);
        SPAN_VISITS.set(0);
        let window = model.capture_history_search(None, 4, 0, 20).unwrap();
        let part = &window.parts[0];
        // A time-limited window can end before the row cap.
        let at_row_limit = part.owned == 4 * 1024;
        let lookahead = if at_row_limit { "e\u{301}🍀" } else { "aaa" };
        assert!(part.owned > 0 && part.owned <= 4 * 1024);
        assert!(part.text[part.owned..].iter().copied().eq(lookahead.encode_utf16()));
        assert_eq!(SPAN_VISITS.get(), part.owned + if at_row_limit { 2 } else { 3 });
    }

    #[test]
    fn editing_the_overlap_of_a_byte_limited_search_invalidates_its_match() {
        let mut model = Model::new(600, 2, 100, 1);
        // 257 clusters of 1,020 UTF-8 bytes and three ASCII bytes leave one byte for B.
        let cluster = format!("x{}\u{20dd}", "\u{e0100}".repeat(254));
        let prefix = format!("{cluster}\x1b[256bxxx");
        let needle = "Be\u{301}🍀";
        let query: Vec<_> = needle.encode_utf16().collect();
        model.feed(0, format!("{prefix}{needle}Z").as_bytes(), 0).unwrap();
        prepare(&mut model);
        let mut window = model.capture_history_search(None, query.len(), 0, 20).unwrap();
        window.scan(&query, true, 2, 4096, 20, ordinal_equals).unwrap();
        let mut results = [const { std::mem::MaybeUninit::uninit() }; 2];
        let page = model.complete_history_search(&window, 0, 100, &mut results).unwrap();
        assert_eq!(page.count, 1);
        let at = 257 * 510 + 3;
        assert_eq!(unsafe { results[0].assume_init_ref() }.position.offset, at);
        assert_eq!(page.scanned.end.offset, at + 1);
        assert_eq!(page.covered.end.offset, at + 5);
        assert_ne!(page.flags & SEARCH_HAS_NEXT, 0);
        let mut next = model.capture_history_search(Some(&page.next), query.len(), 0, 20).unwrap();
        next.scan(&query, true, 2, 4096, 20, ordinal_equals).unwrap();
        assert_eq!(model.complete_history_search(&next, 0, 100, &mut results).unwrap().count, 0);
        model.feed(0, b"\x1b[262GZ", 0).unwrap();
        prepare(&mut model);
        assert_eq!(model.verify_history_range(&page.scanned), Ok(()));
        assert_eq!(model.verify_history_range(&page.covered), Err(RANGE_CHANGED));
        assert!(matches!(model.complete_history_search(&window, 0, 100, &mut results), Err(RANGE_CHANGED)));
    }

    #[test]
    fn partial_search_reuses_the_last_scanned_row_for_coverage() {
        let mut model = Model::new(8, 1, 2_000, 1);
        model.feed(0, &b"Q\r\n".repeat(1_030), 0).unwrap();
        prepare(&mut model);
        ROW_READS.set(0);
        let window = model.capture_history_search(None, 1, 0, 100).unwrap();
        let last = window.parts.last().unwrap();
        let covered = window.covered.unwrap().end;
        assert_eq!((covered.line, covered.offset), (last.start.line, 1));
        // The deadline can shorten the window. Beyond the scanned rows only
        // the search end and the next row for progress need to be fetched.
        assert!(ROW_READS.get() <= window.parts.len() + 2,
            "{} reads for {} rows", ROW_READS.get(), window.parts.len());
    }

    #[test]
    fn latest_page_reuses_the_row_found_during_tail_selection() {
        let mut model = Model::new(8, 1, 500, 1);
        model.feed(0, b"line", 0).unwrap();
        prepare(&mut model);
        let mut buffer = [std::mem::MaybeUninit::uninit(); 1];
        ROW_READS.set(0);
        let page = model.read_history_page(None, None, 256, 384 * 1024, &mut buffer).unwrap();
        assert_eq!(page.count, 1);
        assert_eq!(ROW_READS.get(), 1);
    }

    #[test]
    fn publication_reuses_boundary_rows_for_every_occurrence_of_a_range() {
        let mut model = Model::new(8, 6, 500, 1);
        model.feed(0, b"line\r\nmiddle\r\nend", 0).unwrap();
        prepare(&mut model);
        let cancel = std::sync::atomic::AtomicU32::new(0);
        for last in [0, 2] {
            let start = model.point_at(0, 0).unwrap();
            let end = model.point_at(last, 3).unwrap();
            let range = model.history_range(start, end).unwrap();
            for count in [1, MAX_DEPENDENCIES] {
                ROW_READS.set(0);
                let lookups = tc_history_endpoint_lookups();
                model.verify_history_ranges(&[range; MAX_DEPENDENCIES][..count], 100, &cancel).unwrap();
                assert_eq!(tc_history_endpoint_lookups() - lookups, 2);
                // Only the middle row of the three-line range needs a read per proof.
                let limit = if last == 0 { 1 } else { 2 + count };
                assert!(ROW_READS.get() <= limit, "last {last}, count {count}: {} reads", ROW_READS.get());
            }
        }
    }

    #[test]
    #[ignore = "isolated measurement; run explicitly with --test-threads=1 --nocapture"]
    fn publication_reuses_storage_for_distinct_and_repeated_endpoints() {
        let mut model = Model::new(8, 6, 500, 1);
        model.feed(0, &b"line\r\n".repeat(210), 0).unwrap();
        prepare(&mut model);
        let mut ranges: Vec<_> = (0..203).map(|row| {
            model.history_range(model.point_at(row, 0).unwrap(), model.point_at(row, 4).unwrap()).unwrap()
        }).collect();
        let cancelled = std::sync::atomic::AtomicU32::new(0);
        for repeated in [false, true] {
            if repeated { let first = ranges[0]; ranges.fill(first); }
            for count in [1, 16, 100, 203] {
                let before = tc_history_endpoint_lookups();
                let bytes = crate::model::recording_work::measure("publication", || {
                    model.verify_history_ranges(&ranges[..count], 100, &cancelled).unwrap();
                });
                assert_eq!(bytes, 0);
                assert_eq!(tc_history_endpoint_lookups() - before, if repeated { 2 } else { count as u64 * 2 });
            }
        }
    }

    #[test]
    fn restoring_visible_edits_does_not_visit_unrelated_revised_history() {
        let run = |pages: usize| {
            let mut model = Model::new(80, 24, 2_000, 1);
            model.terminal_threshold = 0;
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
            assert_eq!(model.terminal_log.bytes, utf16le("A"));
            visits
        };
        let short = run(0);
        let long = run(64);
        assert!(long <= short + 64, "short: {short} row visits, long: {long}");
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
        for height in [1, 24] {
            let model = Model::new(2, height, 1_000, 1);
            // VecDeque capacity need not be rounded to a power of two.
            // Charge one extra slot per ring, plus the two spare rows.
            assert!(model.screen.capacity() >= height);
            assert!(model.history.capacity() >= 1_000);
            let rows = model.screen.capacity() + model.history.capacity() + 2 + 2;
            let owned = size_of::<Model>() + rows * size_of::<Row>()
                + model.replies.capacity() + model.cluster.capacity() * size_of::<u32>()
                + model.screen[0].bytes();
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
        model.begin_part(1, 1).unwrap();
        model.feed(0, &input, 1).unwrap();
        assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(&input).unwrap()));
        for height in [126, 3, 126] {
            let required = model.resize_required(4, height);
            model.set_limit(required).unwrap();
            model.resize(4, height).unwrap();
            assert_eq!(model.screen_rows, height);
            assert!(model.quota_bytes() <= required);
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
            assert!(model.end_part(1, 1, false).unwrap());
            assert_eq!(model.terminal_log.bytes, expected);
        }
    }

    #[test]
    fn partial_scroll_does_not_revisit_the_archived_prefix_of_a_split() {
        let visit_count = |rows: usize, edit_prefix: bool, batched: bool, replacement: &[u8], margins: &[u8], fills_gap: bool| {
            let mut model = Model::new(4, 24, rows + 240, 1);
            model.terminal_threshold = 0;
            model.begin_part(1, 1).unwrap();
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
            if recording { model.begin_part(1, 1).unwrap(); }
            let flags = if recording { 1 } else { 0 };
            model.feed(0, b"\x1b[3;1H", flags).unwrap();
            let body = vec![b'K'; 4 * 480];
            model.feed(0, &body, flags).unwrap();
            model.feed(0, b"\x1b[1;2r", flags).unwrap();
            model.history.row_visits.set(0);
            model.feed(0, &b"\x1b[T".repeat(4096), flags).unwrap();
            assert!(model.terminal_log.bytes.is_empty());
            assert_eq!(model.history.row_visits.get(), 0);
            model.feed(0, &b"\x1b[HX\x1b[2T".repeat(256), flags).unwrap();
            assert_eq!(model.history.row_visits.get(), 0);
            assert_eq!(row_text(&mut model, 2), "KKKK");
            if recording {
                let expected = format!("X\r\n{}{}", "K".repeat(body.len()), "\r\nX".repeat(255));
                assert_eq!(model.terminal_log.bytes, utf16le(&expected));
                assert!(model.end_part(1, 1, false).unwrap());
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
            model.begin_part(1, 1).unwrap();
            model.feed(0, b"\x1b[483;1HK\x1b[481;482r", 1).unwrap();
            if submitted {
                model.feed(0, b"\n", 1).unwrap();
                assert_eq!(model.terminal_log.bytes, utf16le("K\n"));
            }
            model.history.row_visits.set(0);
            model.feed(0, &b"\x1b[481;1HX\x1b[2T".repeat(512), 1).unwrap();
            assert_eq!(model.history.row_visits.get(), 0);
            let first = if submitted { "X" } else { "X\r\nK" };
            let expected = format!("{first}{}", "\r\nX".repeat(511));
            assert_eq!(model.terminal_log.bytes, utf16le(&expected));
            assert_eq!(row_text(&mut model, 482), "K");
            assert!(model.end_part(1, 1, false).unwrap());
            assert!(model.terminal_log.bytes.is_empty());
        }
    }

    #[test]
    fn scrolling_past_inserted_rows_has_bounded_history_visits() {
        let visits = |height: usize, control: &[u8]| {
            let mut model = Model::new(4, height, height + 100, 1);
            model.terminal_threshold = 0;
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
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
            model.begin_part(1, 1).unwrap();
            model.feed(0, b"AAAABBBBCCCCDDDD\r\n", 1).unwrap();
            let gaps = if insert { format!("\x1b[7;1H\x1b[{}L", height - 12) } else { String::new() };
            let count = if batch { height - 12 } else { 1 };
            model.feed(0, format!("\x1b[H+\x1b[3;1H\x1b[L\x1b[HA\x1b[5;1H\x1b[{count}L{after}\x1b[1;3H!\x1b[2;1HYYYY{gaps}\x1b[{height};1HR\x1b[2;3r").as_bytes(), 1).unwrap();
            model.history.row_visits.set(0);
            model.feed(0, b"\x1b[T\x1b[T", 1).unwrap();
            let count = model.history.row_visits.get();
            let first = if after.ends_with("\n") { "!" } else { "A!" };
            assert_eq!(model.terminal_log.bytes, utf16le(&format!("{first}\r\nYYYY\r\nR")));
            assert_eq!(row_text(&mut model, 0), "AA!A");
            assert_eq!(row_text(&mut model, height - 1), "R");
            assert!(model.end_part(1, 1, false).unwrap());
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
            model.begin_part(1, 1).unwrap();
            let source = format!("{}{}{}{}", "界".repeat(width / 2), "B".repeat(width), "C".repeat(width), "D".repeat(width));
            model.feed(0, format!("{source}\r\n").as_bytes(), 1).unwrap();
            let setup = format!("\x1b[H{}\x1b[4;1H\x1b[L\x1b[H{}", "語".repeat(width / 2), "界".repeat(width / 2 - 1));
            model.feed(0, setup.as_bytes(), 1).unwrap();
            let column = |i: usize| width - 1 - i * 2 * stride;
            let change = |from, to| format!("\x1b[1;{}H語\x1b[1;{}H界", column(to), column(from));
            model.feed(0, change(0, 2).as_bytes(), 1).unwrap();
            let cycle: String = (0..3).rev().map(|i| change(i, (i + 2) % 3)).collect();
            model.feed(0, cycle.as_bytes(), 1).unwrap();
            model.history.row_visits.set(0);
            model.feed(0, cycle.repeat(128).as_bytes(), 1).unwrap();
            let count = model.history.row_visits.get();
            assert!(model.terminal_log.bytes.is_empty());
            assert!(model.end_part(1, 1, false).unwrap());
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
            model.begin_part(1, 1).unwrap();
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
            model.history.row_visits.set(0);
            model.feed(0, cycle.repeat(128).as_bytes(), 1).unwrap();
            let cost = model.history.row_visits.get();
            assert!(model.terminal_log.bytes.is_empty());
            assert!(model.end_part(1, 1, false).unwrap());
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
            model.begin_part(1, 1).unwrap();
            let at = |row, col| format!("\x1b[{};{col}H", gap + row);
            let original = b"AAAABBBBCCCCDDDD\r\n";
            model.feed(0, &[at(1usize, 1).as_bytes(), original].concat(), 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(std::str::from_utf8(original).unwrap()));
            let setup = format!("{}+{}\x1b[2L{}B{}!{}ZZZZ{}x{}x\x1b[{};{}r",
                at(2, 2), at(3, 1), at(2, 2), at(1, 2), at(2, 1), at(3, 1), at(4, 1), gap + 2, gap + 4);
            model.feed(0, setup.as_bytes(), 1).unwrap();
            model.history.row_visits.set(0);
            model.feed(0, format!("{}X\x1b[2T", at(3, 1)).repeat(64).as_bytes(), 1).unwrap();
            let count = model.history.row_visits.get();
            assert_eq!(row_text(&mut model, gap), "A!AA");
            assert!(model.end_part(1, 1, false).unwrap());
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
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
            assert!(model.terminal_log.bytes.is_empty());
            assert_eq!(row_text(&mut model, 0), "PPPP");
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
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
            assert!(model.terminal_log.bytes.is_empty());
            assert_eq!(row_text(&mut model, 0).len(), 4);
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
            model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
        assert!(model.end_part(1, 1, false).unwrap());
        assert_eq!(model.terminal_log.bytes, utf16le(&"+".repeat(33)));
        assert_eq!(row_text(&mut model, 0), "+".repeat(33) + &"A".repeat(47));
    }

    #[test]
    fn a_height_resize_reserves_distinct_revised_history_rows() {
        let rows = 499;
        let mut model = Model::new(4, rows + 3, 2 * rows, 1);
        model.terminal_threshold = 0;
        model.begin_part(1, 1).unwrap();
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
        let cutoff = model.part_end_required(1, 1).unwrap().unwrap();
        model.set_limit(cutoff).unwrap();
        assert!(model.end_part(1, 1, false).unwrap());
        assert_eq!(model.terminal_log.bytes, utf16le(&vec!["B"; rows].join("\r\n")));
    }

    #[test]
    fn height_resize_moves_an_edited_row_at_the_advertised_limit_after_scrolling() {
        let owners = 498;
        let height = owners + 5;
        let mut model = Model::new(4, height, height + 100, 1);
        model.terminal_threshold = 0;
        model.begin_part(1, 1).unwrap();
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
        assert!(model.end_part(1, 1, false).unwrap());
        let restored: String = runs[2..].iter().map(|run| char::from(run[0])).collect();
        assert_eq!(model.terminal_log.bytes, utf16le(&format!("\r\nA\r\n{restored}")));
    }

    #[test]
    fn restoring_a_visible_edit_skips_unrelated_inherited_history() {
        let measure = |groups: usize| {
            let mut model = Model::new(4, 24, groups * 5 + 100, 1);
            model.terminal_threshold = 0;
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
            assert_eq!(model.terminal_log.bytes, utf16le("A"));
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
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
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
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
            assert_eq!(model.terminal_log.bytes, utf16le("YAA"));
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
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
            assert_eq!(model.terminal_log.bytes, utf16le("Y       AA"));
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
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
            assert_eq!(model.terminal_log.bytes, utf16le("YAA"));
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
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
            assert_eq!(model.terminal_log.bytes, utf16le("XX\r\nY"));
            visits
        };
        let short = measure(128);
        let long = measure(32_768);
        assert!(long <= short + 128, "short history: {short} visits, long history: {long} visits");
    }

    #[test]
    fn shrinking_height_reserves_the_archived_revision_positions() {
        for formats in [1, 2, 3] {
            for edits in [0, 1, 2, 3, 4, 15, 16] {
                let mut model = Model::new(80, 24, 1000, 1);
                let flags = formats & Model::RECORD_TERMINAL;
                model.begin_part(formats, 1).unwrap();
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
                assert!(model.quota_bytes() <= required, "{formats}, {edits}: {} > {required}", model.quota_bytes());
                assert_eq!(model.history.len(), 16);
                if flags != 0 { assert_eq!(model.history.terminal_pending().0, edits as u64); }
                assert_eq!(model.screen_rows, 8);
            }
        }
    }

    #[test]
    fn shrinking_height_with_recording_off_stays_within_the_resize_charge() {
        let mut model = Model::new(80, 24, 1000, 1);
        model.feed(0, &b"A\r\n".repeat(23), 0).unwrap();
        let required = model.resize_required(80, 8);
        model.set_limit(required).unwrap();
        model.resize(80, 8).unwrap();
        assert!(model.owned() <= required, "{} > {required}", model.owned());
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
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
            assert_eq!(model.terminal_log.bytes, utf16le("X\r\nA"));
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
                model.begin_part(1, 1).unwrap();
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
                assert!(model.end_part(1, 1, false).unwrap());
                assert_eq!(model.terminal_log.bytes, utf16le("!"));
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
        model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
                model.begin_part(1, 1).unwrap();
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
                model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
            model.begin_part(1, 1).unwrap();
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
            let cutoff = model.part_end_required(1, 1).unwrap().unwrap();
            model.set_limit(cutoff).unwrap();
            assert!(model.end_part(1, 1, false).unwrap());
            assert_eq!(model.terminal_log.bytes, utf16le(&("X".repeat(256 - outside) + "\r\nABC")));
        }
    }

    #[test]
    fn independent_wrap_reserves_retirement_of_an_earlier_edited_line() {
        let mut model = Model::new(2, 40, 128, 1);
        model.terminal_threshold = 0;
        model.begin_part(1, 1).unwrap();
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
        let cutoff = model.part_end_required(1, 1).unwrap().unwrap();
        model.set_limit(cutoff).unwrap();
        assert!(model.end_part(1, 1, false).unwrap());
        assert_eq!(model.terminal_log.bytes, utf16le("Z\r\nABC"));
    }

    #[test]
    fn two_short_lines_fit_a_fixed_limit_in_either_receive_grouping() {
        for batches in [vec![b"A\r\nB\r\n".as_slice()], vec![b"A\r\n".as_slice(), b"B\r\n".as_slice()]] {
            let mut model = Model::new(80, 40, 2500, 1);
            model.terminal_threshold = 0;
            model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
            model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
        assert!(model.end_part(1, 1, false).unwrap());
        let remaining: Vec<_> = "\r\nZ\r\nABCDE".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(model.terminal_log.bytes, remaining);
    }

    #[test]
    fn consecutive_screen_line_revisions_fit_the_same_limit_in_either_grouping() {
        for packets in [vec![b"B\r\nZ\r\n".as_slice()], vec![b"B\r\n".as_slice(), b"Z\r\n".as_slice()]] {
            let mut model = Model::new(80, 40, 2500, 1);
            model.terminal_threshold = 0;
            model.begin_part(1, 1).unwrap();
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
            model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
            assert!(model.projected_cursor.is_some());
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
            assert!(model.projected_cursor.is_some());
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
                assert!(model.projected_cursor.is_some());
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
                model.begin_part(1, 1).unwrap();
                feed_large_recording_setup(&mut model, &vec![b'X'; (retained - 10) * 80]);
                model.feed(0, b"\r\n", 1).unwrap();
                model.feed(0, &lines, 1).unwrap();
                model.feed(0, save, 1).unwrap();
                model.resize(columns, rows).unwrap();
                // Reserve the positioned-range cache in every admission copy.
                let row_capacity = (retained + 1).next_power_of_two() + 64 + 4;
                let cache_charge = 5 * row_capacity * 8;
                let limit = 80_200_000 + cache_charge as u64;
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
                    model.begin_part(1, 1).unwrap();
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
                assert!(model.projected_cursor.is_some());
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
                assert!(model.projected_cursor.is_some());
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
            model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
        assert!(model.end_part(1, 1, false).unwrap());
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
                model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
        assert!(model.end_part(1, 1, false).unwrap());
        assert!(model.terminal_log.bytes.is_empty());
    }

    #[test]
    fn retirement_does_not_walk_a_line_before_a_separate_revision() {
        let mut model = Model::new(2, 40, 100_000, 1);
        model.terminal_threshold = 0;
        model.begin_part(1, 1).unwrap();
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
        assert!(model.end_part(1, 1, false).unwrap());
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
                model.begin_part(1, 1).unwrap();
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
                assert!(model.end_part(1, 1, false).unwrap());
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
                model.begin_part(1, 1).unwrap();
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
            model.begin_part(1, 1).unwrap();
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
            model.begin_part(1, 1).unwrap();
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
            model.begin_part(1, 1).unwrap();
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
            model.begin_part(1, 1).unwrap();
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
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
            let expected = format!("{}a!", std::str::from_utf8(prefix).unwrap().repeat(14));
            assert_eq!(model.terminal_log.bytes, utf16le(&expected));
        }
    }

    #[test]
    fn tab_separated_lines_do_not_reinspect_a_separate_finalized_line() {
        let mut model = Model::new(40, 40, 5_000, 1);
        model.terminal_threshold = 0;
        model.begin_part(1, 1).unwrap();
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
            model.begin_part(1, 1).unwrap();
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
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
            assert!(model.terminal_log.bytes.is_empty());
        }
    }

    #[test]
    fn partial_scroll_does_not_keep_reading_archived_fragments() {
        let mut model = Model::new(80, 40, 2650, 1);
        model.terminal_threshold = 0;
        model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
            model.begin_part(1, 1).unwrap();
            feed_large_recording_setup(&mut model, &vec![b'P'; prefix]);
            model.feed(0, b"\r\n", 1).unwrap();
            if resumed {
                assert!(model.end_part(1, 1, false).unwrap());
                model.begin_part(1, 3).unwrap();
            }
            model.history.row_visits.set(0);
            model.feed(0, input.as_bytes(), 1).unwrap();
            assert_eq!(model.terminal_log.bytes, utf16le(&expected));
            assert!(model.history.row_visits.get() <= 51_000, "read {} rows while scrolling", model.history.row_visits.get());
        }
    }

    #[test]
    fn repeated_line_deletion_only_inspects_the_archived_recording_line_once() {
        for redraw in ["", "X\x1b[HP"] {
            let mut model = Model::new(4, 200, 50_000, 1);
            model.terminal_threshold = 0;
            model.begin_part(1, 1).unwrap();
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
        }
    }

    #[test]
    fn deleting_a_neighbor_after_lf_does_not_repeat_the_archived_prefix() {
        for submitted_prefix in [false, true] {
            let mut model = Model::new(4, 10, 50_000, 1);
            model.terminal_threshold = 0;
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
            assert_eq!(model.terminal_log.bytes, utf16le("P"));
        }
    }

    #[test]
    fn partial_scroll_reuses_submitted_archive_prefix_for_pending_suffix() {
        for (appended, erase_screen) in [(384, false), (404, false), (404, true)] {
            let mut model = Model::new(4, 100, 50_000, 1);
            model.terminal_threshold = 0;
            model.begin_part(1, 1).unwrap();
            let mut prefix = feed_large_recording_setup(&mut model, &vec![b'P'; 199_616]);
            assert!(model.end_part(1, 1, false).unwrap());
            prefix.extend_from_slice(&model.terminal_log.bytes);
            assert_eq!(prefix, utf16le(&"P".repeat(199_616)));
            model.begin_part(1, 3).unwrap();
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
            assert!(model.end_part(1, 3, false).unwrap());
            let remaining = if erase_screen { 4 } else { 0 };
            assert_eq!(model.terminal_log.bytes, utf16le(&"X".repeat(remaining)));
        }
    }

    #[test]
    fn retiring_a_submitted_blank_prefix_reuses_its_continuation() {
        for scroll in [Some(b"\x1b[99S".to_vec()), Some(b"\x1b[?25l\x1b[S\x1b[?25h".repeat(99)), None] {
            let mut model = Model::new(1024, 100, 50_000, 1);
            model.terminal_threshold = 0;
            model.begin_part(1, 1).unwrap();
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
        model.begin_part(1, 1).unwrap();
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
        model.feed(0, &b"\rA".repeat(129), 1).unwrap();
        model.feed(0, format!("\x1b[1;{width}H\x1b[X").as_bytes(), 1).unwrap();
        model.history.row_visits.set(0);
        model.feed(0, &b"\x1b[X".repeat(128), 1).unwrap();
        model.feed(0, format!("\x1b[41m\x1b[1;{}H\x1b[2X\x1b[1;{width}H", width - 1).as_bytes(), 1).unwrap();
        for operation in [b"\x1b[P", b"\x1b[@"] {
            model.history.row_visits.set(0);
            model.feed(0, &operation.repeat(128), 1).unwrap();
            for column in [width - 1, width] {
                model.feed(0, format!("\x1b[1;{column}H").as_bytes(), 1).unwrap();
                let two = [b"\x1b[42m".as_slice(), operation, b"\x1b[41m", operation].concat();
                model.history.row_visits.set(0);
                model.feed(0, &two.repeat(64), 1).unwrap();
            }
        }
        let swap = format!("\x1b[1;{width}HB\x1b[1;{left}HA\x1b[1;{left}HB\x1b[1;{width}HA", left = width - 1);
        model.history.row_visits.set(0);
        model.feed(0, swap.repeat(128).as_bytes(), 1).unwrap();
        for (span, stride) in [(3, 1), (4, 1), (7, 1), (3, (width - 1) / 2)] {
            let mut rotate = String::new();
            for i in (0..span).rev() {
                let from = width - i * stride;
                let to = width - ((i + span - 1) % span) * stride;
                rotate.push_str(&format!("\x1b[1;{to}HB\x1b[1;{from}HA"));
            }
            model.feed(0, rotate.as_bytes(), 1).unwrap();
            model.history.row_visits.set(0);
            model.feed(0, rotate.repeat(128).as_bytes(), 1).unwrap();
            model.feed(0, format!("\x1b[1;{width}HB\x1b[1;{}HA", width - (span - 1) * stride).as_bytes(), 1).unwrap();
        }
        model.feed(0, format!("\x1b[1;{}H\x1b[2X", width - 1).as_bytes(), 1).unwrap();
        let toggle = format!("\x1b[1;{width}HA\x1b[1;{width}H\x1b[P");
        model.history.row_visits.set(0);
        model.feed(0, toggle.repeat(128).as_bytes(), 1).unwrap();
        assert!(model.terminal_log.bytes.is_empty());
        let row = "A".repeat(width - 2);
        assert_eq!(row_text(&mut model, 0), format!("{row}  "));
        assert!(model.end_part(1, 1, false).unwrap());
        assert_eq!(model.terminal_log.bytes, utf16le(&row));
    }

    #[test]
    fn repainting_written_rows_makes_even_restored_cells_unwritten() {
        let mut model = Model::new(512, 40, 100, 1);
        model.terminal_threshold = 0;
        model.begin_part(1, 1).unwrap();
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
        assert!(model.end_part(1, 1, false).unwrap());
        assert!(model.terminal_log.bytes.is_empty());
    }

    #[test]
    fn retiring_a_revision_and_an_unchanged_continuation_reads_only_the_prefix() {
        let mut model = Model::new(2, 40, 100_000, 1);
        model.terminal_threshold = 0;
        model.begin_part(1, 1).unwrap();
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
    fn split_controls_keep_kana_redraw_work_bounded_across_receives() {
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
            model.use_legacy_decoder(crate::encoding::LegacyEncoding::select(932).unwrap(), true);
            model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
            // Both restores return to the default save at home. The mark
            // then replaces the kana instead of extending it in place.
            let restored_home = matches!(final_byte, b'u') || (prefix == b"\x1b[?1049" && final_byte == b'l');
            let cell = if restored_home { "ﾞ" } else { "ｶﾞ" };
            let expected = format!("{}a!", cell.repeat(4));
            assert_eq!(model.terminal_log.bytes, utf16le(&expected), "escape {prefix:?} {final_byte:02x}");
        }
    }

    fn partial_recording_scroll_fixture() -> Model {
        let mut model = Model::new(2, 40, 256, 1);
        model.terminal_threshold = 0;
        model.begin_part(1, 1).unwrap();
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
            assert!(model.end_part(1, 1, false).unwrap());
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
            assert!(model.end_part(1, 1, false).unwrap());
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
            model.begin_part(1, 1).unwrap();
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
            let limit = model.part_end_required(1, 1).unwrap().unwrap();
            model.set_limit(limit).unwrap();
            assert!(model.end_part(1, 1, false).unwrap());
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
            model.begin_part(1, 1).unwrap();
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
            model.begin_part(1, 1).unwrap();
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
        pending.begin_part(1, 1).unwrap();
        pending.feed(0, &vec![b'Y'; 80], 1).unwrap();
        let input = b"\x1b[S";
        let limit = pending.preflight(0, 0, input, 1).unwrap();
        pending.set_limit(limit).unwrap();
        pending.admit(0, 0, input, 1).unwrap();
        pending.feed(0, input, 1).unwrap();
        assert_eq!(pending.terminal_log.bytes, [b'Y', 0].repeat(80));
    }

    #[test]
    fn combining_into_an_archived_row_keeps_the_indexed_prefix() {
        let mut model = Model::new(10, 2, 100, 1);
        model.begin_part(1, 1).unwrap();
        let bases = [257, 263];
        model.feed(0, b"earlier\x1bEabcdefghij\x1b[2;1He", 1).unwrap();
        model.resize(3, 2).unwrap();
        let index = model.reflow_cluster().unwrap().row;
        assert!(index > 0);
        model.prepare_history(bases, true).unwrap();
        let prefix = model.history_aggregate(0, index).unwrap();
        let before = model.history_aggregate(index, index + 1).unwrap();

        model.feed(0, "\u{301}".as_bytes(), 1).unwrap();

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
            check_retained_prefix(&model, line, &[(4, 3, "def"), (7, 6, "ghi"), (10, 9, "j")]);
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
            check_retained_prefix(&model, model.history[0].id, &[(0, 0, "def")]);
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
            check_retained_prefix(&model, model.screen[0].id, &[(0, 0, "def")]);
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
            check_retained_prefix(&model, line, &[(7, 6, "ghi"), (10, 9, "j")]);
        }
    }

    #[test]
    fn scrollback_moves_rows_and_charges_together() {
        let mut model = Model::new(4, 4, 6, 1);
        model.begin_part(1, 1).unwrap();
        model.feed(0, b"ABCDEFGHIJKLMNOP", 1).unwrap();
        let original: Vec<_> = model.screen.iter().map(|row| row.id).collect();
        let bases = [257, 263];
        model.prepare_history(bases, true).unwrap();
        model.resize(4, 2).unwrap();
        assert_eq!(model.history.iter().map(|row| row.id).collect::<Vec<_>>(), original[..2]);
        assert!(model.history.terminal_pending().0 > 0);
        assert_scrollback_totals(&model);
        assert_eq!(model.prepare_history(bases, false), Ok(4));
        assert_eq!(model.prepared_history_index().unwrap().line(original[0]), Ok(Some((0, 3))));
        model.resize(4, 4).unwrap();
        assert_eq!(model.screen.iter().map(|row| row.id).collect::<Vec<_>>(), original);
        assert_scrollback_totals(&model);
        assert_eq!(model.prepare_history(bases, false), Ok(4));
        let text: Vec<_> = model.screen.iter().flat_map(|row| row.plain.iter().copied()).collect();
        assert_eq!(String::from_utf16(&text).unwrap(), "ABCDEFGHIJKLMNOP");
        let start = model.point_at(0, 0).unwrap();
        let old = model.history_range(start, model.point_at(0, 4).unwrap()).unwrap();
        model.feed(0, b"QRSTUVWXYZ1234567", 1).unwrap();
        assert_scrollback_totals(&model);
        model.prepare_history(bases, false).unwrap();
        assert_eq!(model.verify_history_range(&old), Err(RANGE_EVICTED));
        model.resize(3, 4).unwrap();
        assert_scrollback_totals(&model);
        assert_eq!(model.prepare_history(bases, true), Ok(6));
        let archived = model.history_range(model.point_at(0, 0).unwrap(), model.point_at(0, 3).unwrap()).unwrap();
        let before = model.owned_bytes();
        model.feed(0, b"\x1b[3J", 1).unwrap();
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
    fn history_continuation_cannot_disclose_text_before_the_requested_soft_wrap() {
        let mut model = Model::new(4, 3, 100, 1);
        model.feed(0, "abcdあe\u{301}fGHij".as_bytes(), 0).unwrap();
        model.prepare_history([257, 263], true).unwrap();
        let mut fragments = [std::mem::MaybeUninit::uninit(), std::mem::MaybeUninit::uninit()];
        let tail = model.read_history_page(None, None, 11, 4096, &mut fragments).unwrap();
        assert_eq!(tail.range.start.offset, 4);
        assert_eq!(tail.earlier.end, tail.range.start);
        let first = model.read_history_page(Some(&tail.range), None, 7, 4096, &mut fragments).unwrap();
        assert_eq!(first.next.offset, 8);
        let next = model.read_history_page(Some(&tail.range), Some(first.next), 4, 4096, &mut fragments).unwrap();
        assert_eq!(next.count, 1);
        let fragment = unsafe { fragments[0].assume_init_ref() };
        assert_eq!((fragment.position.offset, fragment.cluster_offset), (8, 7));
        assert!(matches!(
            model.read_history_page(Some(&tail.range), Some(tail.earlier.start), 11, 4096, &mut fragments),
            Err(RANGE_CHANGED)
        ));
    }

    #[test]
    fn search_context_cannot_expand_past_the_captured_prefix() {
        let mut model = Model::new(8, 4, 100, 1);
        model.feed(0, b"QQ\r\nZ", 0).unwrap();
        model.prepare_history([257, 263], true).unwrap();
        let mut window = model.capture_history_search(None, 1, 1, 100).unwrap();
        window.scan(&[81], true, 2, 4096, 100, ordinal_equals).unwrap();
        // Inserting above the results preserves the captured lines, but
        // the new first line was never part of the search.
        model.feed(0, b"\x1b[H\x1b[LNEW", 0).unwrap();
        model.prepare_history([257, 263], true).unwrap();
        let mut matches = [std::mem::MaybeUninit::uninit(), std::mem::MaybeUninit::uninit()];
        match model.complete_history_search(&window, 1, 100, &mut matches) {
            Err(status) => assert_eq!(status, RANGE_CHANGED),
            Ok(page) => panic!("published {} matches with unverified context", page.count),
        }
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
