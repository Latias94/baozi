use baozi_core::{
    AnimationInterpolation, AnimationTarget, AnimationValues, LogicalMesh, MeshInstanceId,
    MorphDelta, MorphMode, SkinId, TopologyKind,
};
use baozi_format_gltf::{GltfOptions, GltfStrictPreset};
use baozi_gltf_conformance_consumer::importer;
use baozi_import::{AssetPath, ImportErrorKind, ImportMode, MemoryAssetIo};
use gltf::animation::{
    Interpolation,
    util::{MorphTargetWeights, ReadOutputs, Rotations},
};
use gltf::mesh::util::ReadWeights;

use super::{assert_float_rows, read_files};

macro_rules! fixture {
    ($sample:literal, $file:literal) => {
        include_bytes!(concat!(
            "../../../assets/fixtures/upstream/Models/",
            $sample,
            "/glTF/",
            $file
        ))
    };
}

#[test]
fn khronos_box_interleaved_preserves_geometry_and_normal_streams() {
    let document = fixture!("BoxInterleaved", "BoxInterleaved.gltf");
    let binary = fixture!("BoxInterleaved", "BoxInterleaved.bin");
    let report = read_files(
        &importer().unwrap(),
        "BoxInterleaved.gltf",
        &[
            ("BoxInterleaved.gltf", document),
            ("BoxInterleaved.bin", binary),
        ],
    );
    let reference = gltf::Gltf::from_slice(document).unwrap();
    let source_mesh = reference.meshes().next().unwrap();
    let source_primitive = source_mesh.primitives().next().unwrap();
    let reader =
        source_primitive.reader(|buffer| (buffer.index() == 0).then_some(binary.as_slice()));

    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(primitive.topology, TopologyKind::Triangles);
    let positions = primitive.positions.as_f32().unwrap();
    let normals = &primitive.normals.as_ref().unwrap().values;
    let indices = primitive.indices.as_deref().unwrap();
    assert_eq!(positions.len(), 24);
    assert_eq!(positions[0], [-0.5, -0.5, 0.5]);
    assert_eq!(normals[0], [0.0, 0.0, 1.0]);
    assert_eq!(indices.len(), 36);
    assert_eq!(&indices[..6], &[0, 1, 2, 3, 2, 1]);
    assert_float_rows(positions, reader.read_positions().unwrap());
    assert_float_rows(normals, reader.read_normals().unwrap());
    let source_indices: Vec<_> = reader.read_indices().unwrap().into_u32().collect();
    assert_eq!(indices, source_indices.as_slice());
}

