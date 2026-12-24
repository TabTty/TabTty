use super::*;

#[derive(Clone, Copy)]
pub(super) struct PendingTerminalTab {
    pub(super) origin: u64,
    pub(super) columns: u16,
    marks: usize,
}

#[derive(Clone, Copy)]
pub(super) enum CaptureAction { Discard, Submit, Retire }

#[derive(Clone, Copy)]
pub(super) struct TerminalCapture {
    pub(super) alternate: bool,
    pub(super) action: CaptureAction,
}

impl TerminalCapture {
    pub(super) const SUBMIT: Self = Self { alternate: false, action: CaptureAction::Submit };
    pub(super) const RETIRE: Self = Self { alternate: false, action: CaptureAction::Retire };
}

#[derive(Default)]
pub(super) struct TerminalSpacing {
    pub(super) line: Option<i64>,
    pub(super) gap: usize,
    // Erased wrap slots exposed by a later edit belong to the new item.
    // If it disappears, an older format mark still owns only its original gap.
    pub(super) exposed: usize,
}

impl TerminalSpacing {
    pub(super) fn add_blank(&mut self, exposed: bool) {
        if exposed {
            self.exposed += 1;
        } else {
            self.gap += 1;
        }
    }
}

#[derive(Default)]
pub(super) struct TerminalOutput {
    last_line: Option<i64>,
    pending_tab: Option<PendingTerminalTab>,
    spacing: TerminalSpacing,
}

#[derive(Default)]
pub(super) struct LiteralPrefix {
    len: usize,
}

pub(super) type TerminalLog = RecordingBuffer<TerminalOutput, TERMINAL_EFFECT_LIMIT>;
pub(super) type TextLog = RecordingBuffer<LiteralPrefix, TEXT_EFFECT_LIMIT>;

pub(super) struct RecordingBuffer<T, const LIMIT: usize> {
    state: T,
    pub(super) bytes: Vec<u8>,
    pub(super) refused: bool,
}

impl<T: Default, const LIMIT: usize> RecordingBuffer<T, LIMIT> {
    pub(super) fn new() -> Self {
        Self {
            state: T::default(),
            bytes: Vec::new(),
            refused: false,
        }
    }

    pub(super) fn reset_state(&mut self) {
        self.state = T::default();
    }

    pub(super) fn clear(&mut self) {
        self.bytes.clear();
        self.refused = false;
    }

    // The last Vec growth can double any capacity below the output bound.
    // The previous allocation overlaps a reallocation, and the final buffer
    // stays live while the managed adapter copies chunks for the writer.
    pub(super) fn peak_growth(&self, bytes: usize) -> u64 {
        if bytes == 0 { return 0; }
        let growth = if self.bytes.capacity() < bytes { (bytes * 2).max(8) } else { 0 };
        // A surrogate pair can leave two bytes free in a 4 KiB chunk. Include x64 array
        // headers, alignment, list entries and the list's backing array.
        let chunks = bytes.div_ceil(4094);
        (growth + bytes + chunks * 48 + 64) as u64
    }

    fn append(&mut self, bytes: &[u8]) {
        if self.refused {
            return;
        }
        if bytes.len() > LIMIT - self.bytes.len() {
            self.refuse();
        } else {
            self.bytes.extend_from_slice(bytes);
        }
    }

    pub(super) fn refuse(&mut self) {
        self.bytes.clear();
        self.refused = true;
    }
}

impl TerminalLog {
    pub(super) fn spacing(&mut self) -> &mut TerminalSpacing {
        &mut self.state.spacing
    }

    pub(super) fn pending_tab_suffix(&self) -> Option<(i64, PendingTerminalTab)> {
        let spacing = &self.state.spacing;
        if spacing.gap != 0 || spacing.exposed != 0 { return None; }
        Some((spacing.line?, self.state.pending_tab?))
    }

    pub(super) fn line_feed(&mut self, previous_cr: bool) {
        if previous_cr { self.write(b"\r\0"); }
        self.write(b"\n\0");
        self.state.last_line = None;
    }

    pub(super) fn has_pending_spacing(&self) -> bool {
        self.state.spacing.line.is_some()
    }

    pub(super) fn for_reflow(&self) -> Self {
        let mut plan = Self::new();
        plan.state.last_line = self.state.last_line;
        plan
    }

    pub(super) fn has_capture(&self) -> bool {
        !self.bytes.is_empty() || self.state.pending_tab.is_some()
    }

    fn write(&mut self, bytes: &[u8]) {
        self.finish_terminal_tab();
        self.append(bytes);
    }

