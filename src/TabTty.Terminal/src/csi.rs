use super::{Csi, CursorMode, DisplayMode, Edit, EraseRange, Mode, Reply, RowShift, Style, Unit, RESOURCE};

// Marker identity is independent of whether the action has a supported value.
pub(super) enum Marker {
    Named(&'static [u8]),
    Quoted,
    Unknown,
}

#[derive(Clone, Copy, Default)]
struct Field<'a> {
    spelling: &'a [u8],
    // An omitted field has empty spelling. Overflow has no numeric value.
    value: Option<usize>,
}

impl<'a> Field<'a> {
    fn parse(spelling: &'a [u8]) -> Option<Self> {
        let mut value = Some(0usize);
        for &byte in spelling {
            if !byte.is_ascii_digit() {
                return None;
            }
            value = value
                .and_then(|n| n.checked_mul(10)?.checked_add(usize::from(byte - b'0')))
                .filter(|&n| n <= i32::MAX as usize);
        }
        Some(Self { spelling, value })
    }

    fn movement(self) -> usize {
        self.value.unwrap_or(1024).min(1024)
    }
}

// Colon subparameters belong only to their own group. Resolve the color
// while those fields are available, without keeping 32 x 16 fields per CSI.
#[derive(Clone, Copy, Default)]
struct Group<'a> {
    first: Field<'a>,
    grouped: bool,
    color: Option<u32>,
}