#[test]
fn khronos_simple_skin_matches_skinning_streams_and_recovered_rotations() {
    let files: [(&str, &[u8]); 5] = [
        ("SimpleSkin.gltf", fixture!("SimpleSkin", "SimpleSkin.gltf")),
        (
            "SimpleSkin_geometry.bin",
            fixture!("SimpleSkin", "SimpleSkin_geometry.bin"),
        ),
        (
            "SimpleSkin_skinningData.bin",
            fixture!("SimpleSkin", "SimpleSkin_skinningData.bin"),
        ),
        (
            "SimpleSkin_inverseBindMatrices.bin",
            fixture!("SimpleSkin", "SimpleSkin_inverseBindMatrices.bin"),
        ),
        (
            "SimpleSkin_animation.bin",
            fixture!("SimpleSkin", "SimpleSkin_animation.bin"),
        ),
    ];
    let mut io = MemoryAssetIo::new();
    for (path, bytes) in files {
        io.insert(AssetPath::new(path).unwrap(), bytes);
    }
    let source = AssetPath::new("SimpleSkin.gltf").unwrap();
    let strict = || importer().unwrap().with_mode(ImportMode::Strict);
    for exact in [
        strict().with_option(GltfOptions::exact_strict()),
        strict().with_option(GltfStrictPreset::Exact),
    ] {
        let error = exact.read_asset(&io, &source).unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
        assert!(
            error.to_string().contains("finite unit quaternion"),
            "{error}"
        );
    }

    let report = importer()
        .unwrap()
        .with_mode(ImportMode::Lenient)
        .read_asset(&io, &source)
        .unwrap();
    let khronos = strict().read_asset(&io, &source).unwrap();
    assert_eq!(khronos.scene, report.scene);
    assert!(
        khronos
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "gltf-animation-rotation")
    );
    let reference = gltf::Gltf::from_slice(files[0].1).unwrap();
    let get_buffer = |buffer| buffer_by_uri(buffer, &files);
    let source_mesh = reference.meshes().next().unwrap();
    let source_primitive = source_mesh.primitives().next().unwrap();
    let reader = source_primitive.reader(get_buffer);
    let joint_rows = reader.read_joints(0).unwrap().into_u16();
    let ReadWeights::F32(weight_rows) = reader.read_weights(0).unwrap() else {
        panic!("expected float WEIGHTS_0");
    };

    assert_eq!(report.scene.skins.len(), 1);
    report.scene.validate().unwrap();
    let instance = &report.scene[MeshInstanceId(0)];
    assert_eq!(instance.skin, Some(SkinId(0)));
    let influences = report.scene[instance.mesh].primitives[0]
        .influences
        .as_ref()
        .unwrap();
    assert_eq!(joint_rows.len(), weight_rows.len());
    assert_eq!(influences.offsets.len(), joint_rows.len() + 1);
    for (vertex, (source_joints, source_weights)) in joint_rows.zip(weight_rows).enumerate() {
        assert!(
            source_joints
                .into_iter()
                .zip(source_weights)
                .all(|(joint, weight)| weight != 0.0 || joint == 0)
        );
        let (joints, weights) = influences.row(vertex).unwrap();
        assert_eq!(
            joints,
            source_joints.map(u32::from),
            "JOINTS_0 at vertex {vertex}"
        );
        let weights: [f32; 4] = weights.try_into().unwrap();
        assert_eq!(
            weights.map(f32::to_bits),
            source_weights.map(f32::to_bits),
            "WEIGHTS_0 at vertex {vertex}"
        );
    }

    let skin = &report.scene[SkinId(0)];
    let source_skin = reference.skins().next().unwrap();
    let source_joints: Vec<_> = source_skin.joints().collect();
    assert_eq!(source_joints.len(), 2);
    assert_eq!(skin.joints.len(), source_joints.len());
    assert_eq!(report.scene[skin.joints[0]].children, [skin.joints[1]]);
    let matrices: Vec<_> = skin
        .inverse_bind_matrices
        .iter()
        .map(|matrix| matrix.to_cols_array_2d())
        .collect();
    let source_matrices: Vec<_> = source_skin
        .reader(get_buffer)
        .read_inverse_bind_matrices()
        .unwrap()
        .collect();
    assert_eq!(matrices, source_matrices);
    assert_eq!(matrices[1][3], [0.0, -1.0, 0.0, 1.0]);

    let source_animation = reference.animations().next().unwrap();
    let source_channel = source_animation.channels().next().unwrap();
    assert_eq!(
        source_channel.target().node().index(),
        source_joints[1].index()
    );
    assert_eq!(
        source_channel.target().property(),
        gltf::animation::Property::Rotation
    );
    assert_eq!(
        source_channel.sampler().interpolation(),
        Interpolation::Linear
    );
    let reader = source_channel.reader(get_buffer);
    let times: Vec<_> = reader.read_inputs().unwrap().map(f64::from).collect();
    assert_eq!(report.scene.animations.len(), 1);
    let animation = &report.scene.animations[0];
    assert_eq!(animation.duration, 5.5);
    assert_eq!(animation.channels.len(), 1);
    let channel = &animation.channels[0];
    assert_eq!(
        channel.target,
        AnimationTarget::NodeRotation(skin.joints[1])
    );
    assert_eq!(channel.interpolation, AnimationInterpolation::Linear);
    assert_eq!(channel.timestamps.len(), 12);
    assert_eq!(channel.timestamps, times);

    let ReadOutputs::Rotations(Rotations::F32(source_rotations)) = reader.read_outputs().unwrap()
    else {
        panic!("expected float rotation keys");
    };
    let AnimationValues::Quat(rotations) = &channel.values else {
        panic!("expected quaternion samples");
    };
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "gltf-animation-rotation")
    );
    assert_eq!(rotations.len(), source_rotations.len());
    for (key, (actual, authored)) in rotations.iter().zip(source_rotations).enumerate() {
        let [quat_x, quat_y, quat_z, quat_w] = authored.map(f64::from);
        let length = quat_x.hypot(quat_y).hypot(quat_z.hypot(quat_w));
        let expected = if length == 1.0 {
            authored
        } else {
            authored.map(|value| (f64::from(value) / length) as f32)
        };
        assert_eq!(
            actual.map(f32::to_bits),
            expected.map(f32::to_bits),
            "rotation key {key}"
        );
    }
}

