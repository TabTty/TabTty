use super::*;
use std::collections::HashMap;

pub(super) struct Reflow {
    pub rows: VecDeque<Row>,
    pub cursor: CursorAnchor,
    pub cursor_retained: bool,
    pub saved_position: Option<CursorAnchor>,
    pub saved_cursor: Option<CursorAnchor>,
    pub cluster: Option<CellAnchor>,
    pub position: RecordedPosition,
    pub(super) text: RecordingBuffer,
    pub(super) terminal: RecordingBuffer,
    pub(super) terminal_spacing: TerminalSpacing,
    pub(super) terminal_last_line: Option<i64>,
}

pub(super) struct Cursors {
    pub active: CursorAnchor,
    pub auto_wrap: bool,
    pub saved_position: Option<CursorAnchor>,
    pub saved_cursor: Option<CursorAnchor>,
    pub saved_auto_wrap: bool,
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
        (self.mapped.is_none() && source_row == self.source.row).then(|| {
            self.source.column + usize::from(self.source.wrap_pending && self.auto_wrap)
        })
    }

    fn place(&mut self, row: usize, column: usize, wrap_pending: bool) {
        self.mapped = Some(CursorAnchor { row, column, wrap_pending });
    }

    fn place_on_row(&mut self, row: usize, column: usize, width: usize) {
        let wrap_pending = self.auto_wrap && column == width;
        self.place(row, column - usize::from(wrap_pending), wrap_pending);
    }
}

enum RowEnd<'a> {
    Wrap { next: RecordingPoint },
    RecordingSplit { source: &'a Row, following: &'a Row, next: RecordingPoint },
    LogicalLine { source: &'a Row, recording: &'a RecordingLine },
}

enum LineRevision {
    Content,
    TabSpelling(std::ops::Range<usize>),
}

struct ProjectedScope {
    id: usize,
    columns: Range<usize>,
    continues: bool,
    tab_spelling: Option<RecordingScope>,
    reopened: bool,
    revised: bool,
}

impl ProjectedScope {
    fn trim_retiring_padding(&self, row: &mut Row) {
        if !self.continues && self.columns.contains(&usize::from(row.wrapped_columns.saturating_sub(1))) {
            // Display wrapping can extend past the last received cell.
            row.wrapped_columns = 0;
        }
    }

    fn reopen_on(&mut self, row: &mut Row) {
        row.reopen_recording_columns(std::slice::from_ref(&self.columns));
        self.reopened = true;
    }
}

struct RetiringRow {
    index: usize,
    row: Row,
    prepared: bool,
}

struct SourceScope {
    state: ScopeState,
    tail: Option<RecordingPoint>,
    trim_padding: bool,
}

struct ScopeProjection {
    source: VecDeque<SourceScope>,
    id: usize,
    column: usize,
    revised: Vec<ProjectedScope>,
    shortened: Vec<Range<usize>>,
}

impl ScopeProjection {
    fn close_columns(&mut self, end: usize, scope: &SourceScope, next: Option<RecordingPoint>) {
        if self.column >= end { return; }
        if scope.state.shortened {
            self.shortened.push(self.column..end);
        } else if scope.state.revised || scope.state.may_change_tab_spelling() || scope.trim_padding {
            self.revised.push(ProjectedScope {
                id: self.id,
                columns: self.column..end,
                continues: scope.tail.zip(next).map_or(false, |(tail, next)| tail > next),
                tab_spelling: scope.state.may_change_tab_spelling().then(|| scope.state.columns.clone()),
                reopened: false,
                revised: scope.state.revised,
            });
        }
    }

    fn advance(&mut self, source: RecordingPoint, column: usize) {
        while self.source.front().map_or(false, |scope| scope.state.columns.end <= source) {
            let scope = self.source.pop_front().unwrap();
            self.close_columns(column, &scope, None);
            self.id += 1;
            self.column = column;
        }
    }

    fn finish_row(&mut self, next: Option<RecordingPoint>) -> (Vec<ProjectedScope>, Vec<Range<usize>>) {
        if let Some(scope) = self.source.pop_front() {
            self.close_columns(usize::MAX, &scope, next);
            self.source.push_front(scope);
        }
        self.column = 0;
        (std::mem::take(&mut self.revised), std::mem::take(&mut self.shortened))
    }
}

struct Builder<'a> {
    model: &'a Model,
    source_screen: &'a VecDeque<Row>,
    source_cluster: Option<CellAnchor>,
    columns: usize,
    result: Reflow,
    placed: usize,
    current: Row,
    next: usize,
    content_columns: usize,
    revised_lines: VecDeque<(usize, LineRevision)>,
    scoped_rows: VecDeque<(usize, Vec<ProjectedScope>)>,
    scopes: Option<ScopeProjection>,
    next_scope_id: usize,
    replay_scope: Option<usize>,
    resolved_tab_scope: Option<(usize, bool)>,
    retiring_rows: VecDeque<RetiringRow>,
    line_start: usize,
    line_finalized: bool,
    last_submission_end: SubmissionEnd,
    saw_submission_join: bool,
    replay_current: bool,
    restored: Option<RestoredPrefix>,
    tracks_shifts: bool,
    cursors: [Option<CursorProjection>; 3],
}

impl<'a> Builder<'a> {
    fn new(model: &'a Model, source_screen: &'a VecDeque<Row>, source_cluster: Option<CellAnchor>, columns: usize, cursors: Cursors) -> Self {
        Self {
            model,
            source_screen,
            source_cluster,
            columns,
            result: Reflow {
                rows: VecDeque::new(),
                cursor: CursorAnchor { row: 0, column: 0, wrap_pending: false },
                cursor_retained: true,
                saved_position: None,
                saved_cursor: None,
                cluster: None,
                position: model.position.clone(),
                text: RecordingBuffer::new(),
                terminal: RecordingBuffer::new(),
                terminal_spacing: TerminalSpacing::default(),
                terminal_last_line: model.terminal_last_line,
            },
            placed: 0,
            current: Row::new(0, 0),
            next: 0,
            content_columns: 0,
            revised_lines: VecDeque::new(),
            scoped_rows: VecDeque::new(),
            scopes: None,
            next_scope_id: 0,
            replay_scope: None,
            resolved_tab_scope: None,
            retiring_rows: VecDeque::new(),
            line_start: 0,
            line_finalized: false,
            last_submission_end: SubmissionEnd::None,
            saw_submission_join: false,
            replay_current: false,
            restored: None,
            tracks_shifts: false,
            cursors: [
                Some(CursorProjection::new(cursors.active, cursors.auto_wrap)),
                // Keep the saved insertion position independent of live autowrap.
                // Restoration decides whether to activate delayed wrap at the edge.
                cursors.saved_position.map(|saved| CursorProjection::new(saved, true)),
                cursors.saved_cursor.map(|saved| CursorProjection::new(saved, cursors.saved_auto_wrap)),
            ],
        }
    }

