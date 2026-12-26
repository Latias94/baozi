use baozi_core::{
    AnimationClipId, AnimationTarget, AnimationValues, AttributeDomain, MeshInstanceId,
};
use baozi_eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi_format_usd::UsdImporter;
use baozi_import::{ImportErrorKind, ImportLimits, ImportMode, Importer};

const DEFAULT_WEIGHTS: &str = "float[] blendShapeWeights = [-0.5, 0.25, 0.25]";
const SAMPLED_WEIGHTS: &str = r"float[] blendShapeWeights.timeSamples = {
    30: [1, 0, 1.5],
    10: [0, 0, 0.5],
    20: [0.5, 1, 0.75]
}";
const NORMAL_OFFSETS: &str = "uniform vector3f[] normalOffsets = [(0, 0.25, 0), (0, 0, 0.5)]";
const INBETWEEN: &str =
    "uniform vector3f[] inbetweens:Half = [(0, 0, 3), (0, 0, 4)] (weight = 0.5)";

fn importer(mode: ImportMode) -> Importer {
    Importer::default().with_format(UsdImporter).with_mode(mode)
}

fn mesh_layer(default: &str, samples: &str, normals: &str, inbetween: &str) -> String {
    format!(
        r#"#usda 1.0
(
    defaultPrim = "Rig"
    upAxis = "Y"
    metersPerUnit = 1
    timeCodesPerSecond = 20
    startTimeCode = 10
    endTimeCode = 30
)
def SkelRoot "Rig" (prepend apiSchemas = ["SkelBindingAPI"]) {{
    rel skel:animationSource = <Motion>
    def SkelAnimation "Motion" {{
        uniform token[] blendShapes = ["Dense", "Elsewhere", "Sparse"]
        {default}
        {samples}
    }}
    def Material "Mat" {{
        token outputs:surface.connect = </Rig/Mat/Surface.outputs:surface>
        def Shader "Surface" {{
            uniform token info:id = "UsdPreviewSurface"
            token outputs:surface
        }}
    }}
    def Mesh "Panel" (prepend apiSchemas = ["SkelBindingAPI", "MaterialBindingAPI"]) {{
        uniform token subdivisionScheme = "none"
        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0), (0, 0, 1), (7, 7, 7)]
        int[] faceVertexCounts = [3, 3, 3]
        int[] faceVertexIndices = [0, 1, 2, 0, 2, 3, 0, 3, 1]
        normal3f[] normals = [(0, 0, 1), (0, 0, 1), (0, 0, 1),
                              (1, 0, 0), (1, 0, 0), (1, 0, 0),
                              (0, 1, 0), (0, 1, 0), (0, 1, 0)] (interpolation = "faceVarying")
        texCoord2f[] primvars:st = [(0, 0), (1, 0), (0, 1), (1, 1), (0.5, 0.5)] (interpolation = "vertex")
        uniform token[] skel:blendShapes = ["Sparse", "Dense", "Still"]
        rel skel:blendShapeTargets = [<SparseShape>, </Rig/Panel/DenseShape>, <StillShape>]
        def GeomSubset "Side" (prepend apiSchemas = ["MaterialBindingAPI"]) {{
            uniform token elementType = "face"
            uniform token familyName = "materialBind"
            int[] indices = [2]
            rel material:binding = </Rig/Mat>
        }}
        def BlendShape "SparseShape" {{
            uniform int[] pointIndices = [2, 0]
            uniform vector3f[] offsets = [(0, 2, 0), (2, 0, 0)]
            {normals}
            {inbetween}
        }}
        def BlendShape "DenseShape" {{
            uniform vector3f[] offsets = [(0, 0, 4), (0, 0, 1), (0, 0, 2), (0, 0, 3), (0, 0, 5)]
        }}
        def BlendShape "StillShape" {{
            uniform int[] pointIndices = [4]
            uniform vector3f[] offsets = [(9, 0, 0)]
        }}
    }}
}}
"#
    )
}

