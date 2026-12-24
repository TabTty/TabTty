use super::*;

pub(super) struct Reflow {
    pub rows: VecDeque<Row>,
    pub starts: Vec<ReflowStart>,
    pub cursor: CursorAnchor,
    pub cursor_retained: bool,
    pub saved_cursor: Option<CursorAnchor>,
    pub cluster: Option<CellAnchor>,
    pub(super) terminal: TerminalLog,
}

struct CursorProjection {
    source: CursorAnchor,
    mapped: Option<CursorAnchor>,
    auto_wrap: bool,
}

impl CursorProjection {
    fn new(source: CursorAnchor, auto_wrap: bool) -> Self {
        Self { source, mapped: None, auto_wrap }
    }

    fn pending_column(&self, source_row: usize) -> Option<usize> {
        (self.mapped.is_none() && source_row == self.source.row).then_some(self.source.column)
    }

    fn place(&mut self, row: usize, column: usize, wrap_pending: bool) {
        self.mapped = Some(match self.source.affinity {
            CursorAffinity::WideMargin => CursorAnchor { row, column, affinity: CursorAffinity::WideMargin },
            _ => CursorAnchor::at(row, column, wrap_pending || self.source.after_cell()),
        });
    }

    fn place_continuation(&mut self, row: usize, end: usize, offset: usize, width: usize, wide: bool) -> bool {
        // Recreate a soft wrap only where the erased glyph would have
        // wrapped. A wider layout needs no placeholder spaces or extra row.
        let wraps = end + usize::from(wide) >= width;
        self.mapped = Some(CursorAnchor {
            row: row + usize::from(wraps),
            column: if wraps { offset } else { end + offset },
            affinity: CursorAffinity::EmptyContinuation { wide },
        });
        wraps
    }

    fn place_on_row(&mut self, row: usize, column: usize, width: usize) {
        let wrap_pending = self.auto_wrap && column == width;
        self.place(row, column - usize::from(wrap_pending), wrap_pending);
    }
}

// A deferred width change can join marks from the two sides of a soft
// wrap. Use the same placements as the real reflow, without building rows
// or allocating row identities. A later write can only reach visible rows.
struct FormatPreview {
    run: FormatRun,
    last_row_by_maximum: [usize; MAX_FORMATS_PER_COLUMN + 1],
}

// The first surviving row may follow more empty fragments than fit in
// scrollback. Keep the possible continuations until the first surviving
// row determines the display and history offsets of the retired gap.
#[derive(Default)]
struct RetiredPrefix {
    end: Option<RowContinuation>,
    expanded_tab: Option<RowContinuation>,
    graphic: Option<RowContinuation>,
    format: Option<RowContinuation>,
}

impl RetiredPrefix {
    fn before(&self, row: &Row) -> Option<RowContinuation> {
        match row.history_start() {
            HistoryTail::End => self.end,
            HistoryTail::ExpandedTab => self.expanded_tab,
            HistoryTail::Graphic => self.graphic,
            HistoryTail::Format => self.format,
        }
    }

    fn retire(&mut self, row: &mut Row) {
        if !row.soft {
            *self = Self::default();
            return;
        }
        let mut continuation = |tail| {
            row.set_history_tail(tail, None);
            if let Some(prior) = self.before(row) { row.start_after(prior); }
            Some(row.retiring_continuation())
        };
        *self = Self {
            end: continuation(HistoryTail::End),
            expanded_tab: continuation(HistoryTail::ExpandedTab),
            format: continuation(HistoryTail::Format),
            graphic: continuation(HistoryTail::Graphic),
        };
    }
}

struct Builder<'a> {
    preview: Option<&'a mut FormatPreview>,
    model: &'a Model,
    source_columns: usize,
    source_cluster: Option<CellAnchor>,
    columns: usize,
    result: Reflow,
    retired_prefix: RetiredPrefix,
    placed: usize,
    current: Row,
    next: usize,
    content_columns: usize,
    retain_erased_rows: bool,
    padding_shift_row: Option<usize>,
    erased_wrap_end: bool,
    cursors: [Option<CursorProjection>; 2],
}

impl<'a> Builder<'a> {
    fn new(model: &'a Model, columns: usize) -> Self {
        // A parked normal screen keeps its old width until it is restored.
        let source_columns = model.parked.as_ref().map_or(model.columns, |page| page.columns);
        let active = model.reflow_cursor().with_auto_wrap(model.auto_wrap, source_columns);
        Self {
            preview: None,
            model,
            source_columns,
            source_cluster: None,
            columns,
            retired_prefix: RetiredPrefix::default(),
            result: Reflow {
                rows: VecDeque::new(),
                starts: Vec::new(),
                cursor: CursorAnchor::default(),
                cursor_retained: true,
                saved_cursor: None,
                cluster: None,
                terminal: model.terminal_log.for_reflow(),
            },
            placed: 0,
            current: Row::new(0, 0),
            next: 0,
            content_columns: 0,
            retain_erased_rows: false,
            padding_shift_row: None,
            erased_wrap_end: false,
            // A cursor can keep an empty continuation visible. Include it
            // in the capacity preview as well as the actual layout.
            cursors: [
                Some(CursorProjection::new(active, model.auto_wrap)),
                model.saved.normal.position.resolve(&model.history)
                    .map(|saved| CursorProjection::new(saved, model.saved.normal.auto_wrap)),
            ],
        }
    }

