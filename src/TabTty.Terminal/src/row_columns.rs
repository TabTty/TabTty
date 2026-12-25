use super::*;

// A dense run of graphics needs only graphic_end. For sparse rows, paint
// and positions can keep storage alive without contributing any text.
pub(super) struct RowColumns {
    pub(super) occupied: ColumnBits,
    pub(super) retained_blanks: ColumnBits,
    // Even when trimming drops a default-colored cell, its explicit
    // erase still takes precedence over a moving row's background.
    pub(super) erased_background: ColumnBits,
}

// One bit per physical column up to the ABI width limit. An insert can
// temporarily extend cells past the limit, but those cells are clipped.
pub(super) struct ColumnBits([u64; COLUMN_WORDS]);

impl ColumnBits {
    // Every graphic occupies one bit per display column, including the
    // trailing half of a wide glyph. Contiguous rows need only graphic_end.
    fn prefix(end: usize, word: usize) -> u64 {
        let bits = end.saturating_sub(word * 64).min(64);
        if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 }
    }

    fn dense(end: usize) -> Self {
        Self(std::array::from_fn(|i| Self::prefix(end, i)))
    }

    pub(super) fn contains(&self, column: usize) -> bool {
        self.0[column / 64] & (1 << (column % 64)) != 0
    }

    fn first(&self, columns: Range<usize>) -> Option<usize> {
        Self::masks(columns).find_map(|(word, mask)| {
            let occupied = self.0[word] & mask;
            (occupied != 0).then(|| word * 64 + occupied.trailing_zeros() as usize)
        })
    }

    fn last(&self, columns: Range<usize>) -> Option<usize> {
        Self::masks(columns).rev().find_map(|(word, mask)| {
            let occupied = self.0[word] & mask;
            (occupied != 0).then(|| word * 64 + 63 - occupied.leading_zeros() as usize)
        })
    }

    fn masks(range: Range<usize>) -> impl DoubleEndedIterator<Item = (usize, u64)> {
        debug_assert!(range.end <= COLUMN_WORDS * 64);
        (range.start / 64..range.end.div_ceil(64)).map(move |word| {
            (word, Self::prefix(range.end, word) & !Self::prefix(range.start, word))
        })
    }

    pub(super) fn paint(&mut self, range: Range<usize>, occupied: bool) {
        for (word, mask) in Self::masks(range) {
            if occupied { self.0[word] |= mask; } else { self.0[word] &= !mask; }
        }
    }

    pub(super) fn overlay(&mut self, range: Range<usize>, source: &Self) {
        for (word, mask) in Self::masks(range) {
            self.0[word] |= source.0[word] & mask;
        }
    }

    pub(super) fn end(&self) -> u16 {
        self.0.iter().enumerate().rev().find(|(_, word)| **word != 0)
            .map_or(0, |(i, word)| ((i + 1) * 64 - word.leading_zeros() as usize) as u16)
    }

    pub(super) fn shift(&mut self, removed: Range<usize>, inserted: usize) {
        // Move only the suffix. Bits shifted past the maximum page width
        // are discarded before the physical row is clipped.
        let source = self.0;
        let delta = removed.len() as isize - inserted as isize;
        let word = |i: isize| source.get(i as usize).copied().unwrap_or(0);
        for i in removed.start / 64..self.0.len() {
            let at = i as isize + delta.div_euclid(64);
            let shift = delta.rem_euclid(64);
            let mut moved = word(at) >> shift;
            if shift != 0 { moved |= word(at + 1) << (64 - shift); }
            self.0[i] = (source[i] & Self::prefix(removed.start, i))
                | (moved & !Self::prefix(removed.start + inserted, i));
        }
    }
}

// Complementary prefix and suffix queries share one empty interval and
// one witness. A 1,024-column row needs 10 bits for the start, 11 for the
// exclusive end and 11 for the one-based witness (zero means absent).
#[derive(Clone, Copy, Default)]
#[repr(transparent)]
pub(super) struct PositionedGraphicQuery(u32);

impl PositionedGraphicQuery {
    const END_SHIFT: u32 = 10;
    const WITNESS_SHIFT: u32 = 21;
    const RANGE_MASK: u32 = (1 << Self::WITNESS_SHIFT) - 1;

    pub(super) fn empty_columns(self) -> Range<usize> {
        let start = self.0 & ((1 << Self::END_SHIFT) - 1);
        let end = (self.0 & Self::RANGE_MASK) >> Self::END_SHIFT;
        start as usize..end as usize
    }

    pub(super) fn witness(self) -> Option<usize> {
        ((self.0 >> Self::WITNESS_SHIFT) as usize).checked_sub(1)
    }

    pub(super) fn with_witness(self, column: usize) -> Self {
        Self((self.0 & Self::RANGE_MASK) | ((column as u32 + 1) << Self::WITNESS_SHIFT))
    }

    pub(super) fn with_empty_columns(self, columns: Range<usize>) -> Self {
        Self((self.0 & !Self::RANGE_MASK) | columns.start as u32 | ((columns.end as u32) << Self::END_SHIFT))
    }

