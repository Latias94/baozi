use std::path::PathBuf;

use baozi::{
    AnimationExtrapolation, AnimationInterpolation, AnimationTarget, AnimationTimeDomain,
    AssetPath, AttributeSemanticRef, Importer, SceneSnapshotLimits, SkinMatrixSpaces,
    SourceObjectKind, SourceObjectLocatorRef, SpatialQueryLimits,
};
use baozi_asset_consumer::{
    ApplicationAsset, ChannelTarget, EvaluationLimits, EvaluationRequest, FramePolicy,
    NormalIntent, Options, Result, SampleTime, evaluate, process_file,
};
use baozi_native_io_candidate::{FileSystemAssetIo, NativeDirectoryCapability};

const PRIMARY: &str = "upstream/Models/SimpleSkin/glTF/SimpleSkin.gltf";
const GEOMETRY: &[u8] =
    include_bytes!("../fixtures/upstream/Models/SimpleSkin/glTF/SimpleSkin_geometry.bin");
const INFLUENCES: &[u8] =
    include_bytes!("../fixtures/upstream/Models/SimpleSkin/glTF/SimpleSkin_skinningData.bin");
const BINDS: &[u8] = include_bytes!(
    "../fixtures/upstream/Models/SimpleSkin/glTF/SimpleSkin_inverseBindMatrices.bin"
);
const ANIMATION: &[u8] =
    include_bytes!("../fixtures/upstream/Models/SimpleSkin/glTF/SimpleSkin_animation.bin");

fn source_f32(bytes: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn source_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn point(actual: [f64; 3], expected: [f64; 3]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!(
            (actual - expected).abs() <= 1.0e-11,
            "{actual} != {expected}"
        );
    }
}

fn rotation_bits(asset: &ApplicationAsset) -> Vec<u32> {
    let binding = &asset.animations()[0].channels[0];
    asset.animation_curves()[binding.curve]
        .values()
        .iter()
        .map(|v| v.to_bits())
        .collect()
}

// Decode only this unchanged fixture's U16 indices and interleaved joint/weight rows.
// Match source corners to actual draw indices; packed vertex ordinals are not source IDs.
fn source_vertices(asset: &ApplicationAsset, converted: bool) -> [usize; 10] {
    assert_eq!(asset.draws().len(), 1);
    let draw = &asset.draws()[0];
    assert_eq!((draw.vertices.len(), draw.indices.len()), (10, 24));
    let mut by_source = [usize::MAX; 10];
    for (triangle, actual) in draw.indices.chunks_exact(3).enumerate() {
        for (lane, source_lane) in (if converted { [0, 2, 1] } else { [0, 1, 2] })
            .into_iter()
            .enumerate()
        {
            let source = usize::from(source_u16(GEOMETRY, (triangle * 3 + source_lane) * 2));
            let index = usize::try_from(actual[lane]).unwrap();
            if by_source[source] == usize::MAX {
                by_source[source] = index;
            } else {
                assert_eq!(by_source[source], index);
            }
        }
    }
    assert!(by_source.iter().all(|&index| index != usize::MAX));
    let rows = draw.influences.as_ref().unwrap();
    assert_eq!(
        (rows.offsets.len(), rows.joints.len(), rows.weights.len()),
        (11, 40, 40)
    );
    for (source, index) in by_source.into_iter().enumerate() {
        let expected: [f64; 3] = std::array::from_fn(|lane| {
            f64::from(source_f32(GEOMETRY, 48 + (source * 3 + lane) * 4))
        });
        let vertex = &draw.vertices[index];
        assert!(vertex.normal.is_none() && vertex.tangent.is_none());
        if converted {
            point(
                vertex.position,
                [
                    100.0 * expected[0],
                    100.0 * expected[1],
                    -100.0 * expected[2],
                ],
            );
        } else {
            assert_eq!(
                vertex.position.map(f64::to_bits),
                expected.map(f64::to_bits)
            );
        }
        let range = rows.offsets[index]..rows.offsets[index + 1];
        assert_eq!(range.len(), 4);
        for (lane, offset) in range.enumerate() {
            assert_eq!(
                rows.joints[offset],
                u32::from(source_u16(INFLUENCES, source * 16 + lane * 2))
            );
            assert_eq!(
                rows.weights[offset].to_bits(),
                source_f32(INFLUENCES, 160 + source * 16 + lane * 4).to_bits()
            );
        }
    }
    by_source
}