    fn start_line(&mut self, first: &Row, source_start: usize) {
        if self.preview.is_some() { return; }
        self.padding_shift_row = None;
        self.current = Row::new(first.id, self.columns);
        if source_start == 0 {
            self.current.logical = first.logical;
        }
        self.current.entry_revision = first.entry_revision;
        self.current.revision = first.revision + 1;
    }

    fn finish(&mut self, soft: bool) {
        self.placed += 1;
        if let Some(preview) = &mut self.preview {
            preview.last_row_by_maximum[preview.run.maximum] = self.placed;
            preview.run = FormatRun::default();
        } else {
            self.commit_row(soft);
        }
        self.erased_wrap_end = false;
        self.next = 0;
        self.content_columns = 0;
    }

    fn commit_row(&mut self, soft: bool) {
        if soft {
            self.current.expose_tabs_at_wrap();
            // Keep the gap before later content for as long as this row wraps.
            self.current.display_wrap_columns = self.next as u16;
            // Preserve the display extent of a partially erased wrap.
            // Trailing padding stays outside history until more text follows.
            self.current.wrapped_columns = if self.erased_wrap_end && self.current.has_text_content() {
                self.next as u16
            } else {
                self.content_columns as u16
            };
        }
        self.current.soft = soft;
        if soft { self.current.tail = HistoryTail::Graphic; }
        // Only the line identity is known until wrap padding is classified.
        let mut next = if soft { Row::new(next_row_id(), self.columns) } else { Row::new(0, 0) };
        if soft { next.logical = self.current.logical; }
        self.result
            .rows
            .push_back(std::mem::replace(&mut self.current, next));
        if self.result.rows.len() > self.model.retained {
            let mut expired = self.result.rows.pop_front().unwrap();
            self.retired_prefix.retire(&mut expired);
            if self.model.recording_terminal() && (self.result.terminal.has_pending_spacing() || expired.terminal_pending().1 != 0) {
                let line = expired.logical.id;
                self.result.terminal.collect_row(&mut expired, line, TerminalCapture::SUBMIT);
            }
        }
    }

    fn copy_format(&mut self, column: usize, mark: &FormatView, flags: u8) -> Result<(), i32> {
        if let Some(preview) = &mut self.preview {
            preview.run.push(column);
            if preview.run.count > MAX_FORMATS_PER_COLUMN { return Err(RESOURCE); }
            return Ok(());
        }
        self.padding_shift_row = None;
        // A positioned mark at the projected row's start still owns its
        // earlier columns. Preserve that origin through a local ICH/DCH pair.
        let flags = if column == 0 && flags & POSITIONED_FORMAT != 0 { flags | PROJECTED_FORMAT_ANCHOR }
            else if flags & SHIFTED_FORMAT_ANCHOR != 0 { flags }
            else { flags & !PROJECTED_FORMAT_ANCHOR };
        self.current.add_format(column, mark.revision, flags, mark.element_id)?;
        Ok(())
    }

