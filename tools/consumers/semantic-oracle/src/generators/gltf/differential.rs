//! Compares decoded streams and graph data against gltf-rs without its rounded conversions.

use baozi_core::{
    AlphaMode, AnimationInterpolation, AnimationTarget, AnimationValues, AttributeDomain,
    AuthoredTransform, BlendMode, ColorInterpretation, PbrMetallicRoughness, Primitive, Scene,
    SceneSpace, TexcoordValues, TopologyKind,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gltf::{
    Semantic,
    animation::{Interpolation, Property, util::ReadOutputs},
    buffer::{Buffer, Source},
    material::AlphaMode as ReferenceAlpha,
    mesh::{
        Mode,
        util::{ReadColors, ReadTexCoords},
    },
    scene::Transform,
};

use super::{
    document::{BUFFER_URI, DATA_URI_PREFIX, Layout},
    normalized8, normalized16,
};

pub(super) fn compare(
    layout: Layout,
    bytes: &[u8],
    sidecar: Option<&[u8]>,
    scene: &Scene,
) -> usize {
    let reference = gltf::Gltf::from_slice(bytes)
        .unwrap_or_else(|error| panic!("{layout:?} gltf-rs validation: {error:?}"));
    let selected = reference.default_scene().expect("authored default scene");
    let buffer = reference.buffers().next().expect("authored buffer");
    assert_eq!(reference.buffers().len(), 1);
    let embedded;
    let decoded = match (layout, buffer.source()) {
        (Layout::Glb, Source::Bin) => reference.blob.as_deref().expect("GLB BIN"),
        (Layout::Embedded, Source::Uri(uri)) => {
            let payload = uri
                .strip_prefix(DATA_URI_PREFIX)
                .expect("embedded buffer URI");
            embedded = STANDARD.decode(payload).expect("embedded buffer bytes");
            &embedded
        }
        (Layout::Separate, Source::Uri(BUFFER_URI)) => sidecar.expect("separate buffer sidecar"),
        _ => panic!("reference buffer does not match {layout:?}"),
    };
    assert!(decoded.len() >= buffer.length());
    assert_eq!(scene.space, SceneSpace::GLTF);
    assert_eq!(
        scene.name.as_deref(),
        selected.name(),
        "{layout:?}: active scene"
    );
    let expected_roots: Vec<_> = selected.nodes().map(|node| node.index()).collect();
    let actual_roots: Vec<_> = scene
        .roots
        .iter()
        .map(|&root| scene[root].source_index.unwrap() as usize)
        .collect();
    assert_eq!(expected_roots, actual_roots, "{layout:?}: selected roots");

    for (id, node) in scene.nodes_iter() {
        let source_index = node.source_index.unwrap() as usize;
        let source = reference.nodes().nth(source_index).expect("source node");
        assert_eq!(node.name.as_deref(), source.name());
        let expected_children: Vec<_> = source.children().map(|child| child.index()).collect();
        let actual_children: Vec<_> = node
            .children
            .iter()
            .map(|&child| scene[child].source_index.unwrap() as usize)
            .collect();
        assert_eq!(
            actual_children, expected_children,
            "{layout:?}: children of {source_index}"
        );
        let transform = source.transform();
        let actual = node.transform.to_matrix().to_cols_array_2d();
        let expected = transform.clone().matrix();
        assert!(
            actual
                .into_iter()
                .flatten()
                .zip(expected.into_iter().flatten())
                .all(|(a, b)| { (a - b).abs() <= 8.0 * f32::EPSILON * b.abs().max(1.0) }),
            "{layout:?}: node {source_index} matrix {actual:?} differs from {expected:?}"
        );
        assert_eq!(
            matches!(node.transform, AuthoredTransform::Matrix(_)),
            matches!(transform, Transform::Matrix { .. })
        );
        let instances: Vec<_> = node
            .mesh_instances
            .iter()
            .map(|&index| {
                assert_eq!(scene[index].node, id);
                scene[scene[index].mesh].source_index.unwrap() as usize
            })
            .collect();
        assert!(
            instances
                .into_iter()
                .eq(source.mesh().map(|mesh| mesh.index()))
        );
    }

    assert_eq!(scene.meshes.len(), 1);
    let mesh = &scene.meshes[0];
    let source = reference.meshes().next().unwrap();
    assert_eq!(mesh.name.as_deref(), source.name());
    assert_eq!(mesh.primitives.len(), 4);
    assert_eq!(mesh.primitives.len(), source.primitives().len());
    for (primitive, source) in mesh.primitives.iter().zip(source.primitives()) {
        compare_primitive(primitive, &source, scene, decoded);
    }
    assert_eq!(scene.materials.len(), reference.materials().len());
    for (material, source) in scene.materials.iter().zip(reference.materials()) {
        let pbr = source.pbr_metallic_roughness();
        assert_eq!(material.name.as_deref(), source.name());
        assert_eq!(
            material.pbr_metallic_roughness,
            Some(PbrMetallicRoughness {
                base_color: pbr.base_color_factor(),
                metallic: pbr.metallic_factor(),
                roughness: pbr.roughness_factor(),
            })
        );
        let alpha = match source.alpha_mode() {
            ReferenceAlpha::Opaque => AlphaMode::Opaque,
            ReferenceAlpha::Mask => AlphaMode::Mask {
                cutoff: source.alpha_cutoff().unwrap_or(0.5),
            },
            ReferenceAlpha::Blend => AlphaMode::Blend(BlendMode::Alpha),
        };
        assert_eq!(material.alpha_mode, alpha);
        assert_eq!(material.double_sided, source.double_sided());
    }
    compare_animation(&reference, scene, decoded);
    selected.index()
}

fn compare_primitive(
    primitive: &Primitive,
    source: &gltf::Primitive<'_>,
    scene: &Scene,
    buffer: &[u8],
) {
    let reader = source.reader(|requested| Some(buffer_zero(requested, buffer)));
    assert_eq!(source.mode(), Mode::Triangles);
    assert_eq!(primitive.topology, TopologyKind::Triangles);
    assert_eq!(
        primitive
            .material
            .map(|id| scene[id].source_index.unwrap() as usize),
        source.material().index()
    );
    let positions: Vec<_> = reader.read_positions().unwrap().collect();
    assert_eq!(primitive.positions.as_f32().unwrap(), positions);
    let indices: Option<Vec<_>> = reader.read_indices().map(|read| read.into_u32().collect());
    assert_eq!(primitive.indices, indices);
    assert_eq!(primitive.texcoords.len(), 2);
    for set in [0, 1] {
        assert!(source.get(&Semantic::TexCoords(set)).unwrap().normalized());
        let channel = primitive.texcoord(set).unwrap();
        assert_eq!(channel.domain, AttributeDomain::Vertex);
        let TexcoordValues::Vec2(values) = &channel.values else {
            panic!("expected a VEC2 for TEXCOORD_{set}");
        };
        let expected = match reader.read_tex_coords(set).unwrap() {
            ReadTexCoords::U8(rows) => rows.map(normalized8).collect(),
            ReadTexCoords::U16(rows) => rows.map(normalized16).collect(),
            ReadTexCoords::F32(_) => panic!("expected normalized integer TEXCOORD_{set}"),
        };
        assert_ratios(values, expected);
    }
    assert!(source.get(&Semantic::Colors(0)).unwrap().normalized());
    let [colors] = primitive.colors.as_slice() else {
        panic!("expected one COLOR_0 stream");
    };
    assert_eq!(colors.domain, AttributeDomain::Vertex);
    assert_eq!(colors.color_space, ColorInterpretation::LinearColor);
    let expected = match reader.read_colors(0).unwrap() {
        ReadColors::RgbaU8(rows) => rows.map(normalized8).collect(),
        ReadColors::RgbaU16(rows) => rows.map(normalized16).collect(),
        _ => panic!("expected normalized integer COLOR_0 RGBA"),
    };
    assert_ratios(&colors.values, expected);
}

fn assert_ratios<const N: usize>(actual: &[[f32; N]], expected: Vec<[f64; N]>) {
    assert_eq!(actual.len(), expected.len());
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        assert_eq!(
            actual.map(f32::to_bits),
            expected.map(|ratio| (ratio as f32).to_bits()),
            "normalized row {index}"
        );
    }
}