    fn start_line(&mut self, first: &Row, source_start: usize, recording: &RecordingLine, scopes: Vec<SourceScope>) {
        self.line_start = self.placed;
        self.line_finalized = recording.finalized;
        self.last_submission_end = SubmissionEnd::None;
        self.saw_submission_join = false;
        self.replay_current = false;
        let id = self.next_scope_id;
        self.next_scope_id += scopes.len();
        self.scopes = (!scopes.is_empty()).then(|| ScopeProjection {
            source: scopes.into(), id, column: 0, revised: Vec::new(), shortened: Vec::new(),
        });
        self.restored = recording.restored.clone();
        self.tracks_shifts = recording.tracks_shifts && self.restored.is_none();
        if self.model.logging.unwrap_or(0) & 2 != 0 && self.scopes.is_none() {
            if recording.revised {
                self.revised_lines.push_back((self.line_start, LineRevision::Content));
            } else if recording.tab_shapes_changed {
                let source = source_start..source_start + recording.rows;
                self.revised_lines.push_back((self.line_start, LineRevision::TabSpelling(source)));
            }
        }
        self.current = Row::new(first.id, self.columns);
        if source_start == 0 {
            self.current.logical = first.logical;
        }
        self.current.revision = first.revision + 1;
        self.current.excluded = first.excluded;
    }

    fn replays_expired_line(&mut self, index: usize) -> bool {
        if self.revised_lines.front().map(|(at, _)| *at) != Some(index) {
            return false;
        }
        match self.revised_lines.pop_front().unwrap().1 {
            LineRevision::Content => true,
            LineRevision::TabSpelling(source) => {
                let context = RecordingContext { position: &self.result.position, ..self.model.recording_context() };
                let archived = self.model.history.len();
                let rows = source.map(|index| {
                    if index < archived { &self.model.history[index] } else { &self.source_screen[index - archived] }
                });
                RecordingLine::inspect(rows, Some(context)).revised
            }
        }
    }

    fn prepare_expired_scopes(&mut self, index: usize, expired: &mut Row) {
        if self.scoped_rows.front().map_or(true, |(at, _)| *at != index) { return; }
        let (_, scopes) = self.scoped_rows.pop_front().unwrap();
        let mut continued = None;
        let last_tab = scopes.iter().rposition(|scope| !scope.reopened && scope.tab_spelling.is_some()
            && self.resolved_tab_scope.map_or(true, |(id, _)| id != scope.id));
        let mut position = last_tab.map(|_| self.result.position.clone());
        let mut tabs = TextTabs::default();
        let mut previous = 0;
        let mut columns = Vec::new();
        let mut matched = None;
        for (at, scope) in scopes.into_iter().enumerate() {
            if !scope.revised && scope.tab_spelling.is_none() {
                scope.trim_retiring_padding(expired);
                continue;
            }
            if let Some(position) = &mut position {
                let mut encoder = TextEncoder { position, unicode: &self.model.unicode,
                    ambiguous: self.model.ambiguous, output: None };
                expired.write_recording_columns(expired.recording_end(true), previous..scope.columns.start,
                    true, &mut tabs, &mut encoder);
            }
            let already_resolved = self.resolved_tab_scope.map_or(false, |(id, _)| id == scope.id);
            let revised = if let Some(source) = scope.tab_spelling.clone().filter(|_| !scope.reopened) {
                let revised = match self.resolved_tab_scope {
                    Some((id, revised)) if id == scope.id => revised,
                    _ => {
                        let archived = self.model.history.len();
                        let row_at = |index| {
                            if index < archived { &self.model.history[index] } else { &self.source_screen[index - archived] }
                        };
                        let mut source = inspect_recording_scope(source, row_at);
                        let context = RecordingContext { position: position.as_ref().unwrap(), ..self.model.recording_context() };
                        resolve_scope_tab_spelling(&mut source, row_at, context);
                        self.resolved_tab_scope = Some((scope.id, source.revised));
                        source.revised
                    }
                };
                revised
            } else {
                true
            };
            if Some(at) == last_tab { position = None; }
            if let Some(position) = &mut position {
                let mut encoder = TextEncoder { position, unicode: &self.model.unicode,
                    ambiguous: self.model.ambiguous, output: None };
                expired.write_recording_columns(expired.recording_end(scope.continues), scope.columns.clone(),
                    !revised || scope.reopened, &mut tabs, &mut encoder);
            }
            previous = scope.columns.end;
            if !revised {
                if !already_resolved {
                    expired.accept_recording_tab_spelling(scope.columns.clone());
                    if scope.columns.end == usize::MAX { matched = Some(scope.id); }
                }
                continue;
            }
            scope.trim_retiring_padding(expired);
            if scope.reopened { continue; }
            if scope.columns.end == usize::MAX && expired.recording_continues()
                && expired.has_retiring_text_in_scope(scope.columns.clone(), true)
            {
                continued = Some(scope.id);
            }
            columns.push(scope.columns);
        }
        if !columns.is_empty() { expired.reopen_recording_columns(&columns); }

        // Only the last revised record can continue past the evicted row.
        // Leave all other saved snapshots available for a possible redraw.
        if let Some(id) = continued.or(matched) {
            let revise = continued.is_some();
            if revise { self.replay_scope = Some(id); }
            let queued = self.retiring_rows.len();
            for (at, ranges) in &mut self.scoped_rows {
                let scope = match ranges.first_mut() {
                    Some(scope) if scope.id == id => scope,
                    _ => break,
                };
                let offset = *at - index - 1;
                let row = if offset < queued {
                    &mut self.retiring_rows[offset].row
                } else {
                    &mut self.result.rows[offset - queued]
                };
                if revise {
                    scope.reopen_on(row);
                } else {
                    row.accept_recording_tab_spelling(scope.columns.clone());
                }
                if ranges.len() > 1 { break; }
            }
        }
    }

