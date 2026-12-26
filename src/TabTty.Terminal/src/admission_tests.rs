use super::*;
use crate::test_effects::utf16le;

#[test]
fn recording_growth_covers_the_managed_chunk_contract() {
    let empty = TextLog::new();
    for line in include_str!("../../../tests/fixtures/recording-chunks.txt").lines() {
        let (bytes, chunks) = line.split_once(' ').unwrap();
        let bytes = bytes.parse::<usize>().unwrap();
        let chunks = chunks.parse::<usize>().unwrap();
        let expected = if bytes == 0 { 0 } else {
            (bytes * 2).max(8) + bytes + chunks * 48 + 64
        };
        assert_eq!(empty.peak_growth(bytes), expected as u64, "{bytes} bytes");
    }
}

#[test]
fn text_admission_adds_the_same_charge_for_equal_length_commands() {
    let estimate = |bytes: &[u8], record_text| {
        let mut display = Model::new(80, 5, 1000, 1);
        if record_text { display.begin_part(2, 1).unwrap(); }
        let mut plan = crate::ReceivePlan::default();
        assert_eq!(unsafe {
            crate::tc_receive_plan((&mut display as *mut Model).cast(),
                0, bytes.as_ptr(), bytes.len() as u32, 0, std::ptr::null_mut(), 1, &mut plan)
        }, 0);
        plan.display_bytes
    };
    let scroll = b"\x1b[100S";
    let position = b"\x1b[100G";
    let extra = |input: &[u8]| estimate(input, true) - estimate(input, false);
    assert!(estimate(scroll, true) > estimate(position, true));
    assert_eq!(extra(scroll), extra(position));
}

#[test]
fn received_edits_fit_the_preflight_allowance_when_split_or_batched() {
    let insert = b"\x1b[2;1H\x1b[L\x1b[L\x1b[1;4r";
    let insert_text = r#"!!![[CUP:2;1]]!!!![[IL]]!!!![[IL]]!!!![[CSI:"1;4r"]]!!"#;
    for split in [true, false] {
        let mut model = Model::new(3, 24, 100, 1);
        model.begin_part(2, 1).unwrap();
        model.feed(0, b"AAABBB\r\n\x1b[H!", 0).unwrap();
        assert_eq!(model.text_log.bytes, utf16le("AAABBB\r\n!![[CUP]]!!"));
        let scroll = b"\x1b[2T";
        let packets = if split { vec![insert.to_vec(), scroll.to_vec()] } else { vec![[insert.as_slice(), scroll].concat()] };
        let mut seen = Vec::new();
        for packet in packets {
            let limit = model.preflight(0, 0, &packet, 0).unwrap();
            model.set_limit(limit).unwrap();
            model.admit(0, 0, &packet, 0).unwrap();
            model.feed(0, &packet, 0).unwrap();
            assert!(model.quota_bytes() <= limit);
            seen.extend_from_slice(&model.text_log.bytes);
        }
        assert_eq!(seen, utf16le(&format!("{insert_text}!![[SD:2]]!!")));
    }
}

#[test]
fn printable_ascii_cluster_count_keeps_unicode_boundaries_exact() {
    let unicode = Unicode::new();
    for start in 0..95 {
        let text: Vec<u16> = (0..1024)
            .map(|index| 32 + ((start + index) % 95) as u16)
            .collect();
        assert_eq!(unicode.count_utf16(&text), text.len());
    }
    for (text, expected) in [
        ("", 0),
        (" A  B ~ ", 8),
        ("\r\n", 1),
        ("A\u{7f}B", 3),
        ("\u{600}ABC", 3),
        ("A\u{301}B", 2),
        ("界 A", 3),
        ("\u{1f469}\u{200d}\u{1f4bb} X", 3),
    ] {
        assert_eq!(
            unicode.count_utf16(&text.encode_utf16().collect::<Vec<_>>()),
            expected
        );
    }
    assert_eq!(unicode.count_utf16(&[0xd800, 0xdc00]), 1);
    assert_eq!(unicode.count_utf16(&[0xd800, 0x20]), 2);
}