fn compare_animation(reference: &gltf::Gltf, scene: &Scene, buffer: &[u8]) {
    assert_eq!(scene.animations.len(), reference.animations().len());
    for (clip, source) in scene.animations.iter().zip(reference.animations()) {
        assert_eq!(clip.name.as_deref(), source.name());
        assert_eq!(clip.channels.len(), source.channels().count());
        let mut duration = 0.0_f64;
        for (channel, source) in clip.channels.iter().zip(source.channels()) {
            assert_eq!(source.target().property(), Property::Translation);
            let AnimationTarget::NodeTranslation(node) = channel.target else {
                panic!("expected node translation channel");
            };
            assert_eq!(
                scene[node].source_index.unwrap() as usize,
                source.target().node().index()
            );
            let interpolation = match source.sampler().interpolation() {
                Interpolation::Linear => AnimationInterpolation::Linear,
                Interpolation::Step => AnimationInterpolation::Step,
                Interpolation::CubicSpline => panic!("unexpected reference interpolation"),
            };
            assert_eq!(channel.interpolation, interpolation);
            let reader = source.reader(|requested| Some(buffer_zero(requested, buffer)));
            let times: Vec<_> = reader.read_inputs().unwrap().map(f64::from).collect();
            assert_eq!(channel.timestamps, times);
            duration = duration.max(*times.last().unwrap());
            let ReadOutputs::Translations(translations) = reader.read_outputs().unwrap() else {
                panic!("expected gltf-rs translation samples");
            };
            let AnimationValues::Vec3(values) = &channel.values else {
                panic!("expected Baozi translation samples");
            };
            assert_eq!(values, &translations.collect::<Vec<_>>());
        }
        assert_eq!(clip.duration, duration);
    }
}

fn buffer_zero<'buf>(requested: Buffer<'_>, buffer: &'buf [u8]) -> &'buf [u8] {
    assert_eq!(requested.index(), 0);
    buffer
}