    fn finish(&mut self, end: RowEnd<'_>) {
        let (recording, empty_boundary, carry_finalization) = match end {
            RowEnd::Wrap { .. } | RowEnd::RecordingSplit { .. } => (None, false, false),
            RowEnd::LogicalLine { source, recording } => {
                let empty = !recording.revised && source.submitted.as_ref().map_or(false, |prior| prior.text.is_empty());
                let empty_finalized_end = source.submitted.as_ref().map_or(false, |prior| {
                    prior.column_end() == 0 && prior.end_kind.finalized()
                        && (!recording.has_detached_join || !source.has_text_content()
                            && self.last_submission_end != SubmissionEnd::ContinuedFlush)
                });
                // A separately flushed neighbor remains open even when
                // display-only fragments follow its submitted text.
                let finalizes_tail = self.last_submission_end.finalized() && !self.last_submission_end.leads_fragment()
                    || self.last_submission_end == SubmissionEnd::None && !self.saw_submission_join;
                (Some(recording), empty, empty_finalized_end || finalizes_tail)
            }
        };
        let soft = matches!(end, RowEnd::Wrap { .. });
        if let RowEnd::LogicalLine { source, .. } | RowEnd::RecordingSplit { source, .. } = end {
            if !source.soft && source.recording_continues() {
                self.current.state |= ROW_RECORDING_CONTINUATION
                    | (source.state & (ROW_PENDING_RECORDING_SPLIT | ROW_RECORDING_BREAK));
                if source.split_recording.as_ref().map_or(false, |split| split.split_after_scroll) {
                    self.current.split_recording.get_or_insert_with(Box::default).split_after_scroll = true;
                }
                let unwrapped_tail = if source.state & ROW_PENDING_RECORDING_SPLIT != 0 {
                    source.recording_end(true).saturating_sub(usize::from(source.wrapped_columns))
                } else { 0 };
                self.current.wrapped_columns = self.content_columns.saturating_sub(unwrapped_tail) as u16;
            }
        }
        if soft {
            // Keep the gap before later content for as long as this row wraps.
            self.current.display_wrap_columns = self.next as u16;
            let trimmed_glyph_fills_row = self.current.cells.first().map_or(false, |head| head.width as usize == self.columns)
                && self.current.cells.get(self.columns - 1).map_or(false, |tail| tail.trimmed_wide_wrap());
            self.current.wrapped_columns = if trimmed_glyph_fills_row { 0 } else { self.content_columns as u16 };
            // Keep the scope available to compare a pending middle against
            // the saved spans on either side after it wraps.
            let keeps_join = self.scopes.as_ref().and_then(|projection| projection.source.front())
                .map_or(false, |scope| !scope.state.revised && scope.state.pending)
                && self.current.submitted.as_ref().map_or(false, |prior| {
                    prior.recording_joins_from(self.content_columns).next() == Some((self.content_columns, true))
                });
            if !keeps_join {
                self.current.promote_submission_join(self.content_columns);
            }
        }
        self.current.soft = soft;
        self.current.refresh_plain();
        let continuation = self.current.continuation();
        if carry_finalization && recording.map_or(false, |line| line.finalized) && !self.replay_current {
            self.current.submitted.get_or_insert_with(RecordedRow::default).finalized = true;
        }
        // A display-only fragment can have no text bytes of its own while
        // still belonging to a finalized line. Later edits must see that
        // submission when deciding whether to replay the whole line.
        let submitted_empty = empty_boundary || self.restored.is_some()
            || self.line_finalized && !self.replay_current;
        self.carry_recording(submitted_empty);
        if let RowEnd::LogicalLine { source, .. } = end {
            if source.split_edits().iter().any(|edit| edit.empty_baseline) && !source.finalized_recording() {
                // A neighbouring blank may have received CRLF while this
                // new suffix remains unsubmitted.
                if let Some(prior) = &mut self.current.submitted {
                    prior.finalized = false;
                    if prior.end_kind.finalized() { prior.end_kind = SubmissionEnd::None; }
                }
            }
            // A matching empty body after reflow may still owe its first CRLF.
            if source.split_body().is_some() && !source.finalized_recording()
                && !source.has_text_content() && !self.current.has_text_content() {
                if let Some(prior) = &mut self.current.submitted { prior.finalized = false; }
            }
            if source.submitted.as_ref().map_or(false, |prior| prior.fragment_end == FragmentEnd::Independent) {
                if let Some(prior) = &mut self.current.submitted {
                    prior.fragment_end = FragmentEnd::Independent;
                }
            }
        }
        if let Some(scopes) = &mut self.scopes {
            let next = match end {
                RowEnd::Wrap { next } | RowEnd::RecordingSplit { next, .. } => Some(next),
                _ => None,
            };
            let (mut columns, shortened) = scopes.finish_row(next);
            if !shortened.is_empty() {
                // A deleted fragment cannot reappear through a width change.
                self.current.reopen_recording_columns(&shortened);
            }
            if let Some(scope) = columns.first_mut().filter(|scope| Some(scope.id) == self.replay_scope) {
                scope.reopen_on(&mut self.current);
            }
            if let Some((id, false)) = self.resolved_tab_scope {
                if let Some(scope) = columns.first().filter(|scope| scope.id == id) {
                    self.current.accept_recording_tab_spelling(scope.columns.clone());
                }
            }
            if !columns.is_empty() {
                self.scoped_rows.push_back((self.placed, columns));
            }
        }
        let mut next = match end {
            RowEnd::Wrap { .. } => Row::new(next_row_id(), self.columns),
            RowEnd::RecordingSplit { following, .. } => {
                let mut row = Row::new(following.id, self.columns);
                row.revision = following.revision + 1;
                row
            }
            RowEnd::LogicalLine { .. } => Row::new(0, 0),
        };
        next.start_after(continuation);
        next.excluded = self.current.excluded;
        self.result
            .rows
            .push_back(std::mem::replace(&mut self.current, next));
        self.placed += 1;
        self.next = 0;
        self.content_columns = 0;
        if self.result.rows.len() > self.model.retained {
            let mut expired = self.result.rows.pop_front().unwrap();
            if self.model.logging.unwrap_or(0) & 1 != 0 && (self.result.terminal_spacing.line.is_some() || expired.terminal_pending().1 != 0) {
                let line = expired.logical.id;
                Model::collect_terminal_row(&mut expired, line, &mut self.result.terminal,
                    &mut self.result.terminal_last_line, &mut self.result.terminal_spacing, false, true, false);
            }
            let expired_at = self.placed - self.result.rows.len() - 1;
            if self.replays_expired_line(expired_at) {
                self.replay_current = expired_at == self.line_start;
                expired.reset_submission();
                let mut continues = expired.soft;
                for row in &mut self.result.rows {
                    if !continues { break; }
                    row.reset_submission();
                    continues = row.soft;
                }
            }
            let line_ended = !expired.soft && !expired.recording_continues();
            self.retiring_rows.push_back(RetiringRow { index: expired_at, row: expired, prepared: false });
            self.write_retiring_rows(line_ended);
        }
    }

    fn write_retiring_row(&mut self, row: &mut Row, tabs: &mut TextTabs) {
        let continues = row.recording_continues();
        record_retirement(
            row,
            continues,
            self.model.logging,
            &mut self.result.text,
            &mut self.result.position,
            &self.model.unicode,
            self.model.ambiguous,
            tabs,
        );
    }

    fn write_retiring_rows(&mut self, finish: bool) {
        while let Some(mut first) = self.retiring_rows.pop_front() {
            if !first.prepared {
                // Decide TAB spelling only after earlier queued rows have
                // advanced the actual recording position.
                self.prepare_expired_scopes(first.index, &mut first.row);
                first.prepared = true;
            }
            let end = first.row.recording_end(true);
            let mut tabs = TextTabs::default();
            if let Some(tab) = first.row.trailing_split_tab(end, false) {
                // Join only fragments that have all been evicted. A TAB is
                // at most eight columns, so the look-ahead stays bounded.
                let following = self.retiring_rows.iter().map(|next| &next.row);
                tabs.joined = first.row.split_tab_to_join(end, following, false);
                let remaining = usize::from(tab.width - (tab.end - tab.start));
                if tabs.joined.is_none() && !finish && self.retiring_rows.len() < remaining {
                    self.retiring_rows.push_front(first);
                    break;
                }
            }
            self.write_retiring_row(&mut first.row, &mut tabs);
            if !self.result.text.refused {
                for following in &mut self.retiring_rows {
                    if tabs.remaining == 0 { break; }
                    following.row.cover_retired_tab(&mut tabs.remaining);
                }
            }
        }
    }