    fn copy_row(&mut self, row: &Row, source_row: usize, following: Option<&Row>,
        continues: bool, display_before_format: bool, previous: Option<&Row>, last_graphic: usize,
    ) -> Result<(), i32> {
        #[cfg(test)]
        recording_work::visit(&recording_work::REFLOW);
        let mut recorded_wrap_padding = row.omitted_wrap_padding();
        let projects_promoted_suffix = row.promoted_wrap_padding();
        if projects_promoted_suffix {
            // A wider row can put the temporary insertion between two parts
            // of its projected gap. Only the part before the insertion
            // contributes spaces when the row wraps again.
            let padding = row.recorded_wrap_padding.clone();
            let last_cell_end = padding.clone().rev().find(|&column| {
                row.cells.get(usize::from(column)).map_or(false, |cell| cell.width != 0)
            }).map(|column| column + 1);
            let last_tab_end = row.tabs.iter().filter(|tab| tab.start < padding.end && tab.end > padding.start)
                .map(|tab| tab.end.min(padding.end)).max();
            let last_mark = row.format_views().iter().map(|mark| mark.column as u16)
                .filter(|&column| column >= padding.start && column <= padding.end).max();
            // A zero-width mark anchors a gap only if the gap is trailing.
            // A glyph that promoted an interior gap still anchors it after reflow.
            let positioned_mark = row.format_views().iter().enumerate()
                .filter(|&(index, mark)| row.format_flags(index) & POSITIONED_FORMAT != 0
                    && mark.column >= u32::from(padding.start) && mark.column <= u32::from(padding.end))
                .map(|(_, mark)| mark.column as u16).max();
            let trailing_mark = positioned_mark
                .filter(|_| last_cell_end.is_some() || last_tab_end.is_some()
                || !row.cells.iter().skip(usize::from(padding.end)).any(|c| c.width > 0)
                    && !following.map_or(false, |next| row.soft && (next.promoted_wrap_padding() && next.recorded_wrap_padding.start == 0
                        || next.cells.iter().any(|cell| cell.anchors_wrap_padding))));
            if let Some(start) = last_cell_end.max(last_tab_end).max(trailing_mark.filter(|&mark| {
                // A received space ends its own gap; a mark on the next
                // fragment does not turn the skipped tail into body text.
                mark != padding.end || !last_cell_end.map_or(false, |end| row.text(row.cells[usize::from(end - 1)]) == [32])
            })) {
                let anchored_after_mark = last_mark == Some(start) && last_tab_end == Some(start)
                    && (row.cells.get(usize::from(padding.end)).map_or(false, |cell| cell.anchors_wrap_padding)
                        || row.soft && following.and_then(|next| next.cells.first()).map_or(false, |cell| cell.anchors_wrap_padding));
                let anchored_after_input = (last_cell_end == Some(start) || last_tab_end == Some(start))
                    && (row.cells.iter().skip(usize::from(padding.end)).any(|cell| cell.anchors_wrap_padding)
                        || row.soft && (padding.end == row.display_wrap_columns || last_tab_end.is_some()
                            && padding.end < row.wrapped_columns && row.wrapped_columns == row.display_wrap_columns)
                            && following.and_then(|next| next.cells.first()).map_or(false, |cell| cell.anchors_wrap_padding));
                let positioned_continuation = row.soft && following.map_or(false, Row::preserves_preceding_columns);
                if !anchored_after_mark && !anchored_after_input && !positioned_continuation
                    && !row.has_positioned_graphic(usize::from(padding.end)..row.cells.len()) {
                    recorded_wrap_padding = start..padding.end;
                }
            }
        }
        let RowEnds { text: text_end, with_tabs: live_end, with_wrap } = row.ends();
        let has_following_input = continues || display_before_format;
        // A surviving tab or format still consumes the restored gap if the
        // glyph which exposed it was subsequently deleted.
        let restored = row.restored_wrap && has_following_input;
        let content_end = if row.soft && (!display_before_format || restored) { with_wrap } else { live_end };
        // A wide glyph can wrap over an occupied margin. Even after an edit
        // removes that cell, a positioned continuation owns the recorded gap.
        let wide_wrap = row.wide_wrap();
        let projected_continuation = wide_wrap && following.is_some_and(|next|
            next.has_erased_margin() || !next.has_live_graphic());
        let interior_end = if row.erased_wrap() || restored || wide_wrap && continues {
            content_end
        } else {
            live_end
        };
        // A later glyph can anchor an erased interval across several rows.
        // A trailing format alone still uses the recording projection.
        // A format on this row owns the columns before it even if an edit
        // removed the last glyph and a cursor keeps the erased suffix visible.
        let history_end = if source_row < last_graphic { row.history_columns() }
            else { text_end };
        let last_input_space = projects_promoted_suffix && live_end > 0 && row.cells.get(live_end - 1)
            .map_or(false, |cell| cell.width == 1 && row.text(*cell) == [32]);
        let mut marks = row.format_views().iter().enumerate().peekable();
        // An addressed glyph beyond a shortened tab uses the physical
        // interval after it. A graphic beyond a clipped tab anchors that
        // interval even if an explicit space clipped the other end.
        let open_tab_tail = row.tabs.last().map_or(false, |tab| {
            row.cells.iter().skip(usize::from(tab.end)).any(|cell| cell.width > 0 && row.text(*cell) != [32])
                || usize::from(tab.start).checked_sub(1).and_then(|i| row.cells.get(i))
                .map_or(true, |cell| cell.width == 0 || row.text(*cell) != [32])
        });
        let mut tabs = row.tabs.as_slice();
        let mut position = 0;
        let mut has_cursor = self.cursors.iter().flatten().any(|cursor| cursor.pending_column(source_row).is_some());
        // A wide glyph can leave part of the physical row unused before
        // wrapping. Only its logical columns join the continuation.
        let logical_columns = if row.soft && !continues {
            row.reflow_columns().max(usize::from(row.recorded_wrap_padding.end))
        } else if row.soft {
            content_end.max(if row.promoted_wrap_padding() {
                usize::from(row.recorded_wrap_padding.end.max(recorded_wrap_padding.end))
            } else { 0 })
        } else { row.reflow_cell_end().max(content_end) };
        // The margin belongs to the outgoing row even if the glyph that
        // caused the early wrap has since been erased.
        let wide_margin = usize::from(row.display_wrap_columns) + 1 == self.source_columns
            && live_end <= usize::from(row.display_wrap_columns)
            && following.is_some();
        let columns = if source_row < last_graphic && row.has_interior_wrap() { history_end }
            else if wide_margin && logical_columns > usize::from(row.display_wrap_columns) { usize::from(row.display_wrap_columns) }
            else if row.soft { logical_columns.max(usize::from(row.display_wrap_columns)) } else { logical_columns };

        let previous_wrap = previous.map(|prior| usize::from(prior.display_wrap_columns));
        let erased_continuation = previous_wrap.is_some() && !row.has_text_content();
        let early_wrap = previous_wrap == Some(self.source_columns - 1);
        // Preserve the erased margin even if the row still has a live prefix.
        // This boundary carries geometry, without appending history spaces.
        let keep_end = self.retain_erased_rows && following.is_some() && !continues
            && (erased_continuation || live_end < columns);
        let mut received_space_before = false;
        let mut leading_input_spaces = true;
        for column in 0..columns {
            if column < position {
                continue;
            }
            let cell = row.cells.get(column).copied().unwrap_or_else(|| CellView::blank(Style::default()));
            leading_input_spaces &= cell.width == 1 && row.text(cell) == [32];
            let width = cell.width.max(1) as usize;
            // Erasing or replacing a wide glyph changes its cells, but the
            // previous fragment still ends one column before the margin.
            // Overwriting the second cell can leave the first blank while
            // later columns still contain text. Keep the gap with that row.
            let origin = if early_wrap && column == 0 && cell.width < 2 {
                CellOrigin::WideWrapStart
            } else if keep_end && column + 1 == columns {
                CellOrigin::ErasedWrapEnd
            } else if erased_continuation && column == 0 && cell.origin == CellOrigin::Ordinary {
                // A wider row can absorb this blank more than once. Keep
                // the continuation addressable without adding history text.
                CellOrigin::EmptyWrapStart
            } else {
                cell.origin
            };
            let fit = if origin == CellOrigin::WideWrapStart { 2 } else { width };
            if self.next + fit > self.columns {
                // A mark received at a pending wrap belongs to the preceding
                // fragment even when reflow had moved it inside a wider row.
                while let Some((index, mark)) = marks.next_if(|(index, mark)| {
                    mark.column as usize == column && row.format_on_preceding_fragment(*index)
                }) {
                    self.copy_format(self.next, mark, row.format_flags(index))?;
                }
                // A cleared wide continuation can straddle a new boundary.
                // Leave its gap available to new input on either fragment.
                let split_gap = previous.is_some_and(|prior| prior.wraps_wide_glyph(self.source_columns))
                    && row.has_erased_margin()
                    && self.content_columns < self.next;
                if split_gap { self.current.state |= ERASED_WRAP; }
                self.finish(true);
                if split_gap { self.current.state |= PROJECTED_ERASE; }
                // A recorded gap can split off from the erased row.
                // A mark on the next row still consumes that gap.
                if continues && row.erased_wrap() && column >= live_end && column < with_wrap {
                    self.current.state |= SPLIT_RECORDING_GAP;
                }
            }
            self.erased_wrap_end = origin == CellOrigin::ErasedWrapEnd;
            if has_cursor {
                for cursor in self.cursors.iter_mut().flatten() {
                    if let Some(old_column) = cursor.pending_column(source_row).filter(|&old| old < column + width) {
                        cursor.place_on_row(self.placed, self.next + old_column.saturating_sub(column), self.columns);
                    }
                }
                has_cursor = self.cursors.iter().flatten().any(|cursor| cursor.pending_column(source_row).is_some());
            }
            let mut unpositioned_mark = false;
            while let Some((index, mark)) = marks.next_if(|(_, mark)| (mark.column as usize) < column + width) {
                unpositioned_mark |= mark.column as usize == column && row.format_flags(index) & POSITIONED_FORMAT == 0;
                let target = self.next + (mark.column as usize).saturating_sub(column);
                self.copy_format(target, mark, row.format_flags(index))?;
            }
            position = column + width;
            let next_column = self.next + width;
            if self.preview.is_some() {
                self.next = next_column;
                continue;
            }
            // Keep physical padding at its own column. Extending an earlier
            // omitted range could swallow a separate run of received spaces.
            while tabs.first().map_or(false, |tab| usize::from(tab.end) <= column) {
                tabs = &tabs[1..];
            }
            let display_only = cell.blank.display_only() || column >= logical_columns
                || display_before_format && column >= content_end
                || projects_promoted_suffix && row.soft && column >= content_end && column >= live_end
                    && last_input_space && row.recorded_wrap_padding.contains(&(column as u16));
            // A tab or an addressed mark can expose columns previously kept
            // only for display. Keep their recorded width across later wraps.
            let interior = column < interior_end;
            if cell.width == 0 {
                // Promoted columns take part in the current spelling but
                // can become padding again if the continuation is restored.
                let reprojects_suffix = row.soft && row.promoted_wrap_padding()
                    && column >= content_end;
                if reprojects_suffix && row.recorded_wrap_padding.contains(&(column as u16)) {
                    // The tail still occupies screen columns, but it comes
                    // after the inserted text and was never received.
                    self.current.extend_recorded_wrap_padding(self.next);
                }
                let promoted = row.promoted_wrap_padding() && row.recorded_wrap_padding.contains(&(column as u16))
                    && !reprojects_suffix
                    && (recorded_wrap_padding.is_empty() || column < usize::from(recorded_wrap_padding.start)
                        && row.tabs.is_empty()
                        && row.format_views().iter().any(|mark| (mark.column as usize) < usize::from(recorded_wrap_padding.start))
                        && row.cells.get(usize::from(recorded_wrap_padding.start).saturating_sub(1)).map_or(false, |cell| cell.anchors_wrap_padding)
                        && self.next + usize::from(recorded_wrap_padding.start) - column >= self.columns);
                if promoted && (self.current.recorded_wrap_padding.is_empty() || self.current.promoted_wrap_padding()) {
                    self.current.extend_recorded_wrap_padding(self.next);
                    self.current.set_promoted_wrap_padding(true);
                }
                // Display columns past a terminal mark keep its physical wrap,
                // but must not extend an earlier omitted range across the mark.
                let past_mark = row.soft && !continues && column >= content_end && !row.format_views().is_empty()
                    && !self.current.recorded_wrap_padding.is_empty() && usize::from(self.current.recorded_wrap_padding.end) < self.next;
                if !display_only && !past_mark && recorded_wrap_padding.contains(&(column as u16))
                {
                    self.current.extend_recorded_wrap_padding(self.next);
                }
                for &tab in tabs.iter().take_while(|tab| usize::from(tab.start) <= column) {
                    if column < usize::from(tab.end) {
                        self.current.append_tab_column(tab, column, self.next);
                    }
                }
            }
            if self.source_cluster == Some(CellAnchor { row: source_row, column }) {
                self.result.cluster = Some(CellAnchor { row: self.placed, column: self.next });
            }
            let past_wrap = cell.blank.beyond_wrap();
            // Paint may require a display cell even when no position would
            // otherwise survive. It cannot create a follower of a tab.
            let keeps_position = origin != CellOrigin::Ordinary || display_only || cell.anchors_reflow();
            if cell.width > 0 {
                self.current.write(
                    self.next,
                    row.text(cell),
                    width,
                    cell.style(),
                    cell.revision,
                    cell.glyph_id,
                )?;
                if width == 2 {
                    let source = row.cells[column + 1];
                    let target = &mut self.current.cells[self.next + 1];
                    target.origin = source.origin;
                    target.blank = source.blank;
                    target.glyph_flags = source.glyph_flags;
                }
            } else if keeps_position || cell.revision != 0 || cell.style() != Style::default() {
                if self.current.cells.len() <= self.next {
                    self.current
                        .cells
                        .resize(self.next + 1, CellView::blank(Style::default()));
                }
                self.current.cells[self.next] = CellView::blank(cell.style());
            }
            if let Some(target) = self.current.cells.get_mut(self.next) {
                target.origin = origin;
                target.revision = cell.revision;
                target.blank = cell.blank;
                if keeps_position && open_tab_tail && row.soft && column >= live_end && cell.width == 0 {
                    target.blank.remember_tab_tail();
                }
                if past_wrap { target.blank.remember_wrap(); }
                target.blank.set_display_only(display_only && !interior);
                // The source recording ends at with_wrap. Any remaining
                // columns only position the cursor, even if this fragment
                // rejoins a later tab or mark on the same physical row.
                if has_following_input && column >= with_wrap {
                    target.blank.remember_erased_wrap_padding();
                }
                if target.blank.erased_wrap_padding() {
                    self.current.state |= PROJECTED_ERASE | ERASED_WRAP;
                } else if wide_wrap && target.blank.exposed_padding() {
                    // Exposed columns can position a new tab or mark. Keep
                    // any earlier, unrelated display-only interval separate.
                    self.current.state |= PROJECTED_ERASE;
                    if projected_continuation && self.content_columns == self.next {
                        self.current.state |= SPLIT_RECORDING_GAP;
                    }
                }
                if cell.width == 0 && !row.promoted_wrap_padding()
                    && recorded_wrap_padding.contains(&(column as u16)) {
                    received_space_before = false;
                }
                // A visible item moved past received spaces still owns that
                // interval at its new column, including inside a new fragment.
                // Tab projections keep their separate original-slot geometry.
                let moved_position = received_space_before && row.tabs.is_empty() && !unpositioned_mark
                    && cell.width > 0 && row.text(cell) != [32];
                self.current.cells[self.next].glyph_flags = cell.glyph_flags;
                if cell.width == 0 {
                    self.current.refresh_retained_blanks(self.next..self.next + 1);
                }
                if leading_input_spaces && !cell.anchors_wrap_padding {
                    self.current.cells[self.next].remember_local_leading_space();
                }
                self.current.set_wrap_anchor(self.next, cell.anchors_wrap_padding || moved_position);
                // Preserve this particular received-space interval across
                // later reflows; other addressed glyphs do not own it.
                if moved_position { self.current.cells[self.next].remember_inherited_position(); }
                if moved_position || cell.inherited_position() {
                    if let Some(previous) = self.result.rows.back_mut().filter(|previous| previous.soft && previous.promoted_wrap_padding()) {
                        previous.positioned_wrap_anchors.set_retains_following(true);
                    }
                }
                // An already anchored space keeps its own interval. Giving
                // that interval to the following glyph would promote it twice.
                // Unpositioned spaces at the physical head do not own the
                // previous fragment's gap. Keep that distinction after reflow.
                received_space_before |= !leading_input_spaces && !cell.local_leading_space() && cell.width > 0
                    && !cell.anchors_wrap_padding && row.text(cell) == [32];
            }
            self.next = next_column;
            // A shift can displace the projected suffix up to the first
            // mark. Only a contiguous run of projected cells can continue
            // that suffix onto another source row.
            if cell.origin == CellOrigin::DisplacedPadding {
                self.padding_shift_row = Some(source_row);
            } else if self.padding_shift_row.is_some_and(|start| {
                (source_row != start && !cell.blank.display_only())
                    || tabs.first().is_some_and(|tab| usize::from(tab.start) <= column)
            }) {
                self.padding_shift_row = None;
            }
            let overlaps_insertion = self.padding_shift_row.is_some() && cell.blank.display_only();
            let recorded_gap = has_following_input && column < with_wrap && !overlaps_insertion;
            if !has_following_input && column >= history_end && column >= live_end
                && (keep_end || row.erased_wrap() || self.erased_wrap_end) {
                self.current.state |= ERASED_WRAP;
            } else if column < history_end || interior || recorded_gap || !display_only && column < content_end {
                self.content_columns = self.next;
            }
        }
        for (index, mark) in marks {
            self.copy_format(self.next, mark, row.format_flags(index))?;
        }
        // An empty continuation does not displace the paint at the end of
        // this fragment. A later glyph or format still owns its position.
        if self.preview.is_none() && !has_following_input && columns < row.cells.len() {
            let tail = &row.cells[columns..];
            let visible = &tail[..tail.len().min(self.columns - self.next)];
            if let Some(last) = visible.iter().rposition(|cell| cell.background != 0) {
                let old_end = self.current.cells.len();
                self.current.cells.resize(self.next, CellView::blank(Style::default()));
                // Project only the background. A clipped edit or tab slot
                // cannot gain a logical position from its remaining color.
                self.current.cells.extend(visible[..=last].iter().map(|cell|
                    CellView::blank(Style { bg: cell.background, ..Style::default() })));
                self.current.refresh_retained_blanks(self.next..old_end.max(self.current.cells.len()));
            }
        }
        let empty_continuation = previous_wrap.filter(|_| position == 0)
            .map(|end| end + 1 == self.source_columns);
        let mut wrap_empty = false;
        for cursor in self.cursors.iter_mut().flatten() {
            if let Some(old_column) = cursor.pending_column(source_row) {
                let continuation = match cursor.source.affinity {
                    CursorAffinity::EmptyContinuation { wide } => Some(wide),
                    _ => empty_continuation,
                };
                if let Some(wide) = continuation.filter(|_| following.is_none()) {
                    wrap_empty |= cursor.place_continuation(
                        self.placed, self.next, old_column - position, self.columns, wide,
                    );
                } else if wide_margin && old_column == position && self.next > 0 {
                    cursor.mapped = Some(CursorAnchor {
                        row: self.placed, column: self.next - 1, affinity: CursorAffinity::WideMargin,
                    });
                } else if old_column > position {
                    // Keep the distance beyond the last cell without inserting spaces.
                    cursor.place(self.placed, self.next + old_column - position, false);
                } else {
                    cursor.place_on_row(self.placed, self.next, self.columns);
                }
            }
        }
        if wrap_empty { self.finish(true); }
        Ok(())
    }
}

