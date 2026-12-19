use super::*;

pub(super) struct Reflow {
    pub rows: VecDeque<Row>,
    pub cursor: CursorAnchor,
    pub cursor_retained: bool,
    pub saved_cursor: Option<CursorAnchor>,
    pub cluster: Option<CellAnchor>,
    pub(super) terminal: RecordingBuffer,
    pub(super) terminal_spacing: TerminalSpacing,
    pub(super) terminal_last_line: Option<i64>,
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
// scrollback. Keep only the three possible continuations until we know
// whether that gap ends in a glyph, a format mark, or a hard break.
#[derive(Default)]
struct RetiredPrefix {
    end: Option<RowContinuation>,
    graphic: Option<RowContinuation>,
    format: Option<RowContinuation>,
}

impl RetiredPrefix {
    fn before(&self, row: &Row) -> Option<RowContinuation> {
        match row.history_start() {
            HistoryTail::End => self.end,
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
                cursor: CursorAnchor::default(),
                cursor_retained: true,
                saved_cursor: None,
                cluster: None,
                terminal: RecordingBuffer::new(),
                terminal_spacing: TerminalSpacing::default(),
                terminal_last_line: model.terminal_last_line,
            },
            placed: 0,
            current: Row::new(0, 0),
            next: 0,
            content_columns: 0,
            retain_erased_rows: false,
            erased_wrap_end: false,
            // A cursor can keep an empty continuation visible. Include it
            // in the capacity preview as well as the actual layout.
            cursors: [
                Some(CursorProjection::new(active, model.auto_wrap)),
                model.saved_resize_position().map(|saved| CursorProjection::new(saved, model.saved.normal.auto_wrap)),
            ],
        }
    }