fn strict(source: &str) -> baozi_core::Scene {
    let report = importer(ImportMode::Strict)
        .read_bytes("morph.usda", source.as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    report.scene.validate().unwrap();
    report.scene
}

#[test]
fn sparse_and_dense_shapes_follow_source_points_across_a_seam_and_material_subset() {
    use baozi_core::{MorphDelta, TexcoordValues};

    let scene = strict(&mesh_layer(
        DEFAULT_WEIGHTS,
        SAMPLED_WEIGHTS,
        NORMAL_OFFSETS,
        "",
    ));
    assert!(scene.skins.is_empty());
    assert_eq!(scene.nodes.len(), 2);
    let [mesh] = scene.meshes.as_slice() else {
        panic!("expected one mesh");
    };
    assert_eq!(
        mesh.morph_targets
            .iter()
            .map(|target| target.name.as_deref().unwrap())
            .collect::<Vec<_>>(),
        ["Sparse", "Dense", "Still"]
    );
    assert_eq!(mesh.default_morph_weights, [0.25, -0.5, 0.0]);
    let [clip] = scene.animations.as_slice() else {
        panic!("expected one clip");
    };
    assert_eq!(clip.duration, 1.0);
    let [channel] = clip.channels.as_slice() else {
        panic!("expected one channel");
    };
    assert_eq!(
        channel.target,
        AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId(0))
    );
    assert_eq!(channel.timestamps, [0.0, 0.5, 1.0]);
    assert!(
        matches!(&channel.values, AnimationValues::MorphWeights { target_count: 3, values }
            if values == &[0.5, 0.0, 0.0, 0.75, 0.5, 0.0, 1.5, 1.0, 0.0])
    );

    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let mut evaluated = EvaluatedPrimitive::default();
    for (time, expected) in [(None, [0.5, 0.0, -2.0]), (Some(0.25), [1.25, 0.0, 1.0])] {
        if let Some(time) = time {
            evaluator
                .evaluate_clip(&scene, AnimationClipId(0), time, &mut pose)
                .unwrap();
        }
        let mut origins = Vec::new();
        assert_eq!(mesh.primitives.len(), 2);
        for (row, primitive) in mesh.primitives.iter().enumerate() {
            assert_eq!(
                primitive.normals.as_ref().unwrap().domain,
                AttributeDomain::Vertex
            );
            let TexcoordValues::Vec2(uv) = &primitive.texcoords[0].values else {
                panic!("expected 2D UVs");
            };
            assert_eq!(primitive.texcoords[0].domain, AttributeDomain::Vertex);
            evaluator
                .deform_primitive_at(&scene, &pose, MeshInstanceId(0), 0, row, &mut evaluated)
                .unwrap();
            let Some(MorphDelta::Dense(dense)) = &primitive.morph_deltas[1].positions else {
                panic!("expected a dense position delta");
            };
            let Some(MorphDelta::Sparse { indices, values }) = &primitive.morph_deltas[0].positions
            else {
                panic!("expected a sparse position delta");
            };
            let normals = evaluated.normals().unwrap();
            for (vertex, (&point, normal)) in evaluated.positions.iter().zip(normals).enumerate() {
                if point != expected {
                    continue;
                }
                assert_eq!(uv[vertex], [0.0, 0.0]);
                assert_eq!(dense[vertex], [0.0, 0.0, 4.0]);
                assert_eq!(
                    values[indices.binary_search(&(vertex as u32)).unwrap()],
                    [2.0, 0.0, 0.0]
                );
                origins.push(*normal);
            }
        }
        assert_eq!(origins.len(), 3);
        assert!(origins.contains(&[0.0, 0.0, 1.0]));
        assert!(
            origins
                .iter()
                .any(|&[x, y, z]| x > 0.9 && y == 0.0 && z > 0.0)
        );
        assert!(
            origins
                .iter()
                .any(|&[x, y, z]| x == 0.0 && y > 0.9 && z > 0.0)
        );
    }
}