fn project(build: &mut Builder<'_>, screen: &VecDeque<Row>) -> Result<(), i32> {
    let model = build.model;
    let mut rows = model.history.iter().chain(screen.iter().take(Row::used_rows(screen))).enumerate().peekable();
    while let Some(&(first_index, first)) = rows.peek() {
        build.start_line(first, first_index);
        // Only later cells and positioned marks anchor a gap. An unpositioned
        // trailing format can still require a physical row of its own.
        let mut last_graphic = first_index;
        let mut last_anchor = first_index;
        let mut last_content = first_index;
        let mut last_row = first_index;
        for (index, row) in through_end(rows.clone(), |(_, row)| row.soft) {
            last_row = index;
            if row.has_live_graphic() { last_graphic = index; }
            if row.has_recording_column_anchor() { last_anchor = index; }
            if row.has_text_content() { last_content = index; }
        }
        // The address of any cursor in the erased suffix depends on the
        // widths of the intervening empty rows, including their last wrap.
        build.retain_erased_rows = build.cursors.iter().flatten().any(|cursor| {
            cursor.source.row > last_content && cursor.source.row <= last_row
        });
        let mut previous = None;
        let mut break_revision = 0;
        while let Some((index, row)) = rows.next() {
            let following = rows.peek().filter(|_| row.soft).map(|(_, next)| *next);
            let continues = index < last_anchor;
            build.copy_row(row, index, following, continues, !continues && index < last_content, previous, last_graphic)?;
            previous = Some(row);
            if following.is_none() {
                break_revision = row.break_revision;
                break;
            }
        }
        // An erased intermediate row still wraps onto its blank successor.
        if build.erased_wrap_end && build.next == build.columns { build.finish(true); }
        build.current.break_revision = break_revision;
        build.finish(false);
    }
    Ok(())
}

