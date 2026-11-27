//! Golden bitstreams from meshoptimizer's encoder and `demo/tests.cpp`.

use baozi_import::{ImportError, ImportErrorKind};

use super::{Filter, Mode, decode, decode_with_cancel, validate_layout};

const ATTRIBUTES: &[u8] = &[
    0xa0, 0x00, 0x00, 0x00, 0x00, 0x55, 0x55, 0x55, 0x55, 0x2a, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa,
    0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa,
    0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa,
    0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa,
    0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0x02, 0x00, 0x00, 0x40, 0x04, 0x44, 0x44,
    0xff, 0x44, 0x44, 0x44, 0x44, 0x8e, 0x85, 0x00, 0x00, 0x30, 0x00, 0x6f, 0x03, 0x00, 0x00, 0x00,
    0x00, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10,
    0x00, 0x05, 0xaa, 0xaa, 0xaa, 0xaa, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x9a, 0xe6, 0x07, 0x35,
];

const TRIANGLES_V0: &[u8] = &[
    0xe0, 0xf0, 0x10, 0xfe, 0xff, 0xf0, 0x0c, 0xff, 0x02, 0x02, 0x02, 0x00, 0x76, 0x87, 0x56, 0x67,
    0x78, 0xa9, 0x86, 0x65, 0x89, 0x68, 0x98, 0x01, 0x69, 0x00, 0x00,
];
const TRIANGLES_V1: &[u8] = &[
    0xe1, 0xf0, 0x10, 0xfe, 0x1f, 0x3d, 0x00, 0x0a, 0x00, 0x76, 0x87, 0x56, 0x67, 0x78, 0xa9, 0x86,
    0x65, 0x89, 0x68, 0x98, 0x01, 0x69, 0x00, 0x00,
];
const INDICES: &[u8] = &[
    0xd1, 0x00, 0x04, 0xcd, 0x01, 0x04, 0x07, 0x98, 0x1f, 0x00, 0x00, 0x00, 0x00,
];
const WIDE_INDICES: &[u8] = &[
    0xd1, 0x00, 0x04, 0xcd, 0x01, 0x04, 0x07, 0x98, 0x1f, 0x83, 0x02, 0x41, 0xdc, 0xe0, 0xff, 0xff,
    0x0f, 0x01, 0x00, 0x00, 0x00, 0x00,
];

const OCT8: &[u8] = &[
    0xa0, 0x01, 0x0c, 0x00, 0x00, 0x00, 0x1c, 0x01, 0x3c, 0x00, 0x00, 0x00, 0x8b, 0x71, 0x00, 0x01,
    0x3c, 0x00, 0x00, 0x00, 0x91, 0x6f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x01, 0x7f, 0x80,
];
const OCT16: &[u8] = &[
    0xa0, 0x01, 0x08, 0x00, 0x00, 0x00, 0x01, 0x0c, 0x00, 0x00, 0x00, 0x0f, 0x01, 0x3c, 0x00, 0x00,
    0x00, 0x9a, 0x3c, 0x01, 0x30, 0x00, 0x00, 0x00, 0x0e, 0x00, 0x00, 0x01, 0x3c, 0x00, 0x00, 0x00,
    0xcf, 0x60, 0x01, 0x3c, 0x00, 0x00, 0x00, 0xed, 0x13, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x01, 0x00, 0xff, 0x07, 0x00, 0x80,
];
const QUAT: &[u8] = &[
    0xa0, 0x01, 0x0f, 0x00, 0x00, 0x00, 0x3d, 0x5a, 0x01, 0x0f, 0x00, 0x00, 0x00, 0x0e, 0x0d, 0x01,
    0x3f, 0x00, 0x00, 0x00, 0x9e, 0x99, 0x26, 0x01, 0x3f, 0x00, 0x00, 0x00, 0x10, 0x0d, 0x0a, 0x01,
    0x03, 0x00, 0x00, 0x00, 0x3b, 0x01, 0x01, 0x00, 0x00, 0x00, 0x01, 0x2a, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0x00, 0x00, 0xfc, 0x07,
];
const EXP: &[u8] = &[
    0xa0, 0x01, 0x3c, 0x00, 0x00, 0x00, 0x11, 0x12, 0x01, 0x18, 0x00, 0x00, 0x00, 0x01, 0x1c, 0x00,
    0x00, 0x00, 0xfd, 0x01, 0x3c, 0x00, 0x00, 0x00, 0x04, 0xcb, 0x01, 0x3c, 0x00, 0x00, 0x00, 0x07,
    0x08, 0x01, 0x18, 0x00, 0x00, 0x00, 0x01, 0x3c, 0x00, 0x00, 0x00, 0xfe, 0xfd, 0x01, 0x1c, 0x00,
    0x00, 0x00, 0xcc, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03,
    0x00, 0x00, 0xff,
];
const EXP_SHARED_ZERO: &[u8] = &[
    0xa0, 0x00, 0x01, 0x3c, 0x00, 0x00, 0x00, 0x10, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00, 0xf5, 0x00, 0x00, 0x00, 0x8e,
];

