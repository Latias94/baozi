#![cfg(all(feature = "format-gltf", feature = "postprocess"))]

use baozi::postprocess::{
    LengthRounding, PostProcessCause, PostProcessControl, PostProcessRunError,
    SpaceConversionIssue, SpaceConversionOptions, convert_scene_space,
};
use baozi::{
    AssetPath, Importer, MemoryAssetIo, NumericConversionError, SpatialQueryLimits, TargetSpace,
    ValidatedScene,
};

fn import_triangle(x: f32, translation: f32) -> ValidatedScene {
    let min = f64::from(x);
    let max = min + 1.0;
    let document = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
        "nodes":[{{"mesh":0,"translation":[{},0,0]}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
        "buffers":[{{"uri":"positions.bin","byteLength":36}}],
        "bufferViews":[{{"buffer":0,"byteLength":36}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3",
        "min":[{min},0,0],"max":[{max},1,0]}}]}}"#,
        f64::from(translation),
    );
    let positions: [f32; 9] = [x, 0.0, 0.0, x + 1.0, 0.0, 0.0, x, 1.0, 0.0];
    let source = AssetPath::new("triangle.gltf").unwrap();
    let io = MemoryAssetIo::new();
    io.try_insert(source.clone(), document.into_bytes().into())
        .unwrap();
    io.try_insert(
        AssetPath::new("positions.bin").unwrap(),
        positions.into_iter().flat_map(f32::to_le_bytes).collect(),
    )
    .unwrap();
    Importer::new()
        .unwrap()
        .read_asset(&io, source)
        .unwrap()
        .into_parts()
        .0
}

fn world_x_meters(scene: &ValidatedScene) -> [f64; 2] {
    let limits = SpatialQueryLimits::new(1_000, 1_000);
    let instance = scene.mesh_instances().next().unwrap();
    let world = scene.base_pose_world_transforms(limits, None).unwrap();
    let bounds = world
        .instance_bounds(instance, limits, None)
        .unwrap()
        .unwrap();
    let meters = scene.space().unit_scale_to_meters.unwrap();
    [bounds.min[0] * meters, bounds.max[0] * meters]
}

fn options(scene: &ValidatedScene, meters: f64) -> SpaceConversionOptions {
    let space = scene.space();
    SpaceConversionOptions {
        target: TargetSpace::try_new(
            space.handedness,
            space.up_axis,
            space.front_axis,
            meters,
            space.front_face_winding,
        )
        .unwrap(),
        source_assumptions: None,
        ..Default::default()
    }
}

#[test]
fn centimeter_conversion_cannot_silently_move_a_recentered_triangle() {
    const EXPECTED: [f64; 2] = [0.125, 1.125];
    const OFFSET: f32 = 1_572_864.0;
    const X: f32 = OFFSET + 0.375;
    const TRANSLATION: f32 = -OFFSET - 0.25;
    for (x, translation) in [(0.125, 0.0), (X, TRANSLATION)] {
        let mut scene = import_triangle(x, translation);
        assert_eq!(world_x_meters(&scene), EXPECTED);
        let double = options(&scene, 0.5);
        convert_scene_space(&mut scene, double, PostProcessControl::default()).unwrap();
        assert_eq!(world_x_meters(&scene), EXPECTED);
    }

    let mut baked = import_triangle(0.125, 0.0);
    let centimeters = options(&baked, 0.01);
    convert_scene_space(&mut baked, centimeters, PostProcessControl::default()).unwrap();
    assert_eq!(world_x_meters(&baked), EXPECTED);

    let mut recentered = import_triangle(X, TRANSLATION);
    let generation = recentered.generation();
    let failure = convert_scene_space(&mut recentered, centimeters, PostProcessControl::default())
        .unwrap_err();
    assert!(matches!(
        failure,
        PostProcessRunError::Rejected {
            cause: PostProcessCause::Space(SpaceConversionIssue::NumericNode {
                node: 0,
                source: NumericConversionError::RoundedLength,
            }),
            ..
        }
    ));
    assert_eq!(recentered.generation(), generation);
    assert_eq!(world_x_meters(&recentered), EXPECTED);

    let mut offset = import_triangle(X, 0.0);
    let generation = offset.generation();
    let failure =
        convert_scene_space(&mut offset, centimeters, PostProcessControl::default()).unwrap_err();
    assert!(matches!(
        failure,
        PostProcessRunError::Rejected {
            cause: PostProcessCause::Space(SpaceConversionIssue::NumericGeometry {
                attribute: 0,
                source: NumericConversionError::RoundedLength,
            }),
            ..
        }
    ));
    assert_eq!(offset.generation(), generation);
    assert_eq!(world_x_meters(&offset), [1_572_864.375, 1_572_865.375]);

    let rounded = SpaceConversionOptions {
        length_rounding: LengthRounding::Allow,
        ..centimeters
    };
    convert_scene_space(&mut recentered, rounded, PostProcessControl::default()).unwrap();
    assert_eq!(world_x_meters(&recentered), [0.0, 1.12]);
}