pub(super) fn format_capacity(model: &Model, screen: &VecDeque<Row>) -> Result<usize, i32> {
    if model.history.iter().chain(screen).all(|row| row.format_views().is_empty()) {
        return Ok(MAX_FORMATS_PER_COLUMN);
    }
    let mut preview = FormatPreview {
        run: FormatRun::default(),
        last_row_by_maximum: [0; MAX_FORMATS_PER_COLUMN + 1],
    };
    let mut build = Builder::new(model, model.columns);
    build.preview = Some(&mut preview);
    project(&mut build, screen)?;
    let archived = build.placed.saturating_sub(model.screen_rows);
    let maximum = preview.last_row_by_maximum.iter().rposition(|&row| row > archived).unwrap_or(0);
    Ok(MAX_FORMATS_PER_COLUMN - maximum)
}

// An empty continuation reserves a row for the wrap and saved positions.
// On a row with content the columns beyond its extent can retain page paint.
fn unused_start(row: &Row, continuation: bool, columns: usize) -> usize {
    if !row.used() { return 0; }
    // Wrap geometry and inserted blanks can anchor a cursor without
    // occupying the tail of a painted row. Reserve empty continuations.
    let end = row.ends().with_tabs;
    if end == 0 && continuation { columns } else { end }
}

struct PagePaint {
    start: usize,
    // Only the colored part needs cell storage. Default erases beyond
    // that boundary are tracked by the row's column index alone.
    colored_end: usize,
    end: usize,
}