fn decode_bytes(source: &[u8], count: usize, stride: usize, mode: Mode, filter: Filter) -> Vec<u8> {
    let mut output = vec![0xcc; count * stride];
    decode(source, &mut output, count, stride, mode, filter).unwrap();
    output
}

fn assert_indices(source: &[u8], expected: &[u32], mode: Mode, stride: usize) {
    let decoded = decode_bytes(source, expected.len(), stride, mode, Filter::None);
    for (bytes, index) in decoded.chunks_exact(stride).zip(expected) {
        assert_eq!(bytes, &index.to_le_bytes()[..stride]);
    }
}

#[test]
fn attribute_lanes_cross_the_block_and_partial_group_boundaries() {
    let output = decode_bytes(ATTRIBUTES, 273, 4, Mode::Attributes, Filter::None);
    for (vertex, row) in output.as_chunks::<4>().0.iter().enumerate() {
        let third = match vertex {
            6 => 88,
            0..16 => 7 + 2 * vertex as u8,
            16..249 => 37,
            _ => 237,
        };
        let fourth = if vertex < 16 {
            53 + 8 * vertex as u8
        } else {
            173
        };
        assert_eq!(
            *row,
            [0x9a, 230u8.wrapping_add(vertex as u8), third, fourth],
            "vertex {vertex}"
        );
    }
}

#[test]
fn triangle_versions_decode_legacy_and_restart_codes() {
    for stride in [2, 4] {
        assert_indices(
            TRIANGLES_V0,
            &[0, 1, 2, 2, 1, 3, 4, 6, 5, 7, 8, 9],
            Mode::Triangles,
            stride,
        );
        assert_indices(
            TRIANGLES_V1,
            &[0, 1, 2, 2, 1, 3, 0, 1, 2, 2, 1, 5, 2, 1, 4],
            Mode::Triangles,
            stride,
        );
    }
}

#[test]
fn index_sequences_switch_baselines_and_wrap_without_truncating() {
    let mut legacy = INDICES.to_vec();
    legacy[0] = 0xd0;
    for stream in [INDICES, &legacy] {
        assert_indices(stream, &[0, 1, 51, 2, 49, 1000], Mode::Indices, 2);
    }
    let expected = [0, 1, 51, 2, 49, 1000, 0xffff_fff0, 0, 0x3fff_ffff, 0];
    assert_indices(WIDE_INDICES, &expected, Mode::Indices, 4);
    let mut narrow = [0; 20];
    assert!(
        decode(
            WIDE_INDICES,
            &mut narrow,
            10,
            2,
            Mode::Indices,
            Filter::None
        )
        .is_err()
    );
}

#[test]
fn octahedral_filters_preserve_the_fourth_component() {
    let output = decode_bytes(OCT8, 3, 4, Mode::Attributes, Filter::Octahedral);
    let expected = [0, 1, 127, -128, 0, -97, 82, 55, 1, -126, -15, -1];
    for (index, (&actual, expected)) in output.iter().zip(expected).enumerate() {
        assert!(i16::from(actual as i8).abs_diff(expected) <= u16::from(index % 4 != 3));
    }

    let output = decode_bytes(OCT16, 3, 8, Mode::Attributes, Filter::Octahedral);
    let expected = [
        0, 16, 32767, -32768, 0, 32621, 3088, 2456, -2528, 0, -32669, -56,
    ];
    for (index, (&bytes, expected)) in output.as_chunks::<2>().0.iter().zip(expected).enumerate() {
        assert!(i16::from_le_bytes(bytes).abs_diff(expected) <= u16::from(index % 4 != 3));
    }
}

#[test]
fn quaternion_filter_restores_each_of_the_four_cyclic_positions() {
    let output = decode_bytes(QUAT, 4, 8, Mode::Attributes, Filter::Quaternion);
    let expected = [
        32767, 0, -11, 0, 0, 25013, 0, 21166, 11, 0, 23504, 22830, 158, 14715, -340, 29275,
    ];
    for (&bytes, expected) in output.as_chunks::<2>().0.iter().zip(expected) {
        assert!(i16::from_le_bytes(bytes).abs_diff(expected) <= 1);
    }
}

