//! In a disposable checkout containing these changes, run this test with the workspace's
//! existing allocation instrumentation:
//!
//! ```text
//! cp crates/baozi-eval/tests/pack_reuse/allocations.rs tools/consumers/assets/tests/pack_allocations.rs
//! cargo +1.88.0 nextest run --locked -p baozi-asset-consumer --features allocation-metrics --test pack_allocations
//! ```

#![forbid(unsafe_code)]

use std::hint::black_box;

use baozi::{
    eval::pack::{
        VertexAttributeSpec::*, VertexLayout, pack_indices_into, pack_primitive,
        pack_primitive_into,
    },
    scene::{AttributeDomain, InfluenceRows, Positions, Primitive, TopologyKind, TypedAttribute},
};

const FRAMES: u32 = 32;

fn fixture() -> (Primitive, VertexLayout) {
    let mut primitive = Primitive::new(
        TopologyKind::Points,
        Positions::F64(vec![[1.0, -2.0, 3.0]; 3]),
    );
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 2, 2, 3],
        vec![1, 2, 3],
        vec![0.5, 0.5, 1.0],
    ));
    let layout = VertexLayout::new([PositionF32, NormalF32, JointsU16(0), WeightsF32(0)].repeat(8));
    (primitive, layout)
}

#[test]
fn owned_packing_is_an_allocation_counter_positive_control() {
    let (primitive, layout) = fixture();
    let measured = allocation_counter::measure(|| {
        for _ in 0..FRAMES {
            black_box(pack_primitive(&primitive, &layout).unwrap());
        }
    });
    assert!(
        measured.count_total >= u64::from(FRAMES) * 2,
        "{measured:?}"
    );
}

#[test]
fn warmed_vertex_packing_and_mixed_index_widths_allocate_nothing() {
    let (mut primitive, layout) = fixture();
    let mut indexed = Primitive::new(
        TopologyKind::TriangleStrip,
        Positions::F32(vec![[0.0; 3]; 65_536]),
    );
    indexed.indices = Some(vec![256, 65_534, 0]);
    let (mut vertices, mut narrow, mut wide) = (Vec::new(), Vec::new(), Vec::new());

    pack_primitive_into(&primitive, &layout, &mut vertices).unwrap();
    pack_indices_into(&indexed, &mut narrow, &mut wide).unwrap();
    indexed.indices.as_mut().unwrap()[1] = 65_535;
    pack_indices_into(&indexed, &mut narrow, &mut wide).unwrap();
    let vertex_allocation = (vertices.as_ptr(), vertices.capacity());
    let narrow_allocation = (narrow.as_ptr(), narrow.capacity());
    let wide_allocation = (wide.as_ptr(), wide.capacity());

    let measured = allocation_counter::measure(|| {
        for frame in 0..FRAMES {
            let Positions::F64(positions) = &mut primitive.positions else {
                unreachable!();
            };
            positions[0][0] = f64::from(frame);
            indexed.indices.as_mut().unwrap()[1] = 65_534 + frame % 2;
            pack_primitive_into(&primitive, &layout, &mut vertices).unwrap();
            black_box(vertices.as_slice());
            black_box(pack_indices_into(&indexed, &mut narrow, &mut wide).unwrap());
        }
    });
    assert_eq!(measured.count_total, 0, "{measured:?}");
    assert_eq!(measured.bytes_total, 0, "{measured:?}");
    assert_eq!((vertices.as_ptr(), vertices.capacity()), vertex_allocation);
    assert_eq!((narrow.as_ptr(), narrow.capacity()), narrow_allocation);
    assert_eq!((wide.as_ptr(), wide.capacity()), wide_allocation);
}