fn painted_tail(row: &Row, continuation: bool, columns: usize) -> Option<PagePaint> {
    let erased = row.sparse.as_ref().map_or(0, |bits| usize::from(bits.erased_background.end()));
    let stored = columns.min(row.cells.len());
    if erased == 0 && (stored == 0 || row.cells[stored - 1].width != 0) { return None; }
    let start = unused_start(row, continuation, columns);
    let colored_end = (start..stored).rfind(|&column| row.cells[column].background != 0)
        .map_or(0, |column| column + 1);
    let end = colored_end.max(erased.min(columns));
    (start < end).then_some(PagePaint { start, colored_end, end })
}

impl Row {
    fn extend_recorded_wrap_padding(&mut self, column: usize) {
        if self.recorded_wrap_padding.is_empty() {
            self.recorded_wrap_padding.start = column as u16;
        }
        self.recorded_wrap_padding.end = column as u16 + 1;
    }

    fn retain_background(&mut self, source: &Row, continuation: bool, columns: usize, paint: PagePaint) {
        let start = paint.start.max(unused_start(self, continuation, columns));
        if start >= paint.end { return; }
        if self.cells.len() < paint.colored_end {
            self.cells.reserve_exact(paint.colored_end - self.cells.len());
            self.cells.resize(paint.colored_end, CellView::blank(Style::default()));
        }
        let erased = source.sparse.as_ref().map(|bits| &bits.erased_background);
        for column in start..paint.end.min(self.cells.len()) {
            // Moved text owns the prefix. The original page paint wins over
            // the projected tail of a row that moved to this coordinate.
            let background = source.cells.get(column).map_or(0, |cell| cell.background);
            if background != 0 || erased.is_some_and(|bits| bits.contains(column)) {
                self.cells[column].background = background;
            }
        }
        if let Some(erased) = erased {
            self.sparse_columns().erased_background.overlay(start..paint.end, erased);
        }
        self.refresh_retained_blanks(start..paint.end);
        self.revision += 1;
    }
}