    fn start_body(&mut self, line: i64) {
        if self.state.last_line.is_some_and(|prior| prior != line) { self.write(b"\r\0\n\0"); }
        self.state.last_line = Some(line);
        self.state.spacing.line = Some(line);
        self.state.spacing.gap += std::mem::take(&mut self.state.spacing.exposed);
        for _ in 0..std::mem::take(&mut self.state.spacing.gap) { self.write(b" \0"); }
    }

    pub(super) fn finish_terminal_tab(&mut self) {
        self.resolve_terminal_tab(false);
    }

    fn resolve_terminal_tab(&mut self, intact: bool) {
        let tab = match self.state.pending_tab.take() { Some(tab) => tab, None => return };
        let width = usize::from(tab.columns);
        let units = if intact { 1 } else { width };
        if units * 2 > TERMINAL_EFFECT_LIMIT - self.bytes.len() {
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
        if let Some(pending) = &mut self.state.pending_tab {
            if span.map_or(false, |tab| tab.origin == pending.origin &&
                usize::from(pending.columns) == usize::from(tab.offset) + column - usize::from(tab.start)) {
                if self.bytes.len() + 2 > TERMINAL_EFFECT_LIMIT {
                    self.state.pending_tab = None;
                    self.refuse();
                } else {
                    self.bytes.extend_from_slice(&pending.columns.to_le_bytes());
                    pending.marks += 1;
                }
                return;
            }
        }
        self.write(&0xfeffu16.to_le_bytes());
    }

    fn terminal_tab(&mut self, tab: TabSpan) {
        let width = tab.end - tab.start;
        let continues = self.state.pending_tab.map_or(false, |p| p.origin == tab.origin && p.columns == tab.offset);
        if !continues { self.finish_terminal_tab(); }
        if self.refused { return; }
        if tab.offset == 0 || continues {
            let pending = self.state.pending_tab.get_or_insert(PendingTerminalTab { origin: tab.origin, columns: 0, marks: 0 });
            pending.columns += width;
            if pending.columns == tab.width { self.resolve_terminal_tab(true); }
        } else {
            for _ in 0..width { self.write(b" \0"); }
        }
    }
}

const TEXT_OPEN: &[u8] = b"!![[";
const TEXT_CLOSE: &[u8] = b"]]!!";

fn hex_pair(byte: u8) -> [u8; 2] {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    [HEX[(byte >> 4) as usize], HEX[(byte & 15) as usize]]
}

// Measurement follows the same marker structure without walking or copying payload bytes.
pub(super) trait TextMarker {
    fn literal(&mut self, bytes: &[u8]);
    fn hex(&mut self, bytes: &[u8]);

    fn hex_marker(&mut self, name: &[u8], parts: &[&[u8]]) {
        self.literal(TEXT_OPEN);
        self.literal(name);
        self.literal(b":hex=");
        for part in parts { self.hex(part); }
        self.literal(TEXT_CLOSE);
    }

    fn fragment(&mut self, first: &[u8], second: &[u8]) {
        if !first.is_empty() || !second.is_empty() {
            self.hex_marker(b"FRG", &[first, second]);
        }
    }
}

#[derive(Default)]
struct MarkerSize(usize);

impl TextMarker for MarkerSize {
    fn literal(&mut self, bytes: &[u8]) { self.0 += bytes.len() * 2; }
    fn hex(&mut self, bytes: &[u8]) { self.0 += bytes.len() * hex_pair(0).len() * 2; }
}

impl TextMarker for TextLog {
    fn literal(&mut self, bytes: &[u8]) {
        debug_assert!(bytes.is_ascii());
        for &byte in bytes { self.append(&[byte, 0]); }
    }
    fn hex(&mut self, bytes: &[u8]) {
        for &byte in bytes { self.literal(&hex_pair(byte)); }
    }
}

impl TextLog {
    pub(super) fn ordinary_text(&mut self, units: &[u16]) {
        let c = units[0];
        let mut pending = &TEXT_OPEN[..self.state.len];
        while !pending.is_empty() && !(TEXT_OPEN.starts_with(pending) && c == u16::from(TEXT_OPEN[pending.len()])) {
            self.literal(&pending[..1]);
            pending = &pending[1..];
        }
        if c == u16::from(TEXT_OPEN[pending.len()]) {
            self.state.len = pending.len() + 1;
            if self.state.len == TEXT_OPEN.len() {
                self.marker(TEXT_OPEN, b"");
                self.state.len = 0;
            }
        } else {
            for unit in units {
                self.append(&unit.to_le_bytes());
            }
            self.state.len = 0;
        }
    }

    pub(super) fn release_text_prefix(&mut self) {
        if self.state.len != 0 {
            self.literal(&TEXT_OPEN[..self.state.len]);
            self.state.len = 0;
        }
    }

    pub(super) fn finish_text_prefix(&mut self) {
        if self.state.len != 0 {
            self.fragment(&TEXT_OPEN[..self.state.len], &[]);
            self.state.len = 0;
        }
    }