fn assert_samples(asset: &ApplicationAsset, by_source: [usize; 10], scale: f64) -> Result<()> {
    let before = rotation_bits(asset);
    // Independent analytic Z rotation: use decoded key 1, without rounding its angle
    // to 45 degrees or calling Baozi's normalizer/SLERP. Half-angle identities give t=.25.
    let z = f64::from(source_f32(ANIMATION, 48 + 16 + 8));
    let w = f64::from(source_f32(ANIMATION, 48 + 16 + 12));
    let n = z * z + w * w;
    for (time, c, s) in [
        (0.0, 1.0, 0.0),
        (0.25, w / n.sqrt(), z / n.sqrt()),
        (0.5, (w * w - z * z) / n, 2.0 * z * w / n),
        (1.0, 0.0, 1.0),
        (5.5, 1.0, 0.0),
    ] {
        let sampled = evaluate(
            asset,
            Some(0),
            SampleTime::Declared(time),
            EvaluationRequest {
                frames: FramePolicy::PositionOnly,
                limits: EvaluationLimits::default(),
                cancellation: None,
            },
        )?;
        let draw = &sampled.draws[0];
        assert!(draw.world_normals.is_none() && draw.world_tangents.is_none());
        // Joint 1 rotates about (0,1,0). Vertex 9 uses it fully; vertex 4 blends
        // joints 0/1 equally. At t=1 these are (-1,1.5,0) and (-.25,.75,0).
        for (source, expected) in [
            (9, [0.5 * c - s, 1.0 + 0.5 * s + c, 0.0]),
            (4, [-0.25 * (1.0 + c), 1.0 - 0.25 * s, 0.0]),
            (0, [-0.5, 0.0, 0.0]),
        ] {
            let expected = expected.map(|value| scale * value);
            point(draw.positions[by_source[source]], expected);
            point(draw.world_positions[by_source[source]], expected);
        }
    }
    assert_eq!(rotation_bits(asset), before);
    Ok(())
}

