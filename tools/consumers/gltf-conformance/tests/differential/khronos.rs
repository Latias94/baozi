use baozi_core::{AnimationTarget, SkinId, TopologyKind};
use baozi_gltf_conformance_consumer::importer;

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
fn khronos_simple_skin_preserves_bind_matrices_and_animation_timing() {
    let document = fixture!("SimpleSkin", "SimpleSkin.gltf");
    let buffers: [(&str, &[u8]); 4] = [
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
    let report = read_files(
        &importer().unwrap(),
        "SimpleSkin.gltf",
        &[
            ("SimpleSkin.gltf", document),
            buffers[0],
            buffers[1],
            buffers[2],
            buffers[3],
        ],
    );
    let reference = gltf::Gltf::from_slice(document).unwrap();
    let get_buffer = |buffer: gltf::Buffer<'_>| buffers.get(buffer.index()).map(|&(_, data)| data);

    assert_eq!(report.scene.skins.len(), 1);
    assert!(report.scene.meshes[0].primitives[0].influences.is_some());
    report.scene.validate().unwrap();
    assert_eq!(report.scene.mesh_instances[0].skin, Some(SkinId(0)));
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
    let times: Vec<_> = source_channel
        .reader(get_buffer)
        .read_inputs()
        .unwrap()
        .map(f64::from)
        .collect();
    assert_eq!(report.scene.animations.len(), 1);
    let animation = &report.scene.animations[0];
    assert_eq!(animation.duration, 5.5);
    assert_eq!(animation.channels.len(), 1);
    let channel = &animation.channels[0];
    assert_eq!(
        channel.target,
        AnimationTarget::NodeRotation(skin.joints[1])
    );
    assert_eq!(channel.timestamps.len(), 12);
    assert_eq!(channel.timestamps, times);
}