pub(super) fn retain_page_background(
    old: &VecDeque<Row>, screen: &mut VecDeque<Row>, columns: usize, rows: usize,
) {
    for (index, row) in old.iter().take(rows).enumerate() {
        let Some(paint) = painted_tail(row, index > 0 && old[index - 1].soft, columns) else { continue };
        while screen.len() <= index {
            screen.push_back(Row::new(next_row_id(), 0).into_page_mask());
        }
        if paint.colored_end != 0 { screen[index].mark_displayed(); }
        let continuation = index > 0 && screen[index - 1].soft;
        screen[index].retain_background(row, continuation, columns, paint);
    }
}

pub(super) fn height_background_growth(screen: &VecDeque<Row>, placement: HeightPlacement) -> u64 {
    if !placement.moves_rows() { return 0; }
    screen.iter().take(placement.visible).enumerate().map(|(index, row)| {
        let Some(paint) = painted_tail(row, index > 0 && screen[index - 1].soft, MAX_COLUMNS)
            else { return 0 };
        // Avoid traversing history to predict the capacity of returning rows.
        let target = (index + placement.into_history).checked_sub(placement.returned)
            .and_then(|i| screen.get(i));
        let cells = if target.is_some_and(|row| row.cells.capacity() >= paint.colored_end) { 0 }
            else { paint.colored_end * CELL_QUOTA_BYTES };
        let sparse = if target.is_some_and(|row| row.sparse.is_some()) { 0 }
            else { size_of::<RowColumns>() };
        (cells + sparse) as u64
    }).sum()
}