#[test]
fn prepared_payload_is_owned_and_compared_exactly() {
    let mut model = Model::new(120, 40, 5000, 1);
    model.feed(0, b"before", 0).unwrap();
    let mut payload = *b"ABCDEF";
    let flags = 128 << 8;
    let required = model.preflight(0, 0, &payload, flags).unwrap();
    model.set_limit(required).unwrap();
    payload.copy_from_slice(b"\x1b[6nXY");
    assert_eq!(model.admit(0, 0, &payload, flags), Err(4));
    assert_eq!(model.feed_bytes, 6);
    assert_eq!(model.sources[0].stream.parser.escape, super::ParserState::Ground);
}

#[test]
fn prepared_admission_rechecks_allowance_source_and_flags() {
    let mut model = Model::new(120, 40, 5000, 1);
    model.feed(0, b"before", 0).unwrap();
    model.feed(1, b"\x1b[6", 0).unwrap();
    let flags = 128 << 8;
    let required = model.preflight(0, 0, b"n", flags).unwrap();
    model.set_limit(model.quota_bytes()).unwrap();
    assert_eq!(model.admit(0, 0, b"n", flags), Err(UNSUPPORTED));
    model.set_limit(required).unwrap();
    model.admit(0, 0, b"n", flags).unwrap();
    assert_eq!(model.admit(0, 1, b"n", flags), Err(4));
    model.preflight(0, 0, b"n", flags).unwrap();
    assert_eq!(model.admit(0, 0, b"n", flags | 1), Err(1));
    assert_eq!(model.sources[1].stream.parser.escape, super::ParserState::Csi);
}

#[test]
fn prepared_admission_does_not_survive_state_or_capacity_changes() {
    let mut model = Model::new(8, 4, 100, 1);
    let first = model.preflight(0, 0, b"X", 0).unwrap();
    model.resize(1024, 4).unwrap();
    assert!(model.preflight(0, 0, b"X", 0).unwrap() > first);
    model.snapshot().unwrap();
    assert!(!model.prepared.valid);
    model.preflight(0, 0, b"X", 0).unwrap();
    model.prepare_history([101, 103], true).unwrap();
    assert!(!model.prepared.valid);
    model.preflight(0, 0, b"n", 128 << 8).unwrap();
    model.feed(0, b"\x1b[6", 0).unwrap();
    assert_eq!(model.admit(0, 0, b"n", 128 << 8), Err(4));
}

#[test]
fn prepared_admission_is_bounded_and_operation_specific() {
    let mut model = Model::new(120, 40, 5000, 1);
    model.preflight(0, 0, &[b'x'; 1025], 0).unwrap();
    assert!(!model.prepared.valid);
    model.preflight(0, 0, &[b'x'; 1024], 0).unwrap();
    assert!(model.prepared.valid);
    model.preflight(1, 0, &[], 0).unwrap();
    assert_eq!(model.prepared.operation, 1);
    model.complete(0).unwrap();
    assert_eq!(model.admit(0, 0, &[], 0), Err(UNSUPPORTED));
}

#[test]
fn preparing_or_rejecting_a_resize_does_not_consume_received_data() {
    let mut model = Model::new(8, 2, 3, 1);
    model.begin_part(2, 1).unwrap();
    model.feed(0, b"abcdefgh", 0).unwrap();
    assert_eq!(model.text_log.bytes, utf16le("abcdefgh"));
    model.feed(0, b"ijklmnopqrstuvwx\x1b[", 0).unwrap();
    assert_eq!(model.text_log.bytes, utf16le("ijklmnopqrstuvwx"));
    let pending = model.prepare_resize(4, 2).unwrap();
    model.snapshot().unwrap();
    assert_eq!(model.apply_resize(pending), Err(1));
    assert_eq!(model.text_log.bytes, utf16le("ijklmnopqrstuvwx"));
    model.resize(4, 2).unwrap();
    assert!(model.text_log.bytes.is_empty());
    model.feed(0, b"3G\n", 0).unwrap();
    assert_eq!(model.text_log.bytes, utf16le("!![[CHA:3]]!!\n"));
}