#[test]
fn exponential_filter_decodes_signed_fields_and_every_word_in_a_row() {
    let output = decode_bytes(EXP, 3, 8, Mode::Attributes, Filter::Exponential);
    let expected = [
        0u32,
        0x3fc0_0000,
        0xc210_0000,
        0x49ff_fffe,
        0x9900_0000,
        0x7240_0000,
    ];
    for (&bytes, expected) in output.as_chunks::<4>().0.iter().zip(expected) {
        assert_eq!(bytes, expected.to_le_bytes());
    }
}

#[test]
fn exponential_filter_accepts_reference_encoder_shared_zero_exponents() {
    let output = decode_bytes(EXP_SHARED_ZERO, 3, 8, Mode::Attributes, Filter::Exponential);
    for (&bytes, expected) in output
        .as_chunks::<4>()
        .0
        .iter()
        .zip([1.0f32, 0.0, 2.0, 0.0, 4.0, 0.0])
    {
        assert_eq!(bytes, expected.to_le_bytes());
    }
}

fn cancel_at(checkpoint: usize) -> impl FnMut() -> Result<(), ImportError> {
    let mut calls = 0;
    move || {
        calls += 1;
        if calls == checkpoint {
            Err(ImportErrorKind::Cancelled.into())
        } else {
            Ok(())
        }
    }
}

#[test]
fn cancellation_stops_before_the_next_attribute_block() {
    let mut output = [0xcc; 273 * 4];
    let error = decode_with_cancel(
        ATTRIBUTES,
        &mut output,
        273,
        4,
        Mode::Attributes,
        Filter::None,
        cancel_at(2),
    )
    .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    assert_eq!(&output[..4], &[0x9a, 0xe6, 7, 53]);
    assert_eq!(output[256 * 4..], [0xcc; 17 * 4]);
}

#[test]
fn cancellation_stops_before_the_next_index_batch() {
    for (mode, header, code, row_elements, tail) in [
        (Mode::Triangles, 0xe1, 0xf0, 3, 16),
        (Mode::Indices, 0xd1, 0, 1, 4),
    ] {
        let records = 4097;
        let mut source = vec![code; 1 + records];
        source[0] = header;
        source.resize(source.len() + tail, 0);
        let mut output = vec![0xcc; records * row_elements * 2];
        let error = decode_with_cancel(
            &source,
            &mut output,
            records * row_elements,
            2,
            mode,
            Filter::None,
            cancel_at(2),
        )
        .unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
        assert_eq!(&output[..2], &[0, 0]);
        assert_eq!(
            output[4096 * row_elements * 2..],
            [0xcc; 6][..row_elements * 2]
        );
    }
}

#[test]
fn cancellation_stops_before_the_next_filter_batch() {
    let count = 4097;
    let mut source = vec![0; 1 + 16 * 16 + 4 + 32];
    source[0] = 0xa0;
    source
        .last_chunk_mut::<4>()
        .unwrap()
        .copy_from_slice(&[2, 3, 7, 4]);
    let mut output = vec![0xcc; count * 4];
    let error = decode_with_cancel(
        &source,
        &mut output,
        count,
        4,
        Mode::Attributes,
        Filter::Octahedral,
        cancel_at(19),
    )
    .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    assert_eq!(output[..4], [62, 92, 62, 4]);
    assert_eq!(output[4096 * 4..], [2, 3, 7, 4]);
}

#[test]
fn validates_layout_before_decoding_or_allocating() {
    assert!(validate_layout(1, 256, Mode::Attributes, Filter::None).is_ok());
    assert!(validate_layout(3, 2, Mode::Triangles, Filter::None).is_ok());
    assert!(validate_layout(1, 252, Mode::Attributes, Filter::Exponential).is_ok());
    for (count, stride, mode, filter) in [
        (0, 4, Mode::Attributes, Filter::None),
        (usize::MAX, 4, Mode::Attributes, Filter::None),
        (1, 0, Mode::Attributes, Filter::None),
        (1, 5, Mode::Attributes, Filter::None),
        (1, 260, Mode::Attributes, Filter::None),
        (4, 4, Mode::Triangles, Filter::None),
        (3, 8, Mode::Triangles, Filter::None),
        (3, 4, Mode::Triangles, Filter::Octahedral),
        (1, 1, Mode::Indices, Filter::None),
        (1, 4, Mode::Indices, Filter::Exponential),
        (1, 12, Mode::Attributes, Filter::Octahedral),
        (1, 4, Mode::Attributes, Filter::Quaternion),
    ] {
        assert!(
            validate_layout(count, stride, mode, filter).is_err(),
            "{count}, {stride}, {mode:?}, {filter:?}"
        );
    }
    for len in [11, 13] {
        assert!(
            decode(
                INDICES,
                &mut vec![0; len],
                6,
                2,
                Mode::Indices,
                Filter::None
            )
            .is_err()
        );
    }
}