#[test]
fn khronos_animated_morph_cube_preserves_deltas_and_weight_keys() {
    let files: [(&str, &[u8]); 2] = [
        (
            "AnimatedMorphCube.gltf",
            fixture!("AnimatedMorphCube", "AnimatedMorphCube.gltf"),
        ),
        (
            "AnimatedMorphCube.bin",
            fixture!("AnimatedMorphCube", "AnimatedMorphCube.bin"),
        ),
    ];
    let report = read_files(
        &importer().unwrap().with_mode(ImportMode::Strict),
        "AnimatedMorphCube.gltf",
        &files,
    );
    let reference = gltf::Gltf::from_slice(files[0].1).unwrap();
    let source_animation = reference.animations().next().unwrap();
    let mut source_channels = source_animation.channels();
    let source_channel = source_channels.next().unwrap();
    assert!(source_channels.next().is_none());
    assert_eq!(
        source_channel.target().property(),
        gltf::animation::Property::MorphTargetWeights
    );
    assert_eq!(
        source_channel.sampler().interpolation(),
        Interpolation::Linear
    );
    let source_node = source_channel.target().node();
    let source_mesh = source_node.mesh().unwrap();
    let get_buffer = |buffer| buffer_by_uri(buffer, &files);

    let scene = &report.scene;
    scene.validate().unwrap();
    assert_eq!(scene.mesh_instances.len(), 1);
    let instance_id = MeshInstanceId(0);
    let instance = &scene[instance_id];
    assert_eq!(scene[instance.node].name.as_deref(), source_node.name());
    assert_eq!(instance.morph_weights.as_deref(), source_node.weights());
    assert_morph_mesh(&scene[instance.mesh], &source_mesh, &files);

    let reader = source_channel.reader(get_buffer);
    let times: Vec<_> = reader.read_inputs().unwrap().map(f64::from).collect();
    let ReadOutputs::MorphTargetWeights(MorphTargetWeights::F32(source_weights)) =
        reader.read_outputs().unwrap()
    else {
        panic!("expected float morph weight keys");
    };
    assert_eq!(scene.animations.len(), 1);
    let clip = &scene.animations[0];
    assert_eq!(clip.name.as_deref(), source_animation.name());
    assert_eq!(clip.channels.len(), 1);
    assert_eq!(clip.duration, *times.last().unwrap());
    let channel = &clip.channels[0];
    assert_eq!(
        channel.target,
        AnimationTarget::MeshInstanceMorphWeights(instance_id)
    );
    assert_eq!(channel.interpolation, AnimationInterpolation::Linear);
    assert_eq!(channel.timestamps, times);
    let AnimationValues::MorphWeights {
        target_count,
        values,
    } = &channel.values
    else {
        panic!("expected morph weight samples");
    };
    let source_primitive = source_mesh.primitives().next().unwrap();
    assert_eq!(*target_count, source_primitive.morph_targets().len());
    assert_eq!(source_weights.len(), times.len() * target_count);
    assert_float_values(values, source_weights);
}