    fn start_line(&mut self, first: &Row, source_start: usize) {
        if self.preview.is_some() { return; }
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
            // Keep the gap before later content for as long as this row wraps.
            self.current.display_wrap_columns = self.next as u16;
            let trimmed_glyph_fills_row = self.current.cells.first().map_or(false, |head| head.width as usize == self.columns)
                && self.current.cells.get(self.columns - 1).map_or(false, |tail| tail.trimmed_wide_wrap());
            // Preserve the display extent of a partially erased wrap.
            // Trailing padding stays outside history until more text follows.
            self.current.wrapped_columns = if trimmed_glyph_fills_row { 0 }
                else if self.erased_wrap_end && self.current.has_text_content() { self.next as u16 }
                else { self.content_columns as u16 };
        }
        self.current.soft = soft;
        // Only the line identity is known until wrap padding is classified.
        let mut next = if soft { Row::new(next_row_id(), self.columns) } else { Row::new(0, 0) };
        if soft { next.logical = self.current.logical; }
        self.result
            .rows
            .push_back(std::mem::replace(&mut self.current, next));
        if self.result.rows.len() > self.model.retained {
            let mut expired = self.result.rows.pop_front().unwrap();
            self.retired_prefix.retire(&mut expired);
            if self.model.recording_terminal() && (self.result.terminal_spacing.line.is_some() || expired.terminal_pending().1 != 0) {
                let line = expired.logical.id;
                Model::collect_terminal_row(&mut expired, line, &mut self.result.terminal,
                    &mut self.result.terminal_last_line, &mut self.result.terminal_spacing, TerminalCapture::SUBMIT);
            }
        }
    }

    fn copy_format(&mut self, column: usize, mark: &FormatView, flags: u8) -> Result<(), i32> {
        if let Some(preview) = &mut self.preview {
            preview.run.push(column);
            if preview.run.count > MAX_FORMATS_PER_COLUMN { return Err(RESOURCE); }
            return Ok(());
        }
        // A positioned mark at the projected row's start still owns its
        // earlier columns. Preserve that origin through a local ICH/DCH pair.
        let flags = if column == 0 && flags & POSITIONED_FORMAT != 0 { flags | PROJECTED_FORMAT_ANCHOR }
            else if flags & SHIFTED_FORMAT_ANCHOR != 0 { flags }
            else { flags & !PROJECTED_FORMAT_ANCHOR };
        self.current.add_format(column, mark.revision, flags)?;
        Ok(())
    }

    fn copy_row(&mut self, row: &Row, source_row: usize, following: Option<&Row>,
        continues: bool, display_before_format: bool, previous_wrap: Option<usize>, last_graphic: usize,
    ) -> Result<(), i32> {
        #[cfg(test)]
        recording_work::visit(&recording_work::REFLOW);
        let mut recorded_wrap_padding = row.omitted_wrap_padding();
        let projects_promoted_suffix = row.promoted_wrap_padding();
        let stable_projection = row.wrap_padding_flags & STABLE_WRAP_PROJECTION != 0
            || row.soft && projects_promoted_suffix && self.source_columns == usize::from(row.reflow_padding_width)
                && row.reflow_padding_width != 0;
        if projects_promoted_suffix && !stable_projection {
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
            // A leading mark cannot terminate an interior gap spanning
            // this fragment and the retained columns of its continuation.
            let gap_continues = padding.start == 0 && row.soft && row.wrapped_columns == padding.end
                && following.map_or(false, |next| next.trimmed_wrap_padding()
                    && (!next.cells.is_empty() || next.soft && next.wrapped_columns != 0));
            let positioned_mark = row.format_views().iter().enumerate()
                .filter(|&(index, mark)| row.format_flags(index) & POSITIONED_FORMAT != 0
                    && mark.column >= u32::from(padding.start) && mark.column <= u32::from(padding.end))
                .map(|(_, mark)| mark.column as u16).max();
            let trailing_mark = positioned_mark.filter(|&mark| mark != 0 || !gap_continues)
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
        // On the next wrap a promoted run can straddle the last body
        // column. Its suffix is display geometry even when the prefix is due.
        let only_promoted_spaces = projects_promoted_suffix && recorded_wrap_padding.is_empty()
            && usize::from(row.reflow_padding_width) == self.source_columns
            && row.cells.iter().skip(usize::from(row.recorded_wrap_padding.start)).all(|cell| cell.width == 0);
        let projected_padding = row.reflow_padding_width != 0 && !recorded_wrap_padding.is_empty();
        let original_width = projected_padding && usize::from(row.reflow_padding_width) == self.columns;
        let live_end = row.recording_end(false);
        let content_end = if row.soft && !display_before_format {
            live_end.max(usize::from(row.wrapped_columns))
        } else { live_end };
        // A later glyph can anchor an erased interval across several rows.
        // A trailing format alone still uses the recording projection.
        let history_end = if source_row < last_graphic { row.history_columns() }
            else { row.graphics.extent() };
        let last_input_space = projects_promoted_suffix && live_end > 0 && row.cells.get(live_end - 1)
            .map_or(false, |cell| cell.width == 1 && row.text(*cell) == [32]);
        // An erased narrowed prefix can precede padding carried by the
        // following row. Keep its display columns without recording them.
        let erased_before_padding = row.soft && continues && row.trimmed_wrap_padding() && live_end == 0
            && !row.cells.is_empty()
            && row.recorded_wrap_padding.is_empty()
            && following.map_or(false, |next| next.trimmed_wrap_padding()
                && next.recorded_wrap_padding.start == 0 && !next.recorded_wrap_padding.is_empty()
                && next.format_views().is_empty()
                && !next.cells.iter().find(|cell| cell.width > 0)
                    .map_or(false, |cell| cell.width == 1 && next.text(*cell) == [32]));
        let omitted_padding = if erased_before_padding {
            0..usize::from(row.wrapped_columns)
        } else { 0..0 };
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
            content_end.max(if projected_padding || row.promoted_wrap_padding() {
                usize::from(row.recorded_wrap_padding.end.max(recorded_wrap_padding.end))
            } else { 0 })
        } else { row.cells.len().max(content_end) };
        // The margin belongs to the outgoing row even if the glyph that
        // caused the early wrap has since been erased.
        let wide_margin = usize::from(row.display_wrap_columns) + 1 == self.source_columns
            && live_end <= usize::from(row.display_wrap_columns)
            && following.is_some();
        let columns = if source_row < last_graphic && row.has_interior_wrap() { history_end }
            else if wide_margin && logical_columns > usize::from(row.display_wrap_columns) { usize::from(row.display_wrap_columns) }
            else if row.soft { logical_columns.max(usize::from(row.display_wrap_columns)) } else { logical_columns };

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
                if self.preview.is_none() && width == 2 && row.cells[column + 1].trimmed_wide_wrap() && self.next + 1 == self.columns {
                    self.current.promote_wrap_padding(self.columns, true);
                }
                self.finish(true);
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
            if stable_projection { self.current.wrap_padding_flags |= STABLE_WRAP_PROJECTION; }
            if row.trimmed_wrap_padding() { self.current.wrap_padding_flags |= TRIMMED_PADDING; }
            if row.trimmed_wrap_padding() && self.current.reflow_padding_width == 0 {
                self.current.reflow_padding_width = if row.reflow_padding_width != 0 {
                    row.reflow_padding_width
                } else {
                    self.source_columns as u16
                };
            }
            // Keep physical padding at its own column. Extending an earlier
            // omitted range could swallow a separate run of received spaces.
            while tabs.first().map_or(false, |tab| usize::from(tab.end) <= column) {
                tabs = &tabs[1..];
            }
            let tab_column = tabs.first().map_or(false, |tab| usize::from(tab.start) <= column);
            let display_only = cell.blank.display_only() || column >= logical_columns
                || display_before_format && column >= content_end
                || stable_projection && row.soft && column >= content_end && !tab_column
                || projects_promoted_suffix && row.soft && column >= content_end && column >= live_end
                    && last_input_space && row.recorded_wrap_padding.contains(&(column as u16));
            let keeps_trimmed_padding = row.trimmed_wrap_padding() && recorded_wrap_padding.contains(&(column as u16))
                || omitted_padding.contains(&column);
            if cell.width == 0 {
                // Promoted columns take part in the current spelling but
                // can become padding again if the continuation is restored.
                let reprojects_suffix = row.soft && row.promoted_wrap_padding()
                    && column >= content_end;
                if reprojects_suffix && row.recorded_wrap_padding.contains(&(column as u16)) {
                    if self.current.promoted_wrap_padding() && only_promoted_spaces
                        && usize::from(row.recorded_wrap_padding.start) < content_end {
                        // Keep the preceding body columns and omit only the tail.
                        self.current.set_promoted_wrap_padding(false);
                        self.current.recorded_wrap_padding = self.next as u16..self.next as u16;
                    }
                    // The tail still occupies screen columns, but it comes
                    // after the inserted text and was never received.
                    if self.current.recorded_wrap_padding.is_empty() {
                        self.current.recorded_wrap_padding.start = self.next as u16;
                    }
                    self.current.recorded_wrap_padding.end = self.next as u16 + 1;
                }
                let promoted = row.promoted_wrap_padding() && row.recorded_wrap_padding.contains(&(column as u16))
                    && !reprojects_suffix
                    && (recorded_wrap_padding.is_empty() || column < usize::from(recorded_wrap_padding.start)
                        && row.tabs.is_empty()
                        && row.format_views().iter().any(|mark| (mark.column as usize) < usize::from(recorded_wrap_padding.start))
                        && row.cells.get(usize::from(recorded_wrap_padding.start).saturating_sub(1)).map_or(false, |cell| cell.anchors_wrap_padding)
                        && self.next + usize::from(recorded_wrap_padding.start) - column >= self.columns);
                if promoted && (self.current.recorded_wrap_padding.is_empty() || self.current.promoted_wrap_padding()) {
                    if self.current.recorded_wrap_padding.is_empty() {
                        self.current.recorded_wrap_padding.start = self.next as u16;
                    }
                    self.current.recorded_wrap_padding.end = self.next as u16 + 1;
                    self.current.set_promoted_wrap_padding(true);
                }
                // Display columns past a terminal mark keep its physical wrap,
                // but must not extend an earlier omitted range across the mark.
                let past_mark = row.soft && !continues && column >= content_end && !row.format_views().is_empty()
                    && !self.current.recorded_wrap_padding.is_empty() && usize::from(self.current.recorded_wrap_padding.end) < self.next;
                if !display_only && !past_mark && (keeps_trimmed_padding || !original_width
                    && recorded_wrap_padding.contains(&(column as u16)))
                {
                    if self.current.recorded_wrap_padding.is_empty() {
                        self.current.recorded_wrap_padding.start = self.next as u16;
                    }
                    self.current.recorded_wrap_padding.end = self.next as u16 + 1;
                    if projected_padding {
                        self.current.reflow_padding_width = row.reflow_padding_width;
                    }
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
            let past_wrap = cell.blank.beyond_wrap() || row.soft && row.trimmed_wrap_padding()
                && column >= usize::from(row.wrapped_columns) && column < usize::from(row.display_wrap_columns);
            if cell.width > 0 {
                self.current.write(
                    self.next,
                    row.text(cell),
                    width,
                    cell.style(),
                    cell.revision,
                )?;
                if width == 2 {
                    let source = row.cells[column + 1];
                    let target = &mut self.current.cells[self.next + 1];
                    target.origin = source.origin;
                    target.blank = source.blank;
                    target.glyph_flags = source.glyph_flags;
                    if row.soft && row.trimmed_wrap_padding()
                        && row.wrapped_columns == 0 && column == 0 && width == self.source_columns { target.mark_trimmed_wide_wrap(); }
                }
            } else if origin != CellOrigin::Ordinary || display_only || past_wrap || cell.blank.erased() || cell.style() != Style::default() || cell.revision != 0 {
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
                if open_tab_tail && row.soft && column >= live_end && cell.width == 0 {
                    target.blank.remember_tab_tail();
                }
                if past_wrap { target.blank.remember_wrap(); }
                target.blank.set_display_only(display_only);
                if cell.width == 0 && cell.blank.wide_tab_tail() {
                    self.current.wrap_padding_flags |= HAS_ERASED_WIDE_TAB_TAIL;
                    if cell.blank.before_mark() { self.current.graphics.remember_erase_at_mark(); }
                }
                if cell.width == 0 && !row.promoted_wrap_padding()
                    && (recorded_wrap_padding.contains(&(column as u16)) || omitted_padding.contains(&column)) {
                    received_space_before = false;
                }
                // A visible item moved past received spaces still owns that
                // interval at its new column, including inside a new fragment.
                // Tab projections keep their separate original-slot geometry.
                let moved_position = received_space_before && row.tabs.is_empty() && !unpositioned_mark
                    && cell.width > 0 && row.text(cell) != [32];
                self.current.cells[self.next].glyph_flags = cell.glyph_flags;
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
                if row.positioned_wrap_anchors.promotes_previous() && cell.width > 0
                    && cell.anchors_wrap_padding && row.text(cell) == [32]
                {
                    self.current.positioned_wrap_anchors.set_promotes_previous(true);
                }
            }
            self.next = next_column;
            // Erased wrap boundaries preserve cursor geometry only.
            // They must not extend the logical line with synthetic spaces.
            if !continues && column >= history_end && (keep_end || row.erased_wrap() && column >= live_end || self.erased_wrap_end) {
                self.current.state |= ERASED_WRAP;
            } else if column < history_end || !display_only && (cell.width != 0 || !keeps_trimmed_padding) && column < content_end {
                self.content_columns = self.next;
            }
        }
        for (index, mark) in marks {
            self.copy_format(self.next, mark, row.format_flags(index))?;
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
    let mut rows = model.history.iter().chain(screen).enumerate().peekable();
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
        let mut previous_wrap = None;
        let mut break_revision = 0;
        while let Some((index, row)) = rows.next() {
            let following = rows.peek().filter(|_| row.soft).map(|(_, next)| *next);
            let continues = index < last_anchor;
            build.copy_row(row, index, following, continues, !continues && index < last_content, previous_wrap, last_graphic)?;
            previous_wrap = Some(usize::from(row.display_wrap_columns));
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
    for row in &mut build.result.rows {
        row.refresh_plain();
        normalize_row(row, &mut prior);
    }
    // Cursor operations can address a row that has yet to be materialized.
    let materialized = model.history.len() + screen.len();
    for cursor in build.cursors.iter_mut().flatten() {
        if cursor.source.row >= materialized {
            cursor.place(build.placed + cursor.source.row - materialized, cursor.source.column, false);
        }
    }
    let retired = build.placed - build.result.rows.len();
    let [active, saved_cursor] = build.cursors.map(|cursor| cursor.and_then(|cursor| cursor.mapped));
    let active = active.ok_or(5)?;
    build.result.cursor_retained = active.row >= retired;
    build.result.cursor = CursorAnchor { row: active.row.saturating_sub(retired), ..active };
    let map_retained = |saved: Option<CursorAnchor>| saved.filter(|saved| saved.row >= retired)
        .map(|saved| CursorAnchor { row: saved.row - retired, ..saved });
    build.result.saved_cursor = map_retained(saved_cursor);
    build.result.cluster = build.result.cluster.and_then(|mut cluster| {
        cluster.row = cluster.row.checked_sub(retired)?;
        Some(cluster)
    });
    Ok(build.result)
}
