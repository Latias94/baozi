use baozi_core::{
    AttributeDomain, ColorChannel, ColorInterpretation, InfluenceRows, Positions, Primitive,
    TexcoordChannel, TexcoordValues, TopologyKind,
};
use baozi_eval::{
    EvalError,
    pack::{
        PackedIndexSlice, PackedIndices, VertexAttributeSpec::*, VertexLayout, pack_indices_into,
        pack_primitive, pack_primitive_into,
    },
};

fn points(count: usize) -> Primitive {
    Primitive::new(TopologyKind::Points, vec![[0.0_f32; 3]; count].into())
}

#[test]
fn replaces_vertex_bytes_in_place_as_frame_data_changes() {
    let mut primitive = Primitive::new(
        TopologyKind::Points,
        Positions::F64(vec![[1.0, 2.0, 3.0], [-1.0, 4.0, -0.0]]),
    );
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.25, 0.75], [1.0, 0.0]]),
    ));
    primitive.colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::SrgbColor,
        vec![[0.0, 0.5, 1.0, 1.0], [-1.0, 0.0, 0.25, 1.0]],
    ));
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 2, 2],
        vec![9, 5],
        vec![0.75, 0.25],
    ));
    let layout = VertexLayout::new([
        ColorUnorm8(0),
        PositionF32,
        TexcoordF32(0),
        JointsU8(0),
        WeightsUnorm8(0),
    ]);
    let mut out = vec![0xa5; 128];
    let allocation = (out.as_ptr(), out.capacity());

    for frame in 0..16 {
        let Positions::F64(values) = &mut primitive.positions else {
            unreachable!();
        };
        values[0][0] = f64::from(frame);
        pack_primitive_into(&primitive, &layout, &mut out).unwrap();
        assert_eq!((out.as_ptr(), out.capacity()), allocation);
        assert_eq!(out, pack_primitive(&primitive, &layout).unwrap().vertices);
        assert_eq!(&out[0..4], &[0, 128, 255, 255]);
        assert_eq!(&out[4..8], &(frame as f32).to_le_bytes());
        assert_eq!(&out[24..32], &[9, 5, 0, 0, 191, 64, 0, 0]);
        assert_eq!(&out[56..64], &[0; 8]);
    }

    let empty = points(0);
    pack_primitive_into(&empty, &VertexLayout::new([PositionF32]), &mut out).unwrap();
    assert!(out.is_empty());
    assert_eq!((out.as_ptr(), out.capacity()), allocation);
}

#[test]
fn reuses_both_index_widths_and_only_replaces_the_selected_vector() {
    let mut primitive = points(65_536);
    primitive.topology = TopologyKind::TriangleStrip;
    primitive.indices = Some(vec![256, 65_534, 0]);
    let mut narrow = vec![12; 8];
    let mut wide = vec![34; 8];
    let narrow_allocation = (narrow.as_ptr(), narrow.capacity());
    let wide_allocation = (wide.as_ptr(), wide.capacity());

    for max in [65_534, 65_535, 65_534, 65_535] {
        primitive.indices.as_mut().unwrap()[1] = max;
        let previous_narrow = narrow.clone();
        let previous_wide = wide.clone();
        let owned = PackedIndices::from_primitive(&primitive).unwrap();
        let reused = pack_indices_into(&primitive, &mut narrow, &mut wide).unwrap();
        if max == 65_534 {
            assert_eq!(owned, PackedIndices::U16(vec![256, 65_534, 0]));
            assert_eq!(reused, PackedIndexSlice::U16(&[256, 65_534, 0]));
            assert_eq!(wide, previous_wide);
        } else {
            assert_eq!(owned, PackedIndices::U32(vec![256, 65_535, 0]));
            assert_eq!(reused, PackedIndexSlice::U32(&[256, 65_535, 0]));
            assert_eq!(narrow, previous_narrow);
        }
        assert_eq!((narrow.as_ptr(), narrow.capacity()), narrow_allocation);
        assert_eq!((wide.as_ptr(), wide.capacity()), wide_allocation);
    }

    primitive.indices.as_mut().unwrap().clear();
    assert_eq!(
        pack_indices_into(&primitive, &mut narrow, &mut wide).unwrap(),
        PackedIndexSlice::U16(&[])
    );
    assert_eq!((narrow.as_ptr(), narrow.capacity()), narrow_allocation);
    assert_eq!(wide, [256, 65_535, 0]);
    assert_eq!(
        pack_indices_into(&points(3), &mut narrow, &mut wide).unwrap(),
        PackedIndexSlice::U16(&[0, 1, 2])
    );
}

#[test]
fn errors_clear_vertex_output_but_leave_index_vectors_unchanged() {
    let mut primitive = points(2);
    primitive.indices = Some(vec![2]);
    let layout = VertexLayout::new([PositionF32]);
    let mut vertices = vec![0xa5; 32];
    let mut narrow = vec![5_u16, 6];
    let mut wide = vec![65_536_u32];
    let vertex_allocation = (vertices.as_ptr(), vertices.capacity());
    let narrow_allocation = (narrow.as_ptr(), narrow.capacity());
    let wide_allocation = (wide.as_ptr(), wide.capacity());

    assert!(matches!(
        pack_indices_into(&primitive, &mut narrow, &mut wide),
        Err(EvalError::InvalidData(_))
    ));
    assert_eq!(narrow, [5, 6]);
    assert_eq!(wide, [65_536]);
    assert_eq!((narrow.as_ptr(), narrow.capacity()), narrow_allocation);
    assert_eq!((wide.as_ptr(), wide.capacity()), wide_allocation);

    pack_primitive_into(&primitive, &layout, &mut vertices).unwrap();
    assert_eq!(vertices, [0; 24]);
    primitive.positions = vec![[0.0_f32; 3], [1.0, f32::NAN, 2.0]].into();
    assert_eq!(
        pack_primitive_into(&primitive, &layout, &mut vertices),
        Err(EvalError::NonFinite("position"))
    );
    assert!(vertices.is_empty());
    assert_eq!((vertices.as_ptr(), vertices.capacity()), vertex_allocation);

    vertices.push(0xa5);
    assert!(matches!(
        pack_primitive_into(&primitive, &VertexLayout::new([]), &mut vertices),
        Err(EvalError::InvalidData(_))
    ));
    assert!(vertices.is_empty());
    assert_eq!((vertices.as_ptr(), vertices.capacity()), vertex_allocation);
}
