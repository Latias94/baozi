#![cfg(feature = "derive")]

use baozi_core::{
    AttributeDomain, ColorChannel, ColorInterpretation, InfluenceRows, Primitive, TangentAttribute,
    TangentBasis, TexcoordChannel, TexcoordValues, TopologyKind, TypedAttribute,
};
use baozi_eval::{
    VertexLayout,
    pack::{PackedIndices, VertexAttributeSpec, VertexAttributeSpec::*, pack_primitive},
};

mod engine {
    pub use baozi_eval::{self as evaluation, VertexLayout};
}

#[repr(C)]
#[derive(engine::VertexLayout)]
#[baozi(crate = crate::engine::evaluation)]
struct ReexportedVertex {
    #[baozi(position)]
    position: [f32; 3],
}

#[test]
fn explicit_evaluator_path_uses_a_module_reexport() {
    let layout = ReexportedVertex::vertex_layout();
    assert_eq!(ReexportedVertex::VERTEX_ATTRIBUTES, [PositionF32]);
    assert_eq!(ReexportedVertex::VERTEX_OFFSETS, [0]);
    assert_eq!(layout.stride().unwrap(), 12);
}

type Position = [f32; 3];
type PackedColor = [u8; 4];

#[repr(C)]
#[derive(VertexLayout)]
struct Vertex {
    #[baozi(position)]
    position: Position,
    #[baozi(color(1))]
    color_packed: PackedColor,
    #[baozi(joints)]
    joints: [u8; 4],
    #[baozi(weights)]
    weights: [u8; 4],
    #[baozi(uv(1))]
    uv: [f32; 2],
    #[baozi(normal)]
    normal: [f32; 3],
    #[baozi(joints(1))]
    more_joints: [u16; 4],
    #[baozi(tangent)]
    tangent: [f32; 4],
    #[baozi(color)]
    color: [f32; 4],
    #[baozi(weights(1))]
    more_weights: [f32; 4],
}

#[test]
fn derived_layout_packs_each_field_at_the_declared_offset() {
    const ATTRIBUTES: [VertexAttributeSpec; 10] = Vertex::VERTEX_ATTRIBUTES;
    const OFFSETS: [usize; 10] = Vertex::VERTEX_OFFSETS;
    const STRIDE: usize = Vertex::VERTEX_STRIDE;
    assert_eq!(
        ATTRIBUTES,
        [
            PositionF32,
            ColorUnorm8(1),
            JointsU8(0),
            WeightsUnorm8(0),
            TexcoordF32(1),
            NormalF32,
            JointsU16(1),
            TangentF32,
            ColorF32(0),
            WeightsF32(1),
        ]
    );
    assert_eq!(OFFSETS, [0, 12, 16, 20, 24, 32, 44, 52, 68, 84]);
    assert_eq!(STRIDE, 100);

    let domain = AttributeDomain::Vertex;
    let mut primitive = Primitive::new(TopologyKind::Points, vec![[1.0_f32, -2.0, 3.0]].into());
    primitive.normals = Some(TypedAttribute::new(domain, vec![[0.0, 0.0, 1.0]]));
    primitive.tangents = Some(TangentAttribute::new(
        domain,
        vec![[1.0, 0.0, 0.0, -1.0]],
        TangentBasis::SignInW,
    ));
    for uv in [[0.0, 0.0], [0.25, 0.75]] {
        primitive
            .texcoords
            .push(TexcoordChannel::new(domain, TexcoordValues::Vec2(vec![uv])));
    }
    for rgba in [[1.0, 0.25, 0.0, 0.5], [0.125, 0.25, 0.5, 1.0]] {
        primitive.colors.push(ColorChannel::new(
            domain,
            ColorInterpretation::SrgbColor,
            vec![rgba],
        ));
    }
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 6],
        vec![1, 2, 3, 4, 258, 1024],
        vec![0.5, 0.25, 0.125, 0.125, 0.75, 0.25],
    ));

    let packed = pack_primitive(&primitive, &Vertex::vertex_layout()).unwrap();
    let floats = |values: &[f32]| -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect()
    };
    let expected = [
        floats(&[1.0, -2.0, 3.0]),
        vec![32, 64, 128, 255],
        vec![1, 2, 3, 4],
        vec![128, 64, 32, 32],
        floats(&[0.25, 0.75]),
        floats(&[0.0, 0.0, 1.0]),
        vec![2, 1, 0, 4, 0, 0, 0, 0],
        floats(&[1.0, 0.0, 0.0, -1.0]),
        floats(&[1.0, 0.25, 0.0, 0.5]),
        floats(&[0.75, 0.25, 0.0, 0.0]),
    ]
    .concat();
    assert_eq!(packed.stride, STRIDE);
    assert_eq!(packed.vertices, expected);
    assert_eq!(packed.indices, PackedIndices::U16(vec![0]));
}