#[test]
fn default_and_sampled_weights_are_independent() {
    let scene = strict(&mesh_layer(DEFAULT_WEIGHTS, "", "", ""));
    assert_eq!(scene.meshes[0].default_morph_weights, [0.25, -0.5, 0.0]);
    assert!(scene.animations.is_empty());

    let scene = strict(&mesh_layer("", SAMPLED_WEIGHTS, "", ""));
    assert_eq!(scene.meshes[0].default_morph_weights, [0.0; 3]);
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    assert_eq!(pose.morph_weights(MeshInstanceId(0)).unwrap(), &[0.0; 3]);
    evaluator
        .evaluate_clip(&scene, AnimationClipId(0), 0.0, &mut pose)
        .unwrap();
    assert_eq!(
        pose.morph_weights(MeshInstanceId(0)).unwrap(),
        &[0.5, 0.0, 0.0]
    );
}

#[test]
fn matching_display_names_do_not_change_the_animation_token_mapping() {
    let source = mesh_layer(DEFAULT_WEIGHTS, SAMPLED_WEIGHTS, "", "")
        .replace(
            r#"def BlendShape "SparseShape" {"#,
            r#"def BlendShape "SparseShape" (displayName = "Same name") {"#,
        )
        .replace(
            r#"def BlendShape "DenseShape" {"#,
            r#"def BlendShape "DenseShape" (displayName = "Same name") {"#,
        );
    let scene = strict(&source);
    let mesh = &scene.meshes[0];
    assert_eq!(mesh.morph_targets[0].name.as_deref(), Some("Same name"));
    assert_eq!(mesh.morph_targets[1].name.as_deref(), Some("Same name"));
    assert_eq!(mesh.morph_targets[2].name.as_deref(), Some("Still"));
    assert_eq!(mesh.default_morph_weights, [0.25, -0.5, 0.0]);
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    SceneEvaluator::new()
        .evaluate_clip(&scene, AnimationClipId(0), 0.5, &mut pose)
        .unwrap();
    assert_eq!(
        pose.morph_weights(MeshInstanceId(0)).unwrap(),
        &[0.75, 0.5, 0.0]
    );
}

#[test]
fn a_mesh_can_bind_its_own_animation_without_a_skel_root_or_skeleton() {
    let source = mesh_layer(DEFAULT_WEIGHTS, SAMPLED_WEIGHTS, "", "")
        .replace(r#"def SkelRoot "Rig" (prepend apiSchemas = ["SkelBindingAPI"])"#, r#"def Xform "Rig""#)
        .replace("    rel skel:animationSource = <Motion>\n", "")
        .replace(
            "        uniform token subdivisionScheme",
            "        rel skel:animationSource = <../Motion>\n        uniform token subdivisionScheme",
        );
    let scene = strict(&source);
    assert!(scene.skins.is_empty());
    assert_eq!(scene.meshes[0].default_morph_weights, [0.25, -0.5, 0.0]);
    let [channel] = scene.animations[0].channels.as_slice() else {
        panic!("expected one mesh animation channel");
    };
    assert_eq!(
        channel.target,
        AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId(0))
    );
}

#[test]
fn dense_normal_offsets_and_explicit_empty_point_indices_use_point_order() {
    use baozi_core::MorphDelta;

    let source = mesh_layer(DEFAULT_WEIGHTS, "", "", "").replace(
        r#"def BlendShape "DenseShape" {"#,
        r#"def BlendShape "DenseShape" {
            uniform int[] pointIndices = []
            uniform vector3f[] normalOffsets = [(1, 0, 0), (2, 0, 0), (3, 0, 0), (4, 0, 0), (5, 0, 0)]"#,
    );
    let scene = strict(&source);
    for primitive in &scene.meshes[0].primitives {
        let Some(MorphDelta::Dense(normals)) = &primitive.morph_deltas[1].normals else {
            panic!("expected a dense normal delta");
        };
        for (point, normal) in primitive.positions.as_f32().unwrap().iter().zip(normals) {
            let source = match *point {
                [0.0, 0.0, 0.0] => 1.0,
                [1.0, 0.0, 0.0] => 2.0,
                [0.0, 1.0, 0.0] => 3.0,
                [0.0, 0.0, 1.0] => 4.0,
                [7.0, 7.0, 7.0] => 5.0,
                _ => panic!("unexpected projected point"),
            };
            assert_eq!(*normal, [source, 0.0, 0.0]);
        }
    }
}