#[test]
fn khronos_morph_primitives_preserve_shared_slot_and_default_weight() {
    let files: [(&str, &[u8]); 3] = [
        (
            "MorphPrimitivesTest.gltf",
            fixture!("MorphPrimitivesTest", "MorphPrimitivesTest.gltf"),
        ),
        (
            "MorphPrimitivesTest.bin",
            fixture!("MorphPrimitivesTest", "MorphPrimitivesTest.bin"),
        ),
        (
            "uv_texture.jpg",
            fixture!("MorphPrimitivesTest", "uv_texture.jpg"),
        ),
    ];
    let report = read_files(
        &importer().unwrap().with_mode(ImportMode::Strict),
        "MorphPrimitivesTest.gltf",
        &files,
    );
    let reference = gltf::Gltf::from_slice(files[0].1).unwrap();
    let source_node = reference
        .nodes()
        .find(|node| node.mesh().is_some())
        .unwrap();
    let source_mesh = source_node.mesh().unwrap();
    assert_eq!(source_mesh.primitives().len(), 2);
    assert_eq!(source_mesh.weights().unwrap(), [0.5]);

    let scene = &report.scene;
    scene.validate().unwrap();
    assert_eq!(scene.mesh_instances.len(), 1);
    let instance = &scene[MeshInstanceId(0)];
    assert_eq!(scene[instance.node].name.as_deref(), source_node.name());
    assert_eq!(instance.morph_weights.as_deref(), source_node.weights());
    assert_morph_mesh(&scene[instance.mesh], &source_mesh, &files);
}

fn assert_morph_mesh(mesh: &LogicalMesh, source: &gltf::Mesh<'_>, files: &[(&str, &[u8])]) {
    assert_eq!(mesh.name.as_deref(), source.name());
    let source_primitives = source.primitives();
    assert_eq!(mesh.primitives.len(), source_primitives.len());
    let default_weights = source.weights().unwrap();
    assert_float_values(&mesh.default_morph_weights, default_weights.iter().copied());
    assert_eq!(mesh.morph_targets.len(), default_weights.len());
    assert!(
        mesh.morph_targets
            .iter()
            .all(|target| target.mode == MorphMode::Relative)
    );
    for (primitive, source_primitive) in mesh.primitives.iter().zip(source_primitives) {
        let reader = source_primitive.reader(|buffer| buffer_by_uri(buffer, files));
        assert_eq!(
            primitive.morph_deltas.len(),
            source_primitive.morph_targets().len()
        );
        for (deltas, (positions, normals, tangents)) in primitive
            .morph_deltas
            .iter()
            .zip(reader.read_morph_targets())
        {
            assert_dense_delta(deltas.positions.as_ref(), positions);
            assert_dense_delta(deltas.normals.as_ref(), normals);
            assert_dense_delta(deltas.tangents.as_ref(), tangents);
        }
    }
}

fn assert_dense_delta(
    actual: Option<&MorphDelta>,
    source: Option<gltf::accessor::Iter<'_, [f32; 3]>>,
) {
    match (actual, source) {
        (None, None) => {}
        (Some(MorphDelta::Dense(actual)), Some(source)) => assert_float_rows(actual, source),
        _ => panic!("morph delta presence or encoding differs"),
    }
}

fn assert_float_values(actual: &[f32], source: impl IntoIterator<Item = f32>) {
    let actual: Vec<_> = actual.iter().copied().map(f32::to_bits).collect();
    let source: Vec<_> = source.into_iter().map(f32::to_bits).collect();
    assert_eq!(actual, source);
}

fn buffer_by_uri<'a>(buffer: gltf::Buffer<'_>, files: &[(&str, &'a [u8])]) -> Option<&'a [u8]> {
    let gltf::buffer::Source::Uri(uri) = buffer.source() else {
        return None;
    };
    files
        .iter()
        .find_map(|&(name, data)| (name == uri).then_some(data))
}