    pub(super) fn cutoff_growth(&self, sources: &[Source]) -> u64 {
        let mut size = MarkerSize::default();
        size.fragment(&TEXT_OPEN[..self.state.len], &[]);
        for source in sources {
            source.visit_text_fragments(|first, second| size.fragment(first, second));
        }
        self.peak_growth(size.0.min(TEXT_EFFECT_LIMIT))
    }

    fn marker(&mut self, name: &[u8], argument: &[u8]) {
        self.literal(TEXT_OPEN);
        self.literal(name);
        if !argument.is_empty() {
            self.literal(b":");
            self.literal(argument);
        }
        self.literal(TEXT_CLOSE);
    }

    pub(super) fn single_control(&mut self, c: u32) {
        const NAMES: [&[u8]; 32] = [
            b"NUL", b"SOH", b"STX", b"ETX", b"EOT", b"ENQ", b"ACK", b"BEL",
            b"BS", b"", b"", b"VT", b"FF", b"", b"SO", b"SI",
            b"DLE", b"", b"", b"", b"", b"NAK", b"SYN", b"ETB",
            b"CAN", b"EM", b"SUB", b"", b"FS", b"GS", b"RS", b"US",
        ];
        match c {
            9 | 10 | 13 => self.scalar(c),
            17..=20 => self.hex_marker(b"CTL", &[&[c as u8]]),
            127 => self.marker(b"DEL", b""),
            _ => self.marker(NAMES[c as usize], b""),
        }
    }

    pub(super) fn csi_marker(&mut self, marker: &csi::Marker, p: &[u8], f: u8) {
        match marker {
            csi::Marker::Named(name) => self.marker(name, p),
            csi::Marker::Quoted => {
                self.literal(TEXT_OPEN);
                self.literal(b"CSI:\"");
                self.literal(p);
                self.literal(&[f]);
                self.literal(b"\"");
                self.literal(TEXT_CLOSE);
            }
            csi::Marker::Unknown => self.hex_marker(b"UNK", &[b"\x1b[", p, &[f]]),
        }
    }

    fn quoted(&mut self, value: &str) {
        self.literal(b"\"");
        for c in value.chars() {
            match c {
                '"' => self.literal(br#"\""#),
                '\\' => self.literal(br"\\"),
                '\r' => self.literal(br"\r"),
                '\n' => self.literal(br"\n"),
                '\t' => self.literal(br"\t"),
                '[' | ']' | '\0'..='\x1f' | '\x7f'..='\u{9f}' => {
                    let [hi, lo] = hex_pair(c as u8);
                    self.literal(&[b'\\', b'u', b'0', b'0', hi, lo]);
                }
                _ => self.scalar(c as u32),
            }
        }
        self.literal(b"\"");
    }

    pub(super) fn escape_marker(&mut self, sequence: &[u8]) -> Result<(), i32> {
        let spelling = sequence.strip_prefix(&[27]).ok_or(RESOURCE)?;
        self.literal(TEXT_OPEN);
        self.literal(b"ESC:");
        self.quoted(std::str::from_utf8(spelling).map_err(|_| RESOURCE)?);
        self.literal(TEXT_CLOSE);
        Ok(())
    }

    pub(super) fn string_marker(&mut self, sequence: &[u8], family: StringFamily, end: StringEnd) {
        let bel = matches!(end, StringEnd::Bel);
        let mut body = &sequence[2..sequence.len() - if bel { 1 } else { 2 }];
        self.literal(TEXT_OPEN);
        self.literal(match family {
            StringFamily::Osc => b"OSC",
            StringFamily::Dcs => b"DCS",
            StringFamily::Sos => b"SOS",
            StringFamily::Pm => b"PM",
            StringFamily::Apc => b"APC",
        });
        self.literal(b":");
        if family == StringFamily::Osc {
            if let Some(i) = body.iter().position(|b| *b == b';') {
                if i != 0 && body[..i].iter().all(u8::is_ascii_digit) {
                    self.literal(&body[..i]);
                    self.literal(b",");
                    body = &body[i + 1..];
                }
            }
        }
        self.quoted(std::str::from_utf8(body).expect("decoded string scalars"));
        self.literal(if bel { b",end=BEL" } else { b",end=ST" });
        self.literal(TEXT_CLOSE);
    }

    fn scalar(&mut self, scalar: u32) {
        for unit in char::from_u32(scalar).unwrap().encode_utf16(&mut [0; 2]) {
            self.append(&unit.to_le_bytes());
        }
    }
}

impl TerminalLog {
    pub(super) fn collect_row(&mut self, row: &mut Row, line: i64, capture: TerminalCapture) {
        self.collect_columns(row, line, capture, 0..usize::MAX);
        if !row.soft { self.state.spacing = TerminalSpacing::default(); }
    }