const SKIN_AND_MORPH: &str = include_str!("../fixtures/skinned_morph.usda");

#[test]
fn blend_shapes_share_the_skeleton_animation_and_deform_before_skinning() {
    let scene = strict(SKIN_AND_MORPH);
    let [instance] = scene.mesh_instances.as_slice() else {
        panic!("expected one instance");
    };
    assert!(instance.skin.is_some());
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let mut mesh = EvaluatedPrimitive::default();
    for (time, x) in [
        (None, 1.0),
        (Some(0.0), 0.0),
        (Some(0.5), 3.0),
        (Some(1.0), 8.0),
    ] {
        if let Some(time) = time {
            evaluator
                .evaluate_clip(&scene, AnimationClipId(0), time, &mut pose)
                .unwrap();
        }
        evaluator
            .deform_positions_at(&scene, &pose, MeshInstanceId(0), 0, 0, &mut mesh)
            .unwrap();
        assert_eq!(mesh.positions[0], [x, 0.0, 0.0], "{time:?}");
    }
}

#[test]
fn shared_skeleton_remaps_each_meshs_blend_shape_subset_by_token() {
    let mesh = |name, shapes| {
        format!(
            r#"def Mesh "{name}" (prepend apiSchemas = ["SkelBindingAPI"]) {{
        uniform token subdivisionScheme = "none"
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
        point3f[] points = [(1, 0, 0), (0, 1, 0), (0, 0, 0)]
        int[] primvars:skel:jointIndices = [0] (interpolation = "constant"; elementSize = 1)
        float[] primvars:skel:jointWeights = [1] (interpolation = "constant"; elementSize = 1)
        rel skel:skeleton = </Rig/Skeleton>
        rel skel:animationSource = </Rig/Motion>
        {shapes}
    }}"#
        )
    };
    let body = mesh(
        "body",
        r#"
        uniform token[] skel:blendShapes = ["BodySmile", "Muscle"]
        rel skel:blendShapeTargets = [<Smile>, <Muscle>]
        def BlendShape "Smile" (displayName = "smile") {
            uniform int[] pointIndices = [0]
            uniform vector3f[] offsets = [(2, 0, 0)]
        }
        def BlendShape "Muscle" {
            uniform int[] pointIndices = [0]
            uniform vector3f[] offsets = [(0, 2, 0)]
        }"#,
    );
    let eyelashes = mesh(
        "eyelashes",
        r#"
        uniform token[] skel:blendShapes = ["LashSmile"]
        rel skel:blendShapeTargets = <Smile>
        def BlendShape "Smile" (displayName = "smile") {
            uniform int[] pointIndices = [0]
            uniform vector3f[] offsets = [(0, 0, 2)]
        }"#,
    );
    let garment = mesh("garment", "");
    let scene = strict(&format!(
        r#"#usda 1.0
(
    defaultPrim = "Rig"
    upAxis = "Y"
    metersPerUnit = 1
    timeCodesPerSecond = 1
    startTimeCode = 0
    endTimeCode = 1
)
def SkelRoot "Rig" {{
    def Skeleton "Skeleton" (prepend apiSchemas = ["SkelBindingAPI"]) {{
        uniform token[] joints = ["Joint"]
        uniform matrix4d[] bindTransforms = [((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1))]
        uniform matrix4d[] restTransforms = [((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1))]
        rel skel:animationSource = </Rig/Motion>
    }}
    def SkelAnimation "Motion" {{
        uniform token[] joints = ["Joint"]
        float3[] translations = [(0, 0, 0)]
        float3[] translations.timeSamples = {{0: [(0, 0, 0)], 1: [(2, 0, 0)]}}
        quatf[] rotations = [(1, 0, 0, 0)]
        half3[] scales = [(1, 1, 1)]
        uniform token[] blendShapes = ["Muscle", "LashSmile", "BodySmile"]
        float[] blendShapeWeights = [0.375, 0.75, 0.25]
        float[] blendShapeWeights.timeSamples = {{0: [0.25, 0.625, 0.125], 1: [0.5, 0.125, 1]}}
    }}
    {body}
    {eyelashes}
    {garment}
}}
"#
    ));
    assert_eq!(scene.skins.len(), 1);
    assert_eq!(scene.mesh_instances.len(), 3);
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    evaluator
        .evaluate_clip(&scene, AnimationClipId(0), 0.5, &mut pose)
        .unwrap();
    for (ordinal, instance) in scene.mesh_instances.iter().enumerate() {
        assert_eq!(instance.skin, Some(baozi_core::SkinId(0)));
        let mesh = &scene[instance.mesh];
        let (defaults, sampled, point): (&[f32], &[f32], _) = match mesh.name.as_deref() {
            Some("body") => (&[0.25, 0.375], &[0.5625, 0.375], [3.125, 0.75, 0.0]),
            Some("eyelashes") => (&[0.75], &[0.375], [2.0, 0.0, 0.75]),
            Some("garment") => (&[], &[], [2.0, 0.0, 0.0]),
            _ => panic!("unexpected mesh {:?}", mesh.name),
        };
        let id = MeshInstanceId::try_from(ordinal).unwrap();
        assert_eq!(mesh.morph_targets.len(), defaults.len());
        assert_eq!(mesh.default_morph_weights, defaults);
        assert_eq!(pose.morph_weights(id).unwrap(), sampled);
        let mut evaluated = EvaluatedPrimitive::default();
        evaluator
            .deform_positions_at(&scene, &pose, id, 0, 0, &mut evaluated)
            .unwrap();
        assert_eq!(evaluated.positions[0], point);
    }
}