    fn carry_recording(&mut self, submitted_empty: bool) {
        let end = self.current.recording_end(self.current.recording_continues());
        if submitted_empty && end == 0 && self.current.format_views().is_empty() && self.current.submitted.is_none() {
            self.current.submitted = Some(RecordedRow::default());
        }
        if let Some(prior) = &self.current.submitted {
            let comparison = prior.compare(self.current.items(end));
            let unchanged = !comparison.revised && !comparison.displaced_pending
                && !comparison.tab_shapes_changed
                && !(prior.finalized && comparison.pending);
            let prior = self.current.submitted.as_mut().unwrap();
            prior.complete = !comparison.pending && !comparison.tab_shapes_changed;
            if unchanged {
                self.current.accept_submission();
            }
        }
    }

    fn copy_submitted(&mut self, column: usize, mut prior: RecordedItem<'_>) {
        if let Some(prefix) = &mut self.restored {
            prior.tab = prefix.next_tab();
        }
        if !self.replay_current {
            self.current.submitted.get_or_insert_with(RecordedRow::default)
                .push(column, prior);
        }
    }

    fn copy_submission_end(&mut self, column: usize, kind: SubmissionEnd) {
        if !self.replay_current {
            if kind != SubmissionEnd::CollapsedFormat { self.last_submission_end = kind; }
            self.current.submitted.get_or_insert_with(RecordedRow::default).remember_submission_end(column, kind);
        }
    }

    fn copy_submission_join(&mut self, column: usize, detached: bool, source: RecordingPoint) {
        if detached {
            if let Some(scopes) = &mut self.scopes {
                scopes.advance(source, column);
            }
        }
        if !self.replay_current {
            self.saw_submission_join = true;
            if detached || self.last_submission_end != SubmissionEnd::ContinuedFlush {
                self.last_submission_end = SubmissionEnd::None;
            }
            self.current.submitted.get_or_insert_with(RecordedRow::default).remember_submission_join(column, detached);
        }
    }

    fn copy_format(&mut self, column: usize, mark: &FormatView, flags: u8, recorded: bool, inherited: bool) -> Result<(), i32> {
        if self.tracks_shifts && !self.replay_current {
            self.current.shifted_submission.get_or_insert_with(Box::default);
        }
        // A positioned mark at the projected row's start still owns its
        // earlier columns. Preserve that origin through a local ICH/DCH pair.
        let flags = if column == 0 && flags & POSITIONED_FORMAT != 0 { flags | PROJECTED_FORMAT_ANCHOR }
            else if flags & SHIFTED_FORMAT_ANCHOR != 0 { flags }
            else { flags & !PROJECTED_FORMAT_ANCHOR };
        let index = self.current.add_format(column, mark.revision, flags)?;
        if let Some(columns) = &mut self.current.shifted_submission {
            columns.formats[index] = recorded;
        }
        if inherited {
            let len = self.current.format_views().len();
            let body = self.current.split_recording.get_or_insert_with(Box::default).body.get_or_insert_with(Box::default);
            body.formats.resize(len, false);
            body.formats[index] = true;
        }
        Ok(())
    }