#[test]
fn rejects_truncated_overlong_and_unsupported_streams() {
    for (source, count, stride, mode, wrong_header) in [
        (ATTRIBUTES, 273, 4, Mode::Attributes, 0xa1),
        (TRIANGLES_V1, 15, 4, Mode::Triangles, 0xe2),
        (INDICES, 6, 2, Mode::Indices, 0xd2),
    ] {
        let mut output = vec![0; count * stride];
        for length in 0..source.len() {
            assert!(
                decode(
                    &source[..length],
                    &mut output,
                    count,
                    stride,
                    mode,
                    Filter::None
                )
                .is_err(),
                "{mode:?} accepted prefix {length}"
            );
        }
        let mut overlong = source.to_vec();
        overlong.push(0);
        assert!(decode(&overlong, &mut output, count, stride, mode, Filter::None).is_err());
        let mut version = source.to_vec();
        version[0] = wrong_header;
        assert!(decode(&version, &mut output, count, stride, mode, Filter::None).is_err());
    }
}

#[test]
fn rejects_unterminated_or_overflowing_index_varints() {
    for payload in [
        &[0x80][..],
        &[0x80, 0x80, 0x80, 0x80, 0x10],
        &[0x80, 0x80, 0x80, 0x80, 0x80],
    ] {
        let source = [&[0xd1], payload, &[0; 4]].concat();
        assert!(decode(&source, &mut [0; 4], 1, 4, Mode::Indices, Filter::None).is_err());
    }
}

#[test]
fn rejects_uninitialized_triangle_history_and_invalid_codeaux_tables() {
    for (code, first_entry, last_entry) in
        [(0x00, 0, 0), (0xf0, 0x10, 0), (0xf0, 0x0f, 0), (0xf0, 0, 1)]
    {
        let mut source = [0; 18];
        source[..3].copy_from_slice(&[0xe1, code, first_entry]);
        source[17] = last_entry;
        assert!(decode(&source, &mut [0; 12], 3, 4, Mode::Triangles, Filter::None).is_err());
    }
}

#[test]
fn rejects_filter_parameters_outside_the_specification() {
    for (row, filter) in [
        (&[0, 0, 0, 7][..], Filter::Octahedral),
        (&[8, 0, 7, 0], Filter::Octahedral),
        (&[0, 0, 0, 0, 0, 0, 3, 0], Filter::Quaternion),
        (&[0, 0, 0, 101], Filter::Exponential),
    ] {
        let stride = row.len();
        let mut source = vec![0; 1 + stride + 32];
        source[0] = 0xa0;
        source[33..].copy_from_slice(row);
        assert!(
            decode(
                &source,
                &mut [0; 8][..stride],
                1,
                stride,
                Mode::Attributes,
                filter
            )
            .is_err()
        );
    }
}

#[test]
fn uses_the_extension_wire_names_and_default_filter() {
    for (name, mode) in [
        ("\"ATTRIBUTES\"", Mode::Attributes),
        ("\"TRIANGLES\"", Mode::Triangles),
        ("\"INDICES\"", Mode::Indices),
    ] {
        assert_eq!(serde_json::from_str::<Mode>(name).unwrap(), mode);
    }
    for (name, filter) in [
        ("\"NONE\"", Filter::None),
        ("\"OCTAHEDRAL\"", Filter::Octahedral),
        ("\"QUATERNION\"", Filter::Quaternion),
        ("\"EXPONENTIAL\"", Filter::Exponential),
    ] {
        assert_eq!(serde_json::from_str::<Filter>(name).unwrap(), filter);
    }
    assert_eq!(Filter::default(), Filter::None);
}

#[test]
fn declared_streams_require_a_minimum_payload_before_output_allocation() {
    for (mode, count, stride, header, minimal_length) in [
        (Mode::Attributes, 65, 256, 0xa0, 1025),
        (Mode::Triangles, 144, 2, 0xe1, 65),
        (Mode::Indices, 144, 4, 0xd1, 149),
    ] {
        let mut stream = vec![0; minimal_length];
        stream[0] = header;
        super::check_stream(&stream, count, stride, mode, Filter::None).unwrap();
        stream.pop();
        assert!(super::check_stream(&stream, count, stride, mode, Filter::None).is_err());
    }
}

#[test]
fn accepts_index_varints_with_zero_padding_within_32_bits() {
    let sequence = [0xd1, 0x80, 0, 0, 0, 0, 0];
    assert_eq!(
        decode_bytes(&sequence, 1, 2, Mode::Indices, Filter::None),
        [0, 0]
    );
    let mut triangle = [0; 21];
    triangle[..5].copy_from_slice(&[0xe1, 0xfe, 0xf0, 0x80, 0]);
    assert_eq!(
        decode_bytes(&triangle, 3, 2, Mode::Triangles, Filter::None),
        [0, 0, 0, 0, 1, 0]
    );
}