const MORPH_ONLY_DUMMY_RIG: &str = r#"#usda 1.0
(
    defaultPrim = "Rig"
    timeCodesPerSecond = 20
    startTimeCode = 10
    endTimeCode = 30
)
def SkelRoot "Rig" {
    def Skeleton "MorphRig" (prepend apiSchemas = ["SkelBindingAPI"]) {
        uniform token[] joints = ["Root"]
        uniform matrix4d[] bindTransforms = [((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1))]
        uniform matrix4d[] restTransforms = [((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1))]
        rel skel:animationSource = </Rig/Motion>
    }
    def SkelAnimation "Motion" {
        uniform token[] blendShapes = ["Push"]
        float[] blendShapeWeights = [0.25]
        float[] blendShapeWeights.timeSamples = {10: [0], 30: [1]}
    }
    def Mesh "Panel" (prepend apiSchemas = ["SkelBindingAPI"]) {
        uniform token subdivisionScheme = "none"
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
        rel skel:skeleton = </Rig/MorphRig>
        rel skel:animationSource = </Rig/Motion>
        uniform token[] skel:blendShapes = ["Push"]
        rel skel:blendShapeTargets = </Rig/Panel/PushShape>
        def BlendShape "PushShape" {
            uniform int[] pointIndices = [0]
            uniform vector3f[] offsets = [(2, 0, 0)]
        }
    }
}
"#;

