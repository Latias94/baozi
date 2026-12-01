use baozi_export::{ExportError, ExportErrorKind};

use super::{check_stream_bound, encode_attributes, encode_indices, encode_triangles};

#[test]
fn attributes_pack_each_group_mode_and_store_the_baseline_at_the_end() {
    let mut vertices = Vec::new();
    let mut third = 20u8;
    for vertex in 0..16u8 {
        third = third.wrapping_add_signed(match vertex {
            0 => 0,
            3 => -8,
            4 => 12,
            _ => 2,
        });
        let second = if vertex == 2 {
            254
        } else {
            u8::MAX.wrapping_add(vertex)
        };
        vertices.extend([17, second, third, (vertex % 2) * 128]);
    }

    let mut expected = vec![
        0xa0, 0, 1, 0x2f, 0xaa, 0xaa, 0xaa, 3, 8, 2, 0x04, 0x4f, 0xf4, 0x44, 0x44, 0x44, 0x44,
        0x44, 0x0f, 0x18, 3, 0,
    ];
    expected.extend([0xff; 15]);
    expected.extend([0; 28]);
    expected.extend([17, 0xff, 20, 0]);
    assert_eq!(
        encode_attributes(&vertices, 4, || Ok(())).unwrap(),
        expected
    );
}

#[test]
fn attributes_carry_the_last_vertex_into_a_partial_block() {
    let mut vertices = [0; 33 * 256];
    for (index, vertex) in vertices.as_chunks_mut::<256>().0.iter_mut().enumerate() {
        vertex[0] = if index == 32 {
            21
        } else {
            7 + index.min(15) as u8
        };
    }

    let mut expected = vec![0xa0, 1, 0x2a, 0xaa, 0xaa, 0xaa];
    expected.extend([0; 255]);
    expected.extend([1, 0x40, 0, 0, 0]);
    expected.extend([0; 255]);
    expected.push(7);
    expected.extend([0; 255]);
    assert_eq!(
        encode_attributes(&vertices, 256, || Ok(())).unwrap(),
        expected
    );
}

#[test]
fn triangles_preserve_corner_order_through_restarts_and_degenerate_edges() {
    let triangles = [
        [0, 1, 2],
        [5, 3, 4],
        [4, 3, 4],
        [4, 4, 3],
        [0, 1, 2],
        [2, 1, u32::MAX],
        [2, u32::MAX, u32::MAX - 1],
    ];
    let stream = encode_triangles(triangles.as_flattened(), || Ok(())).unwrap();
    let (body, table) = stream.split_last_chunk::<16>().unwrap();
    assert_eq!(
        body,
        [
            0xe1, 0xf0, 0xff, 0x10, 0x02, 0xfe, 0x1f, 0x0d, 0x0f, 10, 1, 0, 9
        ]
    );
    assert_eq!(table[0], 0);
    assert_eq!(table[14..], [0, 0]);
    assert!(
        table
            .iter()
            .all(|&value| value >> 4 < 15 && value & 15 < 15)
    );
}

#[test]
fn triangles_allow_full_width_indices_before_any_history_exists() {
    let indices = [u32::MAX, u32::MAX, 0x7fff_ffff];
    let stream = encode_triangles(&indices, || Ok(())).unwrap();
    let (body, _) = stream.split_last_chunk::<16>().unwrap();
    assert_eq!(body, [0xe1, 0xff, 0xff, 1, 0, 0xff, 0xff, 0xff, 0xff, 0x0f]);
}

#[test]
fn sequences_check_both_baselines_and_keep_the_signed_delta_boundary() {
    let indices = [1, u32::MAX, 0xbfff_ffff];
    let expected = [0xd1, 4, 3, 0xff, 0xff, 0xff, 0xff, 0x0f, 0, 0, 0, 0];
    assert_eq!(
        encode_indices(&indices, || Ok(())).unwrap().unwrap(),
        expected
    );
    assert_eq!(
        encode_indices(&[0x3fff_ffff], || Ok(())).unwrap().unwrap(),
        [0xd1, 0xfc, 0xff, 0xff, 0xff, 0x0f, 0, 0, 0, 0]
    );
    for index in [0x4000_0000, 0x8000_0000, 0xbfff_ffff] {
        assert!(encode_indices(&[index], || Ok(())).unwrap().is_none());
    }
    assert!(
        encode_indices(&[1, u32::MAX, 0x8000_0000], || Ok(()))
            .unwrap()
            .is_none()
    );
}

#[test]
fn empty_codec_streams_still_have_headers_and_tails() {
    for stride in [4, 32, 256] {
        let mut expected = vec![0; 1 + stride.max(32)];
        expected[0] = 0xa0;
        assert_eq!(encode_attributes(&[], stride, || Ok(())).unwrap(), expected);
    }
    let triangles = encode_triangles(&[], || Ok(())).unwrap();
    assert_eq!(triangles.len(), 17);
    assert_eq!(triangles[0], 0xe1);
    assert_eq!(
        encode_indices(&[], || Ok(())).unwrap().unwrap(),
        [0xd1, 0, 0, 0, 0]
    );
}

#[test]
fn invalid_strides_and_incomplete_elements_fail() {
    for stride in [0, 2, 5, 260, usize::MAX] {
        assert!(encode_attributes(&[], stride, || Ok(())).is_err());
    }
    assert!(encode_attributes(&[0; 3], 4, || Ok(())).is_err());
    assert!(encode_triangles(&[0, 1], || Ok(())).is_err());
}

#[test]
fn size_preflight_checks_arithmetic_and_the_allocation_limit() {
    let limit = isize::MAX as usize;
    assert!(check_stream_bound(limit - 1, 1, 1).is_ok());
    assert!(check_stream_bound(limit, 1, 1).is_err());
    assert!(check_stream_bound(usize::MAX, 1, 1).is_err());
    assert!(check_stream_bound(usize::MAX, 2, 0).is_err());
}

#[test]
fn cancellation_errors_propagate_across_chunk_boundaries() {
    fn cancel_on_second_check() -> impl FnMut() -> Result<(), ExportError> {
        let mut checked = false;
        move || {
            if std::mem::replace(&mut checked, true) {
                Err(ExportErrorKind::Cancelled.into())
            } else {
                Ok(())
            }
        }
    }

    let indices = [0; 3 * 4097];
    let mut sequence = [0; 4097];
    sequence[4096] = 0x8000_0000;
    for error in [
        encode_attributes(&[0; 4 * 257], 4, cancel_on_second_check()).unwrap_err(),
        encode_triangles(&indices, cancel_on_second_check()).unwrap_err(),
        encode_indices(&sequence, cancel_on_second_check()).unwrap_err(),
    ] {
        assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
    }
}