#[test]
fn unchanged_simple_skin_preserves_source_bits_and_evaluates_after_import_owners_drop() -> Result<()>
{
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let io = FileSystemAssetIo::from_capability(NativeDirectoryCapability::open_ambient(&root)?);
    let importer = Importer::new()?;
    let report = importer.read_asset(&io, AssetPath::new(PRIMARY)?)?;
    assert!(report.loss_evidence().is_empty());
    let (scene, evidence) = report.into_parts();
    assert_eq!((scene.node_count(), scene.root_count()), (3, 2));
    assert_eq!(
        (
            scene.mesh_count(),
            scene.primitive_count(),
            scene.mesh_instance_count()
        ),
        (1, 1, 1)
    );
    assert_eq!((scene.skin_count(), scene.animation_clip_count()), (1, 1));
    let mut nodes = [usize::MAX; 3];
    let ids: Vec<_> = scene.nodes().map(|node| node.id()).collect();
    for (index, node) in scene.nodes().enumerate() {
        let source = scene.source_origin(node.metadata_owner())?.unwrap();
        assert_eq!(source.resource().identity(), PRIMARY);
        let SourceObjectLocatorRef::Structural(locator) = source.locator() else {
            panic!("expected a direct glTF node source");
        };
        assert_eq!(
            (locator.kind(), locator.parent_index()),
            (SourceObjectKind::Node, None)
        );
        let source = usize::try_from(locator.index())?;
        assert_eq!(nodes[source], usize::MAX);
        nodes[source] = index;
    }
    assert!(nodes.iter().all(|&index| index != usize::MAX));
    assert_eq!(
        scene.roots().map(|node| node.id()).collect::<Vec<_>>(),
        [ids[nodes[0]], ids[nodes[1]]]
    );
    assert_eq!(
        scene
            .node(ids[nodes[1]])?
            .children()
            .map(|node| node.id())
            .collect::<Vec<_>>(),
        [ids[nodes[2]]]
    );
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(
        (primitive.vertex_count(), primitive.indices().unwrap().len()),
        (10, 24)
    );
    assert!(primitive.attributes().all(|attribute| !matches!(
        attribute.semantic(),
        AttributeSemanticRef::Normal | AttributeSemanticRef::Tangent
    )));
    let source_indices: Vec<_> = (0..24)
        .map(|corner| u32::from(source_u16(GEOMETRY, corner * 2)))
        .collect();
    assert_eq!(primitive.indices().unwrap(), source_indices);
    let skin = scene.skins().next().unwrap();
    assert_eq!(skin.joint_count(), 2);
    assert!(skin.skeleton_root().is_none());
    assert_eq!(
        skin.joints().collect::<Vec<_>>(),
        [ids[nodes[1]], ids[nodes[2]]]
    );
    assert_eq!(skin.matrix_spaces(), SkinMatrixSpaces::canonical());
    let rows = primitive.influences().unwrap();
    assert_eq!(rows.len(), 10);
    for (vertex, row) in rows.iter().enumerate() {
        assert_eq!(row.joint_indices().len(), 4);
        for lane in 0..4 {
            assert_eq!(
                row.joint_indices()[lane],
                u32::from(source_u16(INFLUENCES, vertex * 16 + lane * 2))
            );
            assert_eq!(
                row.weights()[lane].to_bits(),
                source_f32(INFLUENCES, 160 + vertex * 16 + lane * 4).to_bits()
            );
        }
    }
    let clip = scene.animation_clips().next().unwrap();
    assert_eq!(
        (clip.duration(), clip.time_domain(), clip.channel_count()),
        (5.5, AnimationTimeDomain::Seconds, 1)
    );
    let channel = clip.channels().next().unwrap();
    assert_eq!(
        channel.target(),
        AnimationTarget::NodeRotation(ids[nodes[2]])
    );
    assert_eq!(channel.interpolation(), AnimationInterpolation::Linear);
    assert_eq!((channel.key_count(), channel.value_width()), (12, 4));
    assert_eq!(
        (channel.pre_extrapolation(), channel.post_extrapolation()),
        (
            AnimationExtrapolation::Constant,
            AnimationExtrapolation::Constant
        )
    );
    assert!(channel.in_tangents().is_none() && channel.out_tangents().is_none());
    for (key, &time) in channel.key_times().iter().enumerate() {
        assert_eq!(time, key as f64 * 0.5);
        assert_eq!(
            time.to_bits(),
            f64::from(source_f32(ANIMATION, key * 4)).to_bits()
        );
    }
    let raw_bits: Vec<_> = (48..240)
        .step_by(4)
        .map(|offset| source_f32(ANIMATION, offset).to_bits())
        .collect();
    assert_eq!(
        channel
            .values()
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        raw_bits
    );
    let limits = SceneSnapshotLimits::try_new(64 * 1024, 256, 1_000_000)?;
    let snapshot = scene.capture_snapshot(limits)?;
    assert!(!snapshot.preview_bytes_truncated() && !snapshot.preview_items_truncated());
    let encoded = raw_bits
        .iter()
        .map(|bits| format!("0x{bits:08x}"))
        .collect::<Vec<_>>()
        .join(",");
    assert!(
        snapshot
            .preview()
            .contains(&format!("values(present,total=48)=[{encoded}]"))
    );
    let worlds = scene.base_pose_world_transforms(SpatialQueryLimits::new(100, 4096), None)?;
    let joint = worlds.node_transform(ids[nodes[2]])?;
    point([joint[3][0], joint[3][1], joint[3][2]], [0.0, 1.0, 0.0]);
    let asset = ApplicationAsset::from_scene(&scene)?;
    assert_eq!(
        (asset.mesh_count(), asset.instances.len(), asset.skins.len()),
        (1, 1, 1)
    );
    assert_eq!(asset.instances[0].node, nodes[0]);
    assert_eq!(asset.instances[0].skin, Some(0));
    assert_eq!(asset.skins[0].joints, [nodes[1], nodes[2]]);
    assert_eq!(
        asset.animations()[0].channels[0].target,
        ChannelTarget::Rotation(nodes[2])
    );
    assert_eq!(asset.skins[0].inverse_binds.len(), 2);
    for (index, matrix) in asset.skins[0].inverse_binds.iter().enumerate() {
        for (cell, value) in matrix.cols.into_iter().flatten().enumerate() {
            assert_eq!(
                value.to_bits(),
                source_f32(BINDS, index * 64 + cell * 4).to_bits()
            );
        }
    }
    assert_eq!(rotation_bits(&asset), raw_bits);
    assert_eq!(scene.capture_snapshot(limits)?, snapshot);
    drop(scene);
    drop(evidence);
    drop(importer);
    drop(io);
    let by_source = source_vertices(&asset, false);
    assert_samples(&asset, by_source, 1.0)?;
    assert_eq!(rotation_bits(&asset), raw_bits);

    // process_file owns and drops its Scene/importer/IO. Preserve intentionally retains
    // the source's absent normals; PositionOnly makes no shaded-surface claim.
    let output = process_file(
        &root,
        PRIMARY,
        Options {
            normal_intent: NormalIntent::Preserve,
            ..Options::default()
        },
    )?;
    assert!(output.import_evidence.loss_evidence().is_empty());
    let converted = output.asset;
    drop(output.import_evidence);
    assert_eq!(converted.roots.len(), 2);
    // Source roots [0,1] and node 1's sole child 2 give the converted correspondence.
    let joint_root = converted.roots[1];
    assert_eq!(converted.nodes[joint_root].children.len(), 1);
    let converted_nodes = [
        converted.roots[0],
        joint_root,
        converted.nodes[joint_root].children[0],
    ];
    assert_eq!(converted.instances[0].node, converted_nodes[0]);
    assert_eq!(
        converted.skins[0].joints,
        [converted_nodes[1], converted_nodes[2]]
    );
    assert_eq!(
        converted.animations()[0].channels[0].target,
        ChannelTarget::Rotation(converted_nodes[2])
    );
    let transported: Vec<_> = (0..48)
        .map(|component| {
            let value = source_f32(ANIMATION, 48 + component * 4);
            (if component % 4 < 2 { -value } else { value }).to_bits()
        })
        .collect();
    assert_eq!(rotation_bits(&converted), transported);
    let by_source = source_vertices(&converted, true);
    assert_samples(&converted, by_source, 100.0)?;
    assert_eq!(rotation_bits(&converted), transported);
    Ok(())
}