#[test]
fn morph_only_binding_keeps_authored_joints_without_creating_a_skin() {
    let scene = strict(MORPH_ONLY_DUMMY_RIG);
    assert!(scene.skins.is_empty());
    assert_eq!(scene.nodes.len(), 4);
    assert!(
        scene
            .canonical_node_paths()
            .iter()
            .any(|path| path == "/Rig/MorphRig/Root")
    );
    assert!(scene.meshes[0].primitives[0].influences.is_none());
    assert_eq!(scene.meshes[0].default_morph_weights, [0.25]);
    let [channel] = scene.animations[0].channels.as_slice() else {
        panic!("expected only the weight channel");
    };
    assert_eq!(
        channel.target,
        AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId(0))
    );
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let mut evaluated = EvaluatedPrimitive::default();
    for (time, expected) in [(None, 0.5), (Some(0.25), 0.5), (Some(1.0), 2.0)] {
        if let Some(time) = time {
            evaluator
                .evaluate_clip(&scene, AnimationClipId(0), time, &mut pose)
                .unwrap();
        }
        evaluator
            .deform_positions_at(&scene, &pose, MeshInstanceId(0), 0, 0, &mut evaluated)
            .unwrap();
        assert_eq!(evaluated.positions[0], [expected, 0.0, 0.0]);
    }
}

#[test]
fn an_inbetween_reports_loss_and_lenient_keeps_the_primary_shape_and_weights() {
    let source = mesh_layer(DEFAULT_WEIGHTS, SAMPLED_WEIGHTS, NORMAL_OFFSETS, INBETWEEN);
    let error = importer(ImportMode::Strict)
        .read_bytes("inbetween.usda", source.as_bytes())
        .unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::InvalidData { message, .. } if message.contains("inbetweens")),
        "{error}"
    );
    let report = importer(ImportMode::Lenient)
        .read_bytes("inbetween.usda", source.as_bytes())
        .unwrap();
    let [diagnostic] = report.diagnostics.as_slice() else {
        panic!("expected one diagnostic, got {:?}", report.diagnostics);
    };
    assert_eq!(diagnostic.code, "usd.skel_blend_shape_inbetweens");
    assert!(diagnostic.message.contains("/Rig/Panel/SparseShape"));
    assert_eq!(
        report.scene,
        strict(&mesh_layer(
            DEFAULT_WEIGHTS,
            SAMPLED_WEIGHTS,
            NORMAL_OFFSETS,
            ""
        ))
    );
}

#[test]
fn malformed_shape_indices_and_weight_rows_are_rejected() {
    let source = mesh_layer(DEFAULT_WEIGHTS, SAMPLED_WEIGHTS, NORMAL_OFFSETS, "");
    for (from, to, reason) in [
        (
            "pointIndices = [2, 0]",
            "pointIndices = [2, 2]",
            "duplicate point index",
        ),
        (
            "pointIndices = [2, 0]",
            "pointIndices = [2, 5]",
            "point index 5",
        ),
        (
            "pointIndices = [2, 0]",
            "pointIndices = [2]",
            "offset count",
        ),
        (
            r#"["Sparse", "Dense", "Still"]"#,
            r#"["Sparse", "Dense", "Dense"]"#,
            "duplicate skel:blendShapes token",
        ),
        (
            r#"["Dense", "Elsewhere", "Sparse"]"#,
            r#"["Dense", "Dense", "Sparse"]"#,
            "duplicate animation blendShapes token",
        ),
        (
            "[-0.5, 0.25, 0.25]",
            "[-0.5, 0.25]",
            "blendShapeWeights count",
        ),
        (
            "20: [0.5, 1, 0.75]",
            "20: [0.5, 1]",
            "blendShapeWeights.timeSamples count",
        ),
    ] {
        let error = importer(ImportMode::Strict)
            .read_bytes("malformed.usda", source.replace(from, to).as_bytes())
            .unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::InvalidData { message, .. } if message.contains(reason)),
            "{error}"
        );
    }
}

#[test]
fn normal_seams_are_charged_to_the_vertex_quota() {
    let importer =
        importer(ImportMode::Strict).with_limits(ImportLimits::default().with_max_vertices(8));
    importer
        .read_bytes("base.usda", mesh_layer("", "", "", "").as_bytes())
        .unwrap();
    let error = importer
        .read_bytes(
            "seam.usda",
            mesh_layer("", "", NORMAL_OFFSETS, "").as_bytes(),
        )
        .unwrap_err();
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "vertices",
                ..
            }
        ),
        "{error}"
    );
}