    pub(super) fn invalidate(&mut self, columns: Range<usize>) {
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
pub(super) struct PositionedWrapAnchors(u16);

impl PositionedWrapAnchors {
    // A lone anchor keeps its column, including during insertion before
    // the overflow cells are clipped. Larger values encode just a count.
    const COUNT: u16 = 2048;
    const RETAINS_FOLLOWING: u16 = 1 << 14;
    const FLAGS: u16 = Self::RETAINS_FOLLOWING;

    fn value(&self) -> u16 { self.0 & !Self::FLAGS }
    pub(super) fn retains_following(&self) -> bool { self.0 & Self::RETAINS_FOLLOWING != 0 }
    pub(super) fn set_retains_following(&mut self, value: bool) {
        self.0 = (self.0 & !Self::RETAINS_FOLLOWING) | if value { Self::RETAINS_FOLLOWING } else { 0 };
    }
    fn set_value(&mut self, value: u16) { self.0 = value | (self.0 & Self::FLAGS); }

    pub(super) fn is_empty(&self) -> bool { self.value() == 0 }

    pub(super) fn count(&self) -> u16 {
        if self.value() >= Self::COUNT { self.value() - Self::COUNT + 1 } else { u16::from(!self.is_empty()) }
    }

    pub(super) fn add(&mut self, column: usize) {
        self.set_value(if self.is_empty() { column as u16 } else { Self::COUNT + self.count() });
    }

    pub(super) fn remove(&mut self, count: u16) {
        if count != 0 {
            let remaining = self.count() - count;
            self.set_value(if remaining == 0 { 0 } else { Self::COUNT + remaining - 1 });
        }
    }

    pub(super) fn move_suffix(&mut self, start: usize, removed: usize, inserted: usize) {
        if (1..Self::COUNT).contains(&self.value()) && usize::from(self.value()) >= start + removed {
            self.set_value((usize::from(self.value()) - removed + inserted) as u16);
        }
    }

    pub(super) fn may_be_clipped(&self, columns: usize) -> bool {
        self.value() >= Self::COUNT || !self.is_empty() && usize::from(self.value()) >= columns
    }

    pub(super) fn single_column(&self) -> Option<usize> {
        (1..Self::COUNT).contains(&self.value()).then_some(usize::from(self.value()))
    }
}

impl Row {
    fn first_occupied(&self, columns: Range<usize>) -> Option<usize> {
        if columns.is_empty() || columns.start >= self.graphic_end() { return None; }
        match &self.sparse {
            Some(bits) => bits.occupied.first(columns),
            None => Some(columns.start),
        }
    }

    // Occupancy includes both halves of wide glyphs. Visit only bases
    // inside the requested interval, skipping gaps via the column index.
    pub(super) fn graphic_bases(&self, mut columns: Range<usize>) -> impl Iterator<Item = usize> + '_ {
        if self.splits_glyph_at(columns.start) { columns.start += 1; }
        std::iter::from_fn(move || {
            let column = self.first_occupied(columns.clone())?;
            columns.start = column + self.cells[column].width as usize;
            Some(column)
        })
    }

    pub(super) fn graphics_are_empty_before(&self, column: usize) -> bool {
        self.first_occupied(0..column).is_none()
    }

    pub(super) fn last_graphic_base(&self, columns: Range<usize>) -> Option<usize> {
        let end = columns.end.min(self.graphic_end());
        if columns.start >= end { return None; }
        let last = match &self.sparse {
            Some(bits) => bits.occupied.last(columns.start..end)?,
            None => end - 1,
        };
        let base = last - usize::from(self.splits_glyph_at(last));
        (base >= columns.start).then_some(base)
    }

    pub(super) fn sparse_columns(&mut self) -> &mut RowColumns {
        let end = self.graphic_end();
        self.sparse.get_or_insert_with(|| Box::new(RowColumns {
            occupied: ColumnBits::dense(end),
            retained_blanks: ColumnBits::dense(0),
            erased_background: ColumnBits::dense(0),
        }))
    }

    // Refresh only the edited interval. Empty spans created by addressing a
    // distant column never need to be inspected to trim a subsequent edit.
    pub(super) fn refresh_retained_blanks(&mut self, range: Range<usize>) {
        if let Some(bits) = &mut self.sparse {
            bits.retained_blanks.paint(range.clone(), false);
        }
        for column in range.start..range.end.min(self.cells.len()) {
            #[cfg(test)]
            TAIL_TRIM_STEPS.with(|n| n.set(n.get() + 1));
            let cell = &self.cells[column];
            if cell.width == 0 && (cell.anchors_reflow() || cell.style() != Style::default()) {
                self.sparse_columns().retained_blanks.paint(column..column + 1, true);
            }
        }
    }

    pub(super) fn replace_graphics(&mut self, removed: Range<usize>, written: Range<usize>) {
        let end = self.graphic_end();
        if self.sparse.is_none() {
            if written.is_empty() && removed.start >= end { return; }
            if written.start == removed.start && written.start <= end
                && (removed.end <= written.end || removed.end >= end) {
                if removed.end >= end { self.graphic_end = written.end as u16; }
                return;
            }
        }
        let columns = self.sparse_columns();
        columns.occupied.paint(removed, false);
        columns.occupied.paint(written.clone(), true);
        columns.erased_background.paint(written.clone(), false);
        columns.retained_blanks.paint(written, false);
        self.graphic_end = columns.occupied.end();
    }

    pub(super) fn shift_column_index(&mut self, removed: Range<usize>, inserted: usize) {
        self.positioned_graphic_query.set(Default::default());
        self.positioned_space.invalidate_from(removed.start);
        if self.sparse.is_some() || removed.start < self.graphic_end() {
            let columns = self.sparse_columns();
            columns.occupied.shift(removed.clone(), inserted);
            columns.retained_blanks.shift(removed, inserted);
            self.graphic_end = columns.occupied.end();
        }
    }
}