    pub(super) fn collect_columns(&mut self, row: &mut Row, line: i64, capture: TerminalCapture, columns: Range<usize>) {
        #[cfg(test)]
        recording_work::visit(&recording_work::CAPTURE);
        if self.state.spacing.line != Some(line) { self.state.spacing = TerminalSpacing::default(); }
        row.capture_columns(capture, columns, |item| match item {
            CaptureItem::Blank { exposed } => {
                if self.has_pending_spacing() { self.state.spacing.add_blank(exposed); }
            }
            CaptureItem::Format { tab, column, anchors_exposed } => {
                if !anchors_exposed { self.state.spacing.exposed = 0; }
                self.start_body(line);
                self.terminal_mark(tab, column);
            }
            CaptureItem::Tab(tab) => {
                self.start_body(line);
                self.terminal_tab(tab);
            }
            CaptureItem::Glyph(text) => {
                self.start_body(line);
                for unit in text { self.write(&unit.to_le_bytes()); }
            }
        });
    }
}

enum CaptureItem<'a> {
    Blank { exposed: bool },
    Format { tab: Option<TabSpan>, column: usize, anchors_exposed: bool },
    Tab(TabSpan),
    Glyph(&'a [u16]),
}

impl Row {
    fn capture_columns(&mut self, capture: TerminalCapture, columns: Range<usize>,
        mut visit: impl FnMut(CaptureItem<'_>)) {
        let TerminalCapture { alternate, action } = capture;
        let submit = !matches!(action, CaptureAction::Discard);
        let retiring = matches!(action, CaptureAction::Retire);
        let disposition = if retiring { CellView::RETIREMENT_CAPTURE } else { 0 };
        let mut tab_index = self.tabs.partition_point(|tab| usize::from(tab.end) <= columns.start);
        let mut mark_index = self.format_views().partition_point(|mark| (mark.column as usize) < columns.start);
        let extent = self.recording_end(self.soft);
        let end = extent.max(self.format_views().last().map_or(0, |mark| mark.column as usize + 1)).min(columns.end);
        let mut column = columns.start;
        while column < end {
            let at = column;
            column += 1;
            let tab = self.tabs.get(tab_index).copied().filter(|tab| usize::from(tab.start) <= at);
            while self.format_views().get(mark_index).is_some_and(|mark| mark.column as usize <= at) {
                let flags = self.format_flags(mark_index);
                if alternate || flags & UNWRITTEN_FORMAT != 0 {
                    if let Some(flags) = self.annotations.as_mut().and_then(|marks| marks.flags.get_mut(mark_index)) {
                        *flags &= !UNWRITTEN_FORMAT;
                        if retiring { *flags |= RETIRING_FORMAT; }
                    }
                    if submit {
                        // A mark can stay at the outgoing margin while the
                        // next fragment of this tab starts on another row.
                        let span = tab.or_else(|| tab_index.checked_sub(1)
                            .and_then(|i| self.tabs.get(i)).copied()
                            .filter(|prior| usize::from(prior.end) == at));
                        visit(CaptureItem::Format { tab: span, column: at, anchors_exposed: flags & ANCHORS_EXPOSED_PADDING != 0 });
                    }
                }
                mark_index += 1;
            }
            if let Some(tab) = tab {
                // A format can split the emitted span. Consume the tab only
                // when its last fragment has been visited.
                column = usize::from(tab.end);
                if let Some(mark) = self.format_views().get(mark_index) { column = column.min(mark.column as usize); }
                let eligible = alternate || tab.terminal_flags & CellView::UNWRITTEN != 0;
                if column == usize::from(tab.end) {
                    if eligible { self.tabs[tab_index].terminal_flags = disposition; }
                    tab_index += 1;
                }
                if eligible && submit {
                    let offset = tab.offset + (at as u16 - tab.start);
                    visit(CaptureItem::Tab(TabSpan { start: at as u16, end: column as u16, offset, ..tab }));
                }
                continue;
            }
            let cell = self.cells.get(at).copied();
            if let Some(glyph) = cell.filter(|c| c.width > 0) {
                if !alternate && glyph.glyph_flags & CellView::UNWRITTEN == 0 { continue; }
                self.cells[at].glyph_flags = glyph.glyph_flags & !CellView::UNWRITTEN | disposition;
                if submit { visit(CaptureItem::Glyph(self.text(glyph))); }
            } else if at < extent && cell.is_none_or(CellView::contributes_gap) {
                visit(CaptureItem::Blank { exposed: cell.is_some_and(|c| c.blank.exposed_padding()) });
            }
        }
    }
}