#[test]
fn reflow_preserves_the_received_format_character_without_reemission() {
    let mut model = Model::new(4, 1, 3, 1);
    model.begin_part(2, 1).unwrap();
    model.feed(0, "abcd\u{feff}".as_bytes(), 0).unwrap();
    assert_eq!(model.text_log.bytes, utf16le("abcd\u{feff}"));
    model.feed(0, b"efghi", 0).unwrap();
    assert_eq!(model.text_log.bytes, utf16le("efghi"));
    model.resize(8, 1).unwrap();
    assert!(model.text_log.bytes.is_empty());
    model.feed(0, b"\n", 0).unwrap();
    assert_eq!(model.text_log.bytes, utf16le("\n"));
}

fn assert_probe_equal(left: &Probe, right: &Probe) {
    assert_eq!(left.pending, right.pending);
    assert_eq!(left.started, right.started);
    assert_eq!(left.parser, right.parser);
    assert_eq!(left.parameter_count, right.parameter_count);
    assert_eq!(
        left.parameters[..left.parameter_count],
        right.parameters[..right.parameter_count]
    );
    let (mut lhs, mut rhs) = (left.previous, right.previous);
    lhs.preview(&left.model.unicode, 0x301);
    rhs.preview(&right.model.unicode, 0x301);
    assert_eq!(lhs.spelling(), rhs.spelling());
    assert_eq!(
        left.previous.spelling(),
        right.previous.spelling()
    );
    assert_eq!(left.reply_count, right.reply_count);
    assert_eq!(left.row_moves, right.row_moves);
    assert_eq!(left.screen_changes, right.screen_changes);
    assert_eq!(left.repeated_bytes, right.repeated_bytes);
    assert_eq!(left.parked_resize, right.parked_resize);
}

fn check_preview(model: &Model, payload: &[u8]) {
    let mut bulk = Probe::new(model);
    let mut scalar = Probe::new(model);
    scalar.select_source(0);
    let actual = bulk.decode_source(0, payload, false);
    let mut expected = Ok(());
    for byte in payload {
        expected = scalar.decode(std::slice::from_ref(byte), false);
        if expected.is_err() {
            break;
        }
    }
    assert_eq!(actual, expected);
    assert_probe_equal(&bulk, &scalar);
}

#[test]
fn ascii_preview_matches_scalar_parser_for_partial_and_independent_sources() {
    let prefixes = vec![
        Vec::new(),
        b"a".to_vec(),
        vec![0xe7],
        b"\x1b[3".to_vec(),
        b"\x1b]0;title".to_vec(),
        b"\x1b]0;title\x1b".to_vec(),
        "\u{600}".as_bytes().to_vec(),
        "\u{600}".repeat(255).into_bytes(),
        "\u{600}".repeat(256).into_bytes(),
        "\u{1f469}\u{200d}".as_bytes().to_vec(),
    ];
    let suffixes = vec![
        b" printable ASCII text ~ ".to_vec(),
        "ABC\u{301}\u{fe0f}\u{fe0e}DEF\r\n".as_bytes().to_vec(),
        b"\x1b[31mHELLO\x1b[0m WORLD\r\n".to_vec(),
        b"\x1b]0;ignored\x07HELLO\x1b[?2004h".to_vec(),
        vec![0x95, 0x8c, b'A', b'B', 0xff, b'C'],
        format!("AB{}", "\u{301}".repeat(256)).into_bytes(),
    ];
    for prefix in &prefixes {
        for other in [&b""[..], &b"Q"[..], "\u{600}".as_bytes()] {
            let mut model = Model::new(120, 40, 5000, 1);
            model.feed(0, prefix, 0).unwrap();
            if !other.is_empty() && model.feed(1, other, 0).is_err() {
                continue;
            }
            for suffix in &suffixes {
                check_preview(&model, suffix);
            }
        }
    }
}

#[test]
fn ascii_preview_matches_scalar_parser_for_deterministic_byte_streams() {
    let mut model = Model::new(120, 40, 5000, 1);
    model.feed(0, "prefix\u{600}".as_bytes(), 0).unwrap();
    let mut seed = 0x5d924177u32;
    for _ in 0..256 {
        let mut bytes = Vec::new();
        for _ in 0..1024 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            bytes.push(if seed & 7 < 6 {
                32 + ((seed >> 8) % 95) as u8
            } else {
                (seed >> 16) as u8
            });
        }
        check_preview(&model, &bytes);
    }
}