pub(super) fn retain_height_background(screen: &mut VecDeque<Row>, placement: HeightPlacement, columns: usize) {
    // Both pages share the deque between returning rows and archiving rows.
    // Process overlapping coordinates in the direction that keeps sources intact.
    let count = placement.visible.min(screen.len() - placement.returned);
    for step in 0..count {
        let index = if placement.returned == 0 { count - 1 - step } else { step };
        let from = index + placement.returned;
        let to = index + placement.into_history;
        let Some(paint) = painted_tail(&screen[from], index > 0 && screen[from - 1].soft, columns)
            else { continue };
        let continuation = index > 0 && screen[to - 1].soft;
        let [source, target] = screen.make_contiguous().get_disjoint_mut([from, to]).unwrap();
        target.retain_background(source, continuation, columns, paint);
    }
}

pub(super) fn normal(
    model: &Model,
    screen: &VecDeque<Row>,
    cluster: Option<CellAnchor>,
    columns: usize,
) -> Result<Reflow, i32> {
    let mut build = Builder::new(model, columns);
    build.source_cluster = cluster;
    project(&mut build, screen)?;
    // Text, stored clusters and observed occurrences must all use the
    // same final wrap lengths, including the prefix lost to retention.
    Row::mark_history_tails(&mut build.result.rows);
    let mut prior = build.result.rows.front().and_then(|row| build.retired_prefix.before(row));
    let starts = &mut build.result.starts;
    starts.reserve_exact(build.result.rows.iter().filter(|row| row.soft).count()
        + usize::from(matches!(prior, Some(RowContinuation::SoftWrap(_)))));
    for row in &mut build.result.rows {
        let continuation = matches!(prior, Some(RowContinuation::SoftWrap(_)));
        row.prepare_position(&mut prior);
        if continuation {
            starts.push(ReflowStart { line: row.logical.id, boundary: row.logical.display, removed: false });
            row.reflow_start = NonZeroUsize::new(starts.len());
        }
    }
    // Cursor operations can address a row that has yet to be materialized.
    let materialized = model.history.len() + Row::used_rows(screen);
    for cursor in build.cursors.iter_mut().flatten() {
        if cursor.source.row >= materialized {
            cursor.place(build.placed + cursor.source.row - materialized, cursor.source.column, false);
        }
    }
    let removed = RemovedRows(build.placed - build.result.rows.len());
    let [active, saved_cursor] = build.cursors.map(|cursor| cursor.and_then(|cursor| cursor.mapped));
    let active = active.ok_or(5)?;
    let retained = removed.cursor(active);
    build.result.cursor_retained = retained.is_some();
    build.result.cursor = retained.unwrap_or(CursorAnchor { row: 0, ..active });
    build.result.saved_cursor = saved_cursor.and_then(|saved| removed.cursor(saved));
    build.result.cluster = build.result.cluster.and_then(|cell| removed.cell(cell));
    Ok(build.result)
}