pub(super) fn parse(parameters: &[u8], final_byte: u8, mut style: Style) -> Result<Unit, i32> {
    let ignored = || Unit::Csi(Csi::Ignored, Marker::Unknown);
    if final_byte == b'p' && parameters == b"!" {
        return Ok(Unit::Csi(Csi::Reset, Marker::Quoted));
    }
    let cursor_style = final_byte == b'q' && parameters.ends_with(b" ");
    let parameters = if cursor_style {
        &parameters[..parameters.len() - 1]
    } else {
        parameters
    };
    let private = parameters.starts_with(b"?") && matches!(final_byte, b'h' | b'l' | b'c' | b'n');
    let mut groups = [Group::default(); 32];
    let mut count = 0;
    let mut numeric = true;
    let mut plain = true;
    for group in parameters[private as usize..].split(|&b| b == b';') {
        if count == groups.len() {
            return Err(RESOURCE);
        }
        let mut fields = [Field::default(); 16];
        let mut len = 0;
        for bytes in group.split(|&b| b == b':') {
            if len == fields.len() {
                return Err(RESOURCE);
            }
            if let Some(field) = Field::parse(bytes) {
                fields[len] = field;
            } else {
                numeric = false;
            }
            len += 1;
        }
        plain &= numeric && len == 1;
        groups[count] = Group {
            first: fields[0],
            grouped: len > 1,
            color: if final_byte == b'm' && len > 1 {
                color(&fields[1..len], true)
            } else {
                None
            },
        };
        count += 1;
    }
    if !numeric {
        return Ok(ignored());
    }
    if final_byte == b'q' {
        if !cursor_style || !plain || count != 1 {
            return Ok(ignored());
        }
        let field = groups[0].first;
        let action = match field.value {
            Some(n @ 0..=6) if !field.spelling.is_empty() => Csi::CursorStyle(n),
            _ => Csi::Ignored,
        };
        return Ok(Unit::Csi(action, Marker::Quoted));
    }
    let groups = &groups[..count];
    let first = groups[0].first.movement();
    let second = groups.get(1).map_or(0, |group| group.first.movement());
    let amount = first.max(1);
    let start = amount - 1;
    let delta = amount as isize;
    let movement = |rows, columns, line_start| {
        Csi::Edit(Edit::Move {
            rows,
            columns,
            line_start,
        })
    };
    let position = |row, column| Csi::Edit(Edit::Position { row, column });
    let shift = |shift, down| {
        Csi::Edit(Edit::ShiftRows {
            count: amount,
            shift,
            down,
        })
    };
    let erase = match first {
        0 => Some(EraseRange::After),
        1 => Some(EraseRange::Before),
        2 => Some(EraseRange::All),
        _ => None,
    };

    // The marker describes the received command even if its arguments
    // make the display action ineligible.
    let single = |name, action| {
        (
            Marker::Named(name),
            if plain && count == 1 {
                action
            } else {
                Csi::Ignored
            },
        )
    };
    let pair = |action| {
        if plain && count <= 2 {
            action
        } else {
            Csi::Ignored
        }
    };
    let (marker, action) = match final_byte {
        b'A' => single(b"CUU", movement(-delta, 0, false)),
        b'B' => single(b"CUD", movement(delta, 0, false)),
        b'C' => single(b"CUF", movement(0, delta, false)),
        b'D' => single(b"CUB", movement(0, -delta, false)),
        b'E' => single(b"CNL", movement(delta, 0, true)),
        b'F' => single(b"CPL", movement(-delta, 0, true)),
        b'G' => single(b"CHA", position(None, Some(start))),
        b'`' => single(b"HPA", position(None, Some(start))),
        b'd' => single(b"VPA", position(Some(start), None)),
        b'H' | b'f' => (
            Marker::Named(if final_byte == b'H' { b"CUP" } else { b"HVP" }),
            pair(position(Some(start), Some(second.max(1) - 1))),
        ),
        b'@' => single(
            b"ICH",
            Csi::Edit(Edit::ShiftCells {
                count: amount,
                insert: true,
            }),
        ),
        b'P' => single(
            b"DCH",
            Csi::Edit(Edit::ShiftCells {
                count: amount,
                insert: false,
            }),
        ),
        b'X' => single(b"ECH", Csi::Edit(Edit::EraseCells(amount))),
        b'L' => single(b"IL", shift(RowShift::LineEdit, true)),
        b'M' => single(b"DL", shift(RowShift::LineEdit, false)),
        b'J' => single(
            b"ED",
            match erase {
                Some(range) => Csi::Edit(Edit::EraseScreen(range)),
                None if first == 3 => Csi::Edit(Edit::ClearScrollback),
                None => Csi::Ignored,
            },
        ),
        b'K' => single(
            b"EL",
            erase.map_or(Csi::Ignored, |range| Csi::Edit(Edit::EraseRow(range))),
        ),
        b'S' => single(b"SU", shift(RowShift::Scroll, false)),
        b'T' => single(b"SD", shift(RowShift::Scroll, true)),
        b'I' => single(
            b"CHT",
            Csi::Edit(Edit::MoveTabs {
                count: amount,
                forward: true,
            }),
        ),
        b'Z' => single(
            b"CBT",
            Csi::Edit(Edit::MoveTabs {
                count: amount,
                forward: false,
            }),
        ),
        b'g' => single(
            b"TBC",
            match first {
                0 => Csi::Edit(Edit::ClearTab),
                3 => Csi::Edit(Edit::ClearTabs),
                _ => Csi::Ignored,
            },
        ),
        b'b' => single(b"REP", Csi::Repeat(amount)),
        b'm' => {
            apply_sgr(groups, &mut style);
            (Marker::Named(b"SGR"), Csi::Rendition(style))
        }
        b'h' | b'l' => {
            let set = final_byte == b'h';
            let marker = Marker::Named(if set { b"SM" } else { b"RM" });
            if plain {
                return Ok(Unit::Modes(modes(groups, private), set, Some(marker)));
            }
            (marker, Csi::Ignored)
        }
        b'c' => single(
            b"DA",
            match (private, groups[0].first.value) {
                (false, Some(0)) => Csi::Reply(Reply::Attributes),
                _ => Csi::Ignored,
            },
        ),
        b'n' => single(
            b"DSR",
            match (private, groups[0].first.value) {
                (false, Some(5)) => Csi::Reply(Reply::Status),
                (_, Some(6)) => Csi::Reply(Reply::Position(private)),
                _ => Csi::Ignored,
            },
        ),
        b'r' => (
            Marker::Quoted,
            pair(Csi::Edit(Edit::Margins {
                top: start,
                bottom: second.checked_sub(1),
            })),
        ),
        b's' | b'u' if parameters.is_empty() => {
            return Ok(Unit::cursor_save_restore(final_byte == b's', Some(Marker::Quoted)));
        }
        b's' | b'u' => (Marker::Quoted, Csi::Ignored),
        _ => return Ok(ignored()),
    };
    Ok(Unit::Csi(action, marker))
}