    fn copy_row(&mut self, row: &Row, source_row: usize, recording: &RecordingLine, line_index: usize,
        following: Option<&Row>, projected_columns: impl FnOnce(usize) -> bool, copy_recording: bool,
        revision_rows: &mut HashMap<i64, Vec<(i64, i64, i64)>>,
    ) -> Result<(), i32> {
        #[cfg(test)]
        recording_work::visit(&recording_work::REFLOW);
        let has_next = following.is_some();
        self.current.excluded |= copy_recording && row.excluded;
        if copy_recording && row.shortened_submission() && self.scopes.is_none() {
            if row.inherited_scroll_revisions().is_empty() {
                self.current.mark_shortened_submission();
            } else {
                for &owner in row.inherited_scroll_revisions() {
                    self.current.inherit_scroll_revision(owner);
                }
            }
        }
        let mut recorded_wrap_padding = row.omitted_wrap_padding();
        let projects_promoted_suffix = row.promoted_wrap_padding();
        let stable_projection = row.wrap_padding_flags & STABLE_WRAP_PROJECTION != 0
            || row.soft && projects_promoted_suffix && self.model.columns == usize::from(row.reflow_padding_width)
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
            // Text that promoted an interior gap still anchors it after submission.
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
            && usize::from(row.reflow_padding_width) == self.model.columns
            && row.cells.iter().skip(usize::from(row.recorded_wrap_padding.start)).all(|cell| cell.width == 0);
        let projected_padding = row.reflow_padding_width != 0 && !recorded_wrap_padding.is_empty();
        let original_width = projected_padding && usize::from(row.reflow_padding_width) == self.columns;
        let keeps_wrap = projected_padding || row.state & ROW_RECORDING_BREAK == 0 || row.last_interior_submission_join().is_some()
            || recording.has_detached_join && row.submitted.as_ref().map_or(false, |prior| {
                prior.text.last() == Some(&u16::from(b' '))
            })
            || !row.has_text_content() && row.submitted.as_ref().map_or(false, |prior| {
                !prior.text.is_empty() && prior.text.iter().all(|&unit| unit == u16::from(b' '))
            });
        let live_end = row.recording_end(false);
        let continues = projected_columns(live_end);
        // A mark can move to the physical end of a previously empty wrap.
        // Keep that geometry while carrying forward only the columns that
        // contributed to the body on the source row.
        let display_before_format = !continues && row.recording_continues()
            && recording.last_content.map_or(false, |last| line_index < last)
            && !row.submitted.as_ref().map_or(false, |prior| {
                row.fully_submitted() && prior.column_end() > live_end
                    && prior.items_from(live_end).all(|item| item.width != 0 && item.text == [32])
            });
        let content_end = if keeps_wrap && (continues || row.recording_continues() && !display_before_format) {
            live_end.max(usize::from(row.wrapped_columns))
        } else { live_end };
        let last_input_space = projects_promoted_suffix && live_end > 0 && row.cells.get(live_end - 1)
            .map_or(false, |cell| cell.width == 1 && row.text(*cell) == [32]);
        let shifted_padding = row.state & ROW_RECORDING_BREAK != 0 && row.shifted_submission.is_some()
            && live_end < usize::from(row.wrapped_columns);
        // A trimmed wrap has display columns that carry no recorded text.
        let trimmed_wrap = row.soft && continues && row.wrapped_columns == 0 && row.submitted.as_ref()
            .map_or(false, |prior| !prior.finalized);
        // An erased narrowed prefix can precede padding carried by the
        // following row. Keep its display columns without recording them.
        let erased_before_padding = row.soft && continues && row.trimmed_wrap_padding() && live_end == 0
            && (row.submitted.as_ref().map_or(false, |prior| prior.text.iter().any(|&unit| unit != 32)) || !row.cells.is_empty())
            && row.recorded_wrap_padding.is_empty()
            && following.map_or(false, |next| next.trimmed_wrap_padding()
                && next.recorded_wrap_padding.start == 0 && !next.recorded_wrap_padding.is_empty()
                && next.format_views().is_empty()
                && !next.cells.iter().find(|cell| cell.width > 0)
                    .map_or(false, |cell| cell.width == 1 && next.text(*cell) == [32]));
        let omitted_padding = if erased_before_padding {
            0..usize::from(row.wrapped_columns)
        } else if trimmed_wrap {
            content_end..self.model.columns
        } else if shifted_padding && !original_width {
            live_end..usize::from(row.wrapped_columns)
        } else if row.soft && continues && content_end == 0 && row.has_submission() {
            // A shortened comparison can have a zero-column first fragment
            // while the erased display cells still fill that physical row.
            0..row.cells.len()
        } else { 0..0 };
        let rejoins_padding = row.has_pending_recording_split() && live_end == 0
            && self.next != 0 && self.next + usize::from(row.wrapped_columns) <= self.columns
            && recorded_wrap_padding == (0..row.wrapped_columns);
        let unshifted = if self.tracks_shifts && row.shifted_submission.is_none() {
            row.submitted.as_ref().map(|prior| prior.live_columns(row, content_end))
        } else {
            None
        };
        let source_columns = row.shifted_submission.as_deref().or(unshifted.as_ref());
        let restored = self.restored.as_ref().map(|prefix| prefix.remaining);
        let recorded = row.submitted.iter().filter(|_| copy_recording);
        // A finalized empty fragment can still delimit an edited record
        // when reflow puts the boundary inside its previous display row.
        let revised_line = recording.revised && !recording.has_detached_join;
        let revised_scope = self.scopes.as_ref().and_then(|projection| projection.source.front())
            .map_or(revised_line, |scope| scope.state.revised);
        let keeps_empty_end = !row.excluded
            && (self.last_submission_end != SubmissionEnd::ContinuedFlush || revised_scope);
        for (_, kind) in recorded.clone().filter(|_| keeps_empty_end)
            .flat_map(RecordedRow::submission_ends)
            .take_while(|&(column, _)| column == 0)
            .filter(|&(_, kind)| kind.finalized() && !kind.follows_format())
        {
            let join = self.current.submitted.as_ref().and_then(|prior| prior.recording_joins_from(self.next).next())
                .filter(|&(column, _)| column == self.next);
            let owns_empty_end = self.model.logging.unwrap_or(0) & 2 != 0 && (revised_scope
                || row.recording_continues() && !row.joins_submitted_line() && row.has_text_content());
            match join {
                // The outgoing join bounds a run of erased cells. Moving the
                // old empty-row ending into that run would reopen the entire
                // saved record when the cells occupy several rows.
                None if self.scopes.is_some() && !revised_scope && row.joins_submitted_line() && !row.has_text_content() => {}
                None if self.next != 0 && (row.joins_submitted_line() || self.scopes.is_some() && !revised_scope && row.has_text_content()) => {
                    self.copy_submission_end(self.next, SubmissionEnd::LeadingFinalized);
                }
                None => self.copy_submission_end(self.next, kind.attach()),
                Some((_, false)) if owns_empty_end => self.copy_submission_end(self.next, SubmissionEnd::FinalizedAfterFormat),
                Some((_, true)) if owns_empty_end => {
                    // The empty boundary moved to the first column of the
                    // right-hand record. Attach it on that side of the join.
                    if self.next == self.columns && content_end != 0 {
                        // At the right margin its first cell is on the next row.
                        self.finish(RowEnd::Wrap { next: (source_row, 0) });
                    }
                    self.copy_submission_end(self.next, SubmissionEnd::FinalizedAfterFormat);
                }
                _ => {}
            }
        }
        let saved = recorded.clone().filter(|_| restored.is_none()).flat_map(RecordedRow::items);
        let relocated = row.items(content_end).take(restored.unwrap_or(0)).map(|item| item.recording_item());
        let mut submitted = saved.chain(relocated).peekable();
        // A column edit can leave a finalized scope with no explicit end.
        // Move its end along with the saved cells when they cross a wrap.
        let implicit_finalization = recorded.clone().find_map(|prior| {
            (row.shifted_submission.is_some() && prior.has_detached_join
                && prior.implicit_tail_finalized(prior.submission_ends().any(|(_, kind)| kind.finalized())))
                .then(|| (prior.column_end(), SubmissionEnd::Finalized))
        });
        let mut submission_ends = recorded.clone().flat_map(RecordedRow::submission_ends).chain(implicit_finalization)
            .filter(|&(column, kind)| column != 0 || kind.follows_format())
            .map(|(column, kind)| (column, kind.attach())).peekable();
        let mut joins = recorded.flat_map(RecordedRow::recording_joins)
            .chain(row.joins_submitted_line().then(|| (content_end, false))).peekable();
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
        let inherited_format = |index| row.split_body().map_or(false, |body| body.contains_format(index));
        if row.split_body().is_some() {
            let split = self.current.split_recording.get_or_insert_with(Box::default);
            split.body.get_or_insert_with(Box::default);
        }
        // A wide glyph can leave part of the physical row unused before
        // wrapping. Only its logical columns join the continuation.
        let logical_columns = if row.soft && !continues {
            // A recording boundary can fall inside a soft display wrap. Preserve the
            // display span so subsequent cursor addresses still select the same row.
            row.reflow_columns().max(usize::from(row.recorded_wrap_padding.end))
        } else if row.soft && continues {
            content_end.max(omitted_padding.end).max(if projected_padding || row.promoted_wrap_padding() {
                usize::from(row.recorded_wrap_padding.end.max(recorded_wrap_padding.end))
            } else { 0 })
        }
            else { row.cells.len().max(content_end) };
        let unused_wide_margin = row.soft && logical_columns > usize::from(row.display_wrap_columns)
            && usize::from(row.display_wrap_columns) + 1 == self.model.columns && live_end <= usize::from(row.display_wrap_columns)
            && following.and_then(|next| next.cells.first()).map_or(false, |cell| cell.width == 2);
        let columns = if unused_wide_margin { usize::from(row.display_wrap_columns) }
            else if row.soft { logical_columns.max(usize::from(row.display_wrap_columns)) } else { logical_columns };


        if self.next == 0 {
            self.current.wrap_padding_flags |= row.wrap_padding_flags & INSERTED_LAYOUT_GAP;
            self.current.state |= row.state & ROW_INSERTED_RECORDING_ROW;
        } else if !row.is_inserted_recording_row() && content_end != 0 {
            self.current.state &= !ROW_INSERTED_RECORDING_ROW;
        }
        if columns == 0 && self.next == 0 && row.has_pending_recording_split() && !row.split_edits().is_empty() {
            // An erased split can have a saved body and edited columns even
            // though it currently has no cells to drive the copy loop.
            let split = self.current.split_recording.get_or_insert_with(Box::default);
            split.edits.extend_from_slice(row.split_edits());
            self.current.state |= ROW_SPLIT_REVISION_SOURCE;
            if let Some(mapped) = revision_rows.get_mut(&row.id) {
                mapped.extend(row.split_edits().iter().map(|edit| (self.current.id, edit.first_row, edit.last_row)));
            }
        }
        let mut received_space_before = false;
        let mut leading_input_spaces = true;
        for column in 0..columns {
            if column < position {
                continue;
            }
            let cell = row.cells.get(column).copied().unwrap_or_else(|| CellView::blank(Style::default()));
            leading_input_spaces &= cell.width == 1 && row.text(cell) == [32];
            let width = cell.width.max(1) as usize;
            if self.next + width > self.columns {
                // A mark received at a pending wrap belongs to the preceding
                // fragment even when reflow had moved it inside a wider row.
                while let Some((index, mark)) = marks.next_if(|(index, mark)| {
                    mark.column as usize == column && row.format_on_preceding_fragment(*index)
                }) {
                    self.copy_format(self.next, mark, row.format_flags(index),
                        source_columns.map_or(false, |source| source.contains_format(index)), inherited_format(index))?;
                }
                while let Some(prior) = submitted.next_if(|prior| prior.column == column && prior.preceding_fragment) {
                    self.copy_submitted(self.next, prior);
                }
                if width == 2 && row.cells[column + 1].trimmed_wide_wrap() && self.next + 1 == self.columns {
                    self.current.promote_wrap_padding(self.columns, true);
                }
                self.finish(RowEnd::Wrap { next: (source_row, column) });
                self.current.state |= row.state & ROW_INSERTED_RECORDING_ROW;
            }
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
                self.copy_format(target, mark, row.format_flags(index),
                    source_columns.map_or(false, |source| source.contains_format(index)), inherited_format(index))?;
            }
            if stable_projection { self.current.wrap_padding_flags |= STABLE_WRAP_PROJECTION; }
            if row.trimmed_wrap_padding() || trimmed_wrap { self.current.wrap_padding_flags |= TRIMMED_PADDING; }
            if (row.trimmed_wrap_padding() || trimmed_wrap) && self.current.reflow_padding_width == 0 {
                self.current.reflow_padding_width = if row.reflow_padding_width != 0 {
                    row.reflow_padding_width
                } else {
                    self.model.columns as u16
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
                || (trimmed_wrap || erased_before_padding) && omitted_padding.contains(&column);
            if cell.width == 0 {
                // Promoted columns take part in the current spelling but
                // can become padding again if the continuation is restored.
                let reprojects_suffix = row.soft && row.promoted_wrap_padding()
                    && column >= content_end;
                if reprojects_suffix && row.recorded_wrap_padding.contains(&(column as u16)) {
                    if self.current.promoted_wrap_padding() && (row.fully_submitted()
                        || only_promoted_spaces && usize::from(row.recorded_wrap_padding.start) < content_end) {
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
                if !display_only && !past_mark && (keeps_trimmed_padding || !(original_width || rejoins_padding && !projected_padding)
                    && (recorded_wrap_padding.contains(&(column as u16)) || omitted_padding.contains(&column)))
                {
                    if self.current.recorded_wrap_padding.is_empty() {
                        self.current.recorded_wrap_padding.start = self.next as u16;
                    }
                    self.current.recorded_wrap_padding.end = self.next as u16 + 1;
                    if keeps_trimmed_padding {
                        if copy_recording && !self.replay_current {
                            self.current.submitted.get_or_insert_with(RecordedRow::default);
                        }
                    }
                    if projected_padding || shifted_padding || trimmed_wrap {
                        self.current.reflow_padding_width = if row.reflow_padding_width != 0 {
                            row.reflow_padding_width
                        } else { self.model.columns as u16 };
                    }
                }
                for &tab in tabs.iter().take_while(|tab| usize::from(tab.start) <= column) {
                    if column < usize::from(tab.end) {
                        self.current.append_tab_column(tab, column, self.next);
                        if row.tab_comparison_column().is_some() {
                            self.current.set_tab_comparison_column(row.tab_comparison_column());
                        }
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
                    target.covered_input_space = source.covered_input_space;
                    target.blank = source.blank;
                    target.glyph_flags = source.glyph_flags;
                    if row.soft && row.trimmed_wrap_padding()
                        && row.wrapped_columns == 0 && column == 0 && width == self.model.columns { target.mark_trimmed_wide_wrap(); }
                }
            } else if display_only || past_wrap || cell.blank.erased() || cell.style() != Style::default() || cell.revision != 0 {
                if self.current.cells.len() <= self.next {
                    self.current
                        .cells
                        .resize(self.next + 1, CellView::blank(Style::default()));
                }
                self.current.cells[self.next] = CellView::blank(cell.style());
            }
            if let Some(target) = self.current.cells.get_mut(self.next) {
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
                if moved_position || cell.inherited_position() || self.next == 0 && cell.anchors_wrap_padding && row.tabs.is_empty() && row.text(cell) != [32] {
                    if let Some(previous) = self.result.rows.back_mut().filter(|previous| previous.soft && previous.promoted_wrap_padding()
                        && (moved_position || cell.inherited_position() || previous.recorded_wrap_padding.start > 0 && previous.tabs.is_empty()
                            && previous.submitted.as_ref().map_or(false, |prior| prior.column_end() >= usize::from(previous.recorded_wrap_padding.end)))) {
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
            while let Some(prior) = submitted.next_if(|prior| prior.column < column + width) {
                self.copy_submitted(self.next + prior.column.saturating_sub(column), prior);
            }
            let next_column = column + width;
            let move_empty_end = self.next + width == self.columns && next_column < columns
                && joins.peek().map_or(false, |&(join, _)| join == next_column)
                && !marks.peek().map_or(false, |(_, mark)| mark.column as usize == next_column)
                && !row.submitted.as_ref().map_or(false, |prior| prior.is_collapsed_format(next_column));
            // An empty finalization on the right of the join moves with that part of the record.
            while let Some((end, kind)) = submission_ends.next_if(|&(end, kind)| {
                end <= next_column && !(end == next_column && (move_empty_end && kind.follows_format()
                    || kind.leads_fragment() && self.next + width == self.columns
                        && (next_column < columns || row.soft && continues && has_next)))
            }) {
                let target = self.next + end.saturating_sub(column);
                let kind = if target == 0 && kind.leads_fragment() { SubmissionEnd::Finalized } else { kind };
                self.copy_submission_end(target, kind);
            }
            while let Some((join, detached)) = joins.next_if(|&(join, _)| join <= column + width) {
                self.copy_submission_join(self.next + join.saturating_sub(column), detached, (source_row, join));
            }
            if self.tracks_shifts && !self.replay_current {
                let target = self.current.shifted_submission.get_or_insert_with(Box::default);
                if let Some(source) = source_columns {
                    for offset in 0..width {
                        if column + offset < content_end && source.contains(column + offset) {
                            target.add(self.next + offset, self.next + offset + 1);
                        }
                    }
                }
            }
            if let Some(body) = row.split_body() {
                let split = self.current.split_recording.get_or_insert_with(Box::default);
                let target = split.body.get_or_insert_with(Box::default);
                for offset in 0..width {
                    if body.contains(column + offset) { target.add(self.next + offset, self.next + offset + 1); }
                }
            }
            for edit in row.split_edits() {
                let start = edit.columns.partition_point(|slot| (slot.column as usize) < column);
                let end = edit.columns.partition_point(|slot| (slot.column as usize) < column + width);
                if start == end { continue; }
                if let Some(mapped) = revision_rows.get_mut(&row.id) {
                    let target = (self.current.id, edit.first_row, edit.last_row);
                    if !mapped.contains(&target) { mapped.push(target); }
                }
                let targets = &mut self.current.split_recording.get_or_insert_with(Box::default).edits;
                let index = targets.iter().position(|target| {
                    (target.first_row, target.last_row, target.restored_before_write, target.empty_baseline)
                        == (edit.first_row, edit.last_row, edit.restored_before_write, edit.empty_baseline)
                }).unwrap_or_else(|| {
                    targets.push(SplitEdit { first_row: edit.first_row, last_row: edit.last_row, columns: Vec::new(), restored_before_write: edit.restored_before_write, empty_baseline: edit.empty_baseline, candidates: Default::default() });
                    targets.len() - 1
                });
                targets[index].columns.extend(edit.columns[start..end].iter()
                    .map(|slot| SplitColumn::new((self.next + usize::from(slot.column) - column) as u16)));
                // An entirely new split suffix has an empty comparison
                // baseline, so no saved cell could have carried it here.
                if edit.empty_baseline {
                    self.current.submitted.get_or_insert_with(RecordedRow::default);
                    self.current.wrap_padding_flags |= SPLIT_EXTENSION_WRAP;
                }
                self.current.state |= ROW_SPLIT_REVISION_SOURCE;
                if row.submitted.as_ref().map_or(false, |prior| prior.check_restoration) {
                    self.current.check_restoration_after_edit();
                }
            }
            self.next += width;
            if column < content_end && row.split_edits().is_empty() {
                self.current.state |= row.state & ROW_SPLIT_REVISION_SOURCE;
            }
            if !display_only && (cell.width != 0 || !keeps_trimmed_padding) && column < content_end.max(omitted_padding.end) {
                self.content_columns = self.next;
            }
            position = column + width;
        }
        let detached_edge = row.soft && !row.recording_continues() && has_next;
        let projects_continuation = row.soft && row.recording_continues() && continues;
        for (join, detached) in joins {
            self.copy_submission_join(self.next + join.saturating_sub(position), detached, (source_row, join));
        }
        let wraps_at_submission = projects_continuation && self.next == self.columns
            && self.current.submitted.as_ref().map_or(false, |prior| {
                prior.recording_joins_from(self.next).next() == Some((self.next, true))
            });
        while let Some((index, mark)) = marks.next_if(|(index, mark)| {
            !wraps_at_submission || (mark.column as usize) < position || row.format_on_preceding_fragment(*index)
        }) {
            // End marks on this source row stay on its side of the
            // synthesized boundary, even when the next record starts here.
            let flags = row.format_flags(index) | if detached_edge { PRECEDING_FORMAT } else { 0 };
            self.copy_format(self.next, mark, flags,
                source_columns.map_or(false, |source| source.contains_format(index)), inherited_format(index))?;
        }
        if position == 0 && self.tracks_shifts && !self.replay_current {
            self.current.shifted_submission.get_or_insert_with(Box::default);
        }
        for cursor in self.cursors.iter_mut().flatten() {
            if let Some(old_column) = cursor.pending_column(source_row) {
                if old_column > position {
                    // Keep the distance beyond the last cell without inserting spaces.
                    cursor.place(self.placed, self.next + old_column - position, false);
                } else {
                    cursor.place_on_row(self.placed, self.next, self.columns);
                }
            }
        }
        // Keep removed cells on the side of the boundary that owns them,
        // with the retained continuation even when the boundary fills a row.
        while let Some(prior) = submitted.next_if(|prior| prior.column == position && prior.preceding_fragment) {
            // The live mark was already placed at this edge. Copy its
            // baseline before a wrap can move clipped cells to the next row.
            self.copy_submitted(self.next, prior);
        }
        if wraps_at_submission && (submitted.peek().is_some() || marks.peek().is_some()) {
            self.finish(RowEnd::Wrap { next: (source_row + 1, 0) });
        }
        // A mark that starts the next submission follows its cells across
        // the wrap, even if the mark was stored at the old row's edge.
        for (index, mark) in marks {
            self.copy_format(self.next, mark, row.format_flags(index),
                source_columns.map_or(false, |source| source.contains_format(index)), inherited_format(index))?;
        }
        let past_live_cell = |column: usize| if projects_continuation { 0 } else { column.saturating_sub(position) };
        let recorded_tail = self.current.submitted.as_ref().map_or(self.next, |prior| self.next.max(prior.tail_start()));
        for mut prior in submitted {
            if detached_edge && prior.width == 0 && prior.column == position { prior.preceding_fragment = true; }
            let column = if detached_edge && prior.preceding_fragment {
                self.next
            } else if detached_edge {
                self.next.saturating_sub(1)
            } else {
                recorded_tail + past_live_cell(prior.column)
            };
            self.copy_submitted(column, prior);
        }
        for (end, kind) in submission_ends {
            if kind.leads_fragment() && projects_continuation && end == position {
                if self.next == self.columns {
                    self.finish(RowEnd::Wrap { next: (source_row + 1, 0) });
                }
                if self.next == 0 {
                    self.copy_submission_end(0, SubmissionEnd::Finalized);
                    continue;
                }
            }
            let column = if detached_edge { self.next } else { recorded_tail + past_live_cell(end) };
            self.copy_submission_end(column, kind);
        }
        if detached_edge {
            // Keep clipped saved cells on the left of the source record's
            // boundary even when reflow places the next record on this row.
            self.copy_submission_join(self.next, true, (source_row + 1, 0));
        }
        Ok(())
    }
}

pub(super) fn normal(
    model: &Model,
    screen: &VecDeque<Row>,
    cursors: Cursors,
    cluster: Option<CellAnchor>,
    columns: usize,
) -> Result<Reflow, i32> {
    let mut build = Builder::new(model, screen, cluster, columns, cursors);
    let mut first = 0;
    let mut inserted_revision_end = 0;
    let mut erased_revision_prefix = false;
    let mut line = RecordingLine::default();
    // Only the endpoints of active split edits need stable projections.
    #[derive(Default)]
    struct ProjectedRows {
        first_id: i64,
        last_id: i64,
        first_position: usize,
        last_position: usize,
    }
    let mut edit_rows = HashMap::new();
    let mut revision_rows = HashMap::new();
    for split in model.history.iter().chain(screen).filter_map(|row| row.split_recording.as_ref()) {
        edit_rows.extend(split.edits.iter().flat_map(|edit| [edit.first_row, edit.last_row])
            .filter(|&id| id != 0).map(|id| (id, ProjectedRows::default())));
        for &owner in &split.inherited_scroll_revisions {
            revision_rows.entry(owner).or_insert_with(Vec::new);
        }
    }
    let mut rows = model.history.iter().chain(screen).enumerate();
    let mut recording_wrap = RecordingWrap::default();
    while let Some((index, source)) = rows.next() {
        if index == first {
            // Inspect the source line before any of its projected rows can retire.
            // Tab spelling is resolved when a projected line actually retires,
            // after earlier rows have advanced the file column.
            let fragments = std::iter::once(source).chain(rows.clone().map(|(_, row)| row));
            line = RecordingLine::inspect_reflow(fragments.clone());
            // An erased, previously submitted prefix can be the only owner
            // of the revision. Carry its pending body into the first surviving
            // fragment before projecting away the erased rows.
            erased_revision_prefix = line.revised && source.has_cell_revision() && source.has_recorded_content()
                && !source.has_text_content() && fragments.clone().take(line.rows)
                    .take_while(|row| !row.has_text_content())
                    .any(|row| row.logical.id == source.logical.id && row.has_pending_recording_split());
            let padding = fragments.clone().take(line.rows).enumerate().any(|(index, row)| {
                line.has_detached_join && !row.detached_padding(0..row.recording_end(true)).is_empty()
                    || (line.has_detached_join || line.last_content.map_or(true, |last| index >= last))
                        && row.soft && usize::from(row.wrapped_columns) > row.recording_end(false)
            });
            // The inherited revision already describes which fragment owns the
            // outstanding append. Layout-only padding must not reopen its saved prefix.
            let inherits_pending_edit = source.shortened_submission() && !source.inherited_scroll_revisions().is_empty();
            let scopes = if (!inherits_pending_edit || line.has_detached_join)
                && (padding || line.has_detached_join && (line.revised || line.tab_shapes_changed))
                && model.logging.unwrap_or(0) & 2 != 0
            {
                let count = line.rows - usize::from(line.erased_detached_tail);
                let archived = model.history.len();
                let row_at = |index| {
                    if index < archived { &model.history[index] } else { &screen[index - archived] }
                };
                recording_scopes(fragments.take(count), &line, index).into_iter().map(|mut state| {
                    if state.revised && scope_rows(&state.columns).len() > 1 {
                        let rows = scope_rows(&state.columns);
                        // A display line can wrap across independent Text records.
                        // Use the same whole-record comparison as a direct flush
                        // when both ends of this record were physical row edges.
                        let independent = state.columns.start.1 == 0 && state.columns.end.1 == 0
                            && (rows.start == index || !row_at(rows.start - 1).recording_continues())
                            && rows.clone().all(|i| !row_at(i).submitted.as_ref().map_or(false, |p| p.has_detached_join));
                        if independent {
                            state.revised = RecordingLine::inspect(rows.map(row_at), None).revised;
                        } else {
                            state = inspect_recording_scope(state.columns, row_at);
                        }
                    }
                    let tail = (state.revised || state.may_change_tab_spelling() || padding).then(|| {
                        scope_last_content(&state.columns, row_at).map(|index| {
                            let columns = scope_columns(&state.columns, index);
                            let end = row_at(index).text_items_in_recording_columns(columns.clone()).last()
                                .map_or(columns.start, |item| item.column + usize::from(item.width)
                                    .max(usize::from(item.width == 0 && !item.preceding_fragment)));
                            (index, end)
                        })
                    }).flatten();
                    SourceScope { state, tail, trim_padding: padding }
                }).collect()
            } else {
                Vec::new()
            };
            build.start_line(source, index, &line, scopes);
        }
        let last = index + 1 == first + line.rows;
        if index >= inserted_revision_end && source.is_inserted_recording_row() && source.has_pending_recording()
            && (source.has_text_content() || !line.has_detached_join)
        {
            let mut wraps = true;
            let inserted = std::iter::once(source).chain(rows.clone().map(|(_, row)| row)).take_while(move |row| {
                std::mem::replace(&mut wraps, row.soft) && row.is_inserted_recording_row()
            });
            let comparison = RecordingLine::inspect(inserted, None);
            if comparison.revised { inserted_revision_end = index + comparison.rows; }
        }
        let inherits_erased_prefix = erased_revision_prefix && !source.excluded
            && !source.is_inserted_recording_row() && source.has_text_content();
        let copy_recording = index >= inserted_revision_end && !(last && line.erased_detached_tail) && !inherits_erased_prefix;
        if inherits_erased_prefix { erased_revision_prefix = false; }
        let projected_first = (build.current.id, build.placed);
        let following = if last { None } else { rows.clone().next().map(|(_, row)| row) };
        let line_index = index - first;
        let projected_columns = |live_end| line.continues_at(line_index)
            && recording_wrap.keeps_columns(index, source, live_end, &line,
                rows.clone().take(line.rows - line_index - 1).map(|(_, row)| row));
        build.copy_row(source, index, &line, line_index, following, projected_columns, copy_recording, &mut revision_rows)?;
        if let Some(projected) = edit_rows.get_mut(&source.id) {
            *projected = ProjectedRows { first_id: projected_first.0, last_id: build.current.id,
                first_position: projected_first.1, last_position: build.placed };
        }
        if last {
            build.finish(RowEnd::LogicalLine { source, recording: &line });
            first = index + 1;
        } else if !source.soft {
            let (next, following) = rows.clone().next().unwrap();
            // Text may still need to compare a TAB across a hard screen
            // boundary. Keep the screen break and the recording scope.
            build.finish(RowEnd::RecordingSplit { source, following, next: (next, 0) });
        }
    }
    // Cursor operations can address a row that has yet to be materialized.
    let materialized = model.history.len() + screen.len();
    for cursor in build.cursors.iter_mut().flatten() {
        if cursor.source.row >= materialized {
            cursor.place(build.placed + cursor.source.row - materialized, cursor.source.column, false);
        }
    }
    build.write_retiring_rows(true);
    let retired = build.placed - build.result.rows.len();
    if !edit_rows.is_empty() || !revision_rows.is_empty() {
        for (offset, row) in build.result.rows.iter_mut().enumerate() {
            let split = match row.split_recording.as_mut() { Some(split) => split, None => continue };
            for edit in &mut split.edits {
                if let Some(first) = edit_rows.get(&edit.first_row).filter(|first| first.first_id != 0) { edit.first_row = first.first_id; }
                if let Some(last) = edit_rows.get(&edit.last_row).filter(|last| last.last_id != 0) { edit.last_row = last.last_id; }
            }
            if !split.inherited_scroll_revisions.is_empty() {
                let mut projected_owners = Vec::new();
                for owner in &split.inherited_scroll_revisions {
                    if let Some(projected) = revision_rows.get(owner) {
                        // When unrelated edits coalesce on one physical row,
                        // keep dependencies on the scope of the original fragment.
                        let covers = |first, last| {
                            let position = retired + offset;
                            let first = edit_rows.get(&first).filter(|row| row.first_id != 0);
                            let last = edit_rows.get(&last).filter(|row| row.last_id != 0);
                            first.zip(last).map_or(false, |(first, last)| {
                                (first.first_position..=last.last_position).contains(&position)
                            })
                        };
                        let has_scope = projected.iter().any(|&(_, first, last)| covers(first, last));
                        for &(source, first, last) in projected {
                            if (!has_scope || covers(first, last)) && !projected_owners.contains(&source) {
                                projected_owners.push(source);
                            }
                        }
                    }
                }
                split.inherited_scroll_revisions = projected_owners;
            }
        }
    }
    let [active, saved_position, saved_cursor] = build.cursors.map(|cursor| cursor.and_then(|cursor| cursor.mapped));
    let active = active.ok_or(5)?;
    build.result.cursor_retained = active.row >= retired;
    build.result.cursor = CursorAnchor { row: active.row.saturating_sub(retired), ..active };
    let map_retained = |saved: Option<CursorAnchor>| saved.filter(|saved| saved.row >= retired)
        .map(|saved| CursorAnchor { row: saved.row - retired, ..saved });
    build.result.saved_position = map_retained(saved_position);
    build.result.saved_cursor = map_retained(saved_cursor);
    build.result.cluster = build.result.cluster.and_then(|mut cluster| {
        cluster.row = cluster.row.checked_sub(retired)?;
        Some(cluster)
    });
    Ok(build.result)
}