fn modes(groups: &[Group<'_>], private: bool) -> [Option<Mode>; 32] {
    let display = |mode| Some(Mode::Display(mode));
    let mut modes = [None; 32];
    for (slot, group) in modes.iter_mut().zip(groups) {
        *slot = match (private, group.first.value) {
            (true, Some(7)) => display(DisplayMode::Wrap),
            (true, Some(25)) => display(DisplayMode::Cursor),
            (true, Some(2004)) => display(DisplayMode::Paste),
            (true, Some(1)) => display(DisplayMode::ApplicationCursor),
            (true, Some(6)) => display(DisplayMode::Origin),
            (true, Some(1048)) => Some(Mode::ScreenCursor(CursorMode::SaveRestore)),
            (true, Some(9)) => display(DisplayMode::Mouse(9)),
            (true, Some(1000)) => display(DisplayMode::Mouse(1000)),
            (true, Some(1002)) => display(DisplayMode::Mouse(1002)),
            (true, Some(1003)) => display(DisplayMode::Mouse(1003)),
            (true, Some(1006)) => display(DisplayMode::MouseCoordinates),
            (true, Some(47)) => Some(Mode::ScreenCursor(CursorMode::Switch)),
            (true, Some(1047)) => Some(Mode::ScreenCursor(CursorMode::ClearOnReturn)),
            (true, Some(1049)) => Some(Mode::ScreenCursor(CursorMode::SaveAndSwitch)),
            (false, Some(4)) => display(DisplayMode::Insert),
            (false, Some(20)) => display(DisplayMode::Newline),
            _ => None,
        };
    }
    modes
}

const PALETTE: [u32; 16] = [
    0x000000, 0xcd0000, 0x00cd00, 0xcdcd00, 0x0000ee, 0xcd00cd, 0x00cdcd, 0xe5e5e5, 0x7f7f7f,
    0xff0000, 0x00ff00, 0xffff00, 0x5c5cff, 0xff00ff, 0x00ffff, 0xffffff,
];
fn color(fields: &[Field<'_>], colon: bool) -> Option<u32> {
    if fields.len() == 2 && fields[0].value == Some(5) && !fields[1].spelling.is_empty() {
        let index = fields[1].value?;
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
    let fields =
        if fields.len() == 5 && colon && fields[0].value == Some(2) && fields[1].value == Some(0) {
            &fields[1..]
        } else if fields.len() == 4 && fields[0].value == Some(2) {
            fields
        } else {
            return None;
        };
    if fields[1..].iter().any(|v| v.spelling.is_empty()) {
        return None;
    }
    let (r, g, b) = (fields[1].value?, fields[2].value?, fields[3].value?);
    if r > 255 || g > 255 || b > 255 {
        return None;
    }
    Some((r as u32) << 16 | (g as u32) << 8 | b as u32)
}
fn apply_sgr(parts: &[Group<'_>], style: &mut Style) {
    let mut index = 0;
    while index < parts.len() {
        let group = parts[index];
        let command = group.first.value.unwrap_or(usize::MAX);
        if command == 38 || command == 48 {
            let selected = if group.grouped {
                group.color
            } else {
                let rest = &parts[index + 1..];
                let length = match rest
                    .first()
                    .filter(|g| !g.grouped)
                    .and_then(|g| g.first.value)
                {
                    Some(2) => 4,
                    Some(5) => 2,
                    _ => 1,
                };
                index += length.min(rest.len());
                rest.get(..length)
                    .filter(|args| args.iter().all(|g| !g.grouped))
                    .and_then(|args| {
                        let mut fields = [Field::default(); 4];
                        for (dest, arg) in fields.iter_mut().zip(args) {
                            *dest = arg.first;
                        }
                        color(&fields[..length], false)
                    })
            };
            if let Some(value) = selected {
                if command == 38 {
                    style.fg = 0x01000000 | value;
                } else {
                    style.bg = 0x01000000 | value;
                }
            }
        } else if !group.grouped {
            match command {
                0 => {
                    *style = Style::default();
                }
                30..=37 | 90..=97 => {
                    style.fg = 0x01000000
                        | PALETTE[if command >= 90 {
                            command - 82
                        } else {
                            command - 30
                        }];
                }
                40..=47 | 100..=107 => {
                    style.bg = 0x01000000
                        | PALETTE[if command >= 100 {
                            command - 92
                        } else {
                            command - 40
                        }];
                }
                39 => {
                    style.fg = 0;
                }
                49 => {
                    style.bg = 0;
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
                    }
                }
            }
        }
        index += 1;
    }
}
