use baozi_core::{AuthoredTransform, MetadataValue, Scene};
use baozi_format_usd::UsdImporter;
use baozi_import::{
    AssetPath, CancellationToken, CustomPropertiesOptions, ImportError, ImportErrorKind,
    ImportLimits, ImportMode, ImportReport, Importer, MemoryAssetIo,
};

const TRIANGLE: &str = r#"
    uniform token subdivisionScheme = "none"
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
"#;

fn read(source: &str, mode: ImportMode) -> Result<ImportReport, ImportError> {
    Importer::default()
        .with_format(UsdImporter)
        .with_mode(mode)
        .read_bytes(
            "instancer.usda",
            source.replace("TRIANGLE", TRIANGLE).as_bytes(),
        )
}

fn strict(source: &str) -> Scene {
    let report = read(source, ImportMode::Strict).unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    report.scene
}

fn placement_origins(scene: &Scene) -> Vec<[f64; 3]> {
    let worlds = scene.compute_world_transforms();
    let visibility = scene.compute_effective_visibility();
    scene
        .placements(&worlds)
        .filter(|placement| placement.node.is_none_or(|node| visibility[node.index()]))
        .map(|placement| placement.transform.transform_point3_f64([0.0; 3]))
        .collect()
}

#[test]
fn unrepresentable_constant_instancer_opacity_reports_loss() {
    let source = r#"#usda 1.0
def Mesh "Prototype" { TRIANGLE }
def Xform "Tinted" {
    float[] primvars:displayOpacity = [0.2, 0.8]
    def PointInstancer "Crowd" {
        color3f[] primvars:displayColor = [(1, 0, 0)]
        rel prototypes = </Prototype>
        int[] protoIndices = [0]
        point3f[] positions = [(1, 0, 0)]
    }
}
"#;
    let error = read(source, ImportMode::Strict).unwrap_err();
    assert!(
        error.to_string().contains("primvars:displayOpacity"),
        "{error}"
    );
    let report = read(source, ImportMode::Lenient).unwrap();
    let [warning] = report.diagnostics.as_slice() else {
        panic!(
            "expected an opacity diagnostic, got {:?}",
            report.diagnostics
        );
    };
    assert_eq!(warning.code, "usd.primvar");
    assert!(
        warning
            .message
            .contains("constant interpolation requires one element")
    );
    let scene = report.scene;
    scene.validate().unwrap();
    let tinted = scene.mesh_instances[1].mesh;
    assert_eq!(
        scene[tinted].primitives[0].colors[0].values,
        [[1.0, 0.0, 0.0, 1.0]; 3]
    );
    assert!(scene.meshes[0].primitives[0].colors.is_empty());
}

#[test]
fn prefers_nonempty_float_orientations_and_masks_signed_64_bit_ids() {
    let scene = strict(
        r#"#usda 1.0
def PointInstancer "Crowd" {
    double3 xformOp:translate = (0, 10, 0)
    uniform token[] xformOpOrder = ["xformOp:translate"]
    rel prototypes = </Crowd/Triangle>
    int[] protoIndices = [0, 0, 0, 0]
    point3f[] positions = [(10, 2, 3), (20, 0, 0), (30, 0, 0), (40, 0, 0)]
    float3[] scales = [(2, 3, 4), (1, 1, 1), (-1, 2, 0), (1, 1, 1)]
    quath[] orientations = [(1, 0, 0, 0), (1, 0, 0, 0), (1, 0, 0, 0), (1, 0, 0, 0)]
    quatf[] orientationsf = [(0.5, 0.5, 0.5, 0.5), (1, 0, 0, 0), (1, 0, 0, 0), (1, 0, 0, 0)]
    int64[] ids = [-8, 4294967298, 20, 4294967298]
    int64[] invisibleIds = [4294967298, 123456]
    def Mesh "Triangle" {
        double3 xformOp:translate = (2, 0, 0)
        uniform token[] xformOpOrder = ["xformOp:translate"]
        TRIANGLE
    }
}
"#,
    );

    assert_eq!(scene.nodes.len(), 1);
    assert_eq!(scene.meshes.len(), 1);
    let [instance] = scene.mesh_instances.as_slice() else {
        panic!("expected one batch");
    };
    let transforms = instance.instance_transforms.as_deref().unwrap();
    assert_eq!(transforms.len(), 2);
    assert!(
        transforms
            .iter()
            .all(|t| matches!(t, AuthoredTransform::Trs { .. }))
    );
    assert_eq!(
        placement_origins(&scene),
        [[10.0, 16.0, 3.0], [28.0, 10.0, 0.0]]
    );
    let worlds = scene.compute_world_transforms();
    let first = scene.placements(&worlds).next().unwrap().transform;
    assert_eq!(
        first.transform_point3_f64([1.0, 2.0, 3.0]),
        [22.0, 18.0, 9.0]
    );
}

#[test]
fn child_prototypes_are_drawn_only_in_batches_and_sibling_meshes_are_shared() {
    let scene = strict(
        r#"#usda 1.0
def Xform "World" {
    def PointInstancer "Crowd" {
        rel prototypes = [<../Library/Family>, <Prototypes/HiddenLibrary>]
        int[] protoIndices = [0, 1, 0, 1]
        point3f[] positions = [(10, 0, 0), (20, 0, 0), (30, 0, 0), (40, 0, 0)]
        int64[] invisibleIds = [1]
        def Scope "Prototypes" {
            def Scope "HiddenLibrary" {
                double3 xformOp:translate = (500, 0, 0)
                uniform token[] xformOpOrder = ["xformOp:translate"]
                def Mesh "Inside" { TRIANGLE }
            }
        }
        def Mesh "Unused" { TRIANGLE }
    }
    def Xform "Library" {
        double3 xformOp:translate = (1000, 0, 0)
        uniform token[] xformOpOrder = ["xformOp:translate"]
        def Xform "Family" {
            double3 xformOp:translate = (1, 0, 0)
            uniform token[] xformOpOrder = ["xformOp:translate"]
            def Scope "Region" {
                def Mesh "Outside" {
                    double3 xformOp:translate = (0, 2, 0)
                    uniform token[] xformOpOrder = ["xformOp:translate"]
                    TRIANGLE
                }
            }
        }
    }
}
"#,
    );

    assert_eq!(scene.meshes.len(), 2);
    assert_eq!(scene.mesh_instances.len(), 3);
    assert!(scene.nodes.iter().all(|node| !matches!(
        node.name.as_deref(),
        Some("Prototypes" | "HiddenLibrary" | "Inside" | "Unused")
    )));
    let original = scene
        .mesh_instances
        .iter()
        .find(|i| i.instance_transforms.is_none())
        .unwrap();
    assert_eq!(scene[original.mesh].name.as_deref(), Some("Outside"));
    assert!(scene.mesh_instances.iter().any(|i| {
        i.mesh == original.mesh && i.instance_transforms.as_ref().is_some_and(|t| t.len() == 2)
    }));
    let mut origins = placement_origins(&scene);
    origins.sort_by(|a, b| a[0].total_cmp(&b[0]));
    assert_eq!(
        origins,
        [
            [11.0, 2.0, 0.0],
            [31.0, 2.0, 0.0],
            [40.0, 0.0, 0.0],
            [1001.0, 2.0, 0.0]
        ]
    );
}

#[test]
fn directly_targeted_mesh_below_pure_over_has_no_independent_placement() {
    let importer = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
        .with_option(CustomPropertiesOptions::CaptureAll);
    for (name, bytes) in [
        (
            "point_instancer.usda",
            include_bytes!("../fixtures/point_instancer.usda").as_slice(),
        ),
        (
            "point_instancer.usdc",
            include_bytes!("../fixtures/point_instancer.usdc").as_slice(),
        ),
        (
            "point_instancer.usdz",
            include_bytes!("../fixtures/point_instancer.usdz").as_slice(),
        ),
    ] {
        let report = importer
            .read_bytes(name, bytes)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(report.diagnostics.is_empty());
        let scene = report.scene;
        assert_eq!(scene.nodes.len(), 1);
        assert_eq!(placement_origins(&scene), [[2.0, 0.0, 0.0]]);
        let MetadataValue::Map(properties) = &scene.meshes[0].metadata["usd.custom"] else {
            panic!("prototype mesh custom properties were not captured");
        };
        assert_eq!(
            properties["studio:material"],
            MetadataValue::String("paint".into())
        );
    }
}

#[test]
fn unrelated_inherit_does_not_remove_prototypes_below_pure_over() {
    let mut source = include_str!("../fixtures/point_instancer.usda").to_owned();
    source.push_str(
        r#"
class Xform "_Defaults" {}
def Xform "Unrelated" (inherits = </_Defaults>) {}
"#,
    );
    let scene = strict(&source);
    assert_eq!(scene.nodes.len(), 2);
    assert_eq!(scene.meshes.len(), 1);
    assert_eq!(scene.mesh_instances.len(), 1);
    assert_eq!(placement_origins(&scene), [[2.0, 0.0, 0.0]]);
}

#[test]
fn text_and_crate_list_edits_apply_over_weaker_prototypes() {
    let weaker = r#"#usda 1.0
def PointInstancer "Crowd" {
    rel prototypes = [<Prototypes/B>, <Prototypes/D>]
    int[] protoIndices = [0, 1, 2]
    point3f[] positions = [(0, 0, 0), (10, 0, 0), (20, 0, 0)]
    def Scope "Prototypes" {
        def Mesh "A" {
            double3 xformOp:translate = (1, 0, 0)
            uniform token[] xformOpOrder = ["xformOp:translate"]
            TRIANGLE
        }
        def Mesh "B" {
            double3 xformOp:translate = (2, 0, 0)
            uniform token[] xformOpOrder = ["xformOp:translate"]
            TRIANGLE
        }
        def Mesh "C" {
            double3 xformOp:translate = (3, 0, 0)
            uniform token[] xformOpOrder = ["xformOp:translate"]
            TRIANGLE
        }
    }
}
"#
    .replace("TRIANGLE", TRIANGLE);
    for (name, source) in [
        (
            "relationship_list_ops.usda",
            include_bytes!("../fixtures/relationship_list_ops.usda").as_slice(),
        ),
        (
            "relationship_list_ops.usdc",
            include_bytes!("../fixtures/relationship_list_ops.usdc").as_slice(),
        ),
    ] {
        let mut io = MemoryAssetIo::new();
        let root = AssetPath::new(name).unwrap();
        io.insert(root.clone(), source);
        io.insert(AssetPath::new("weaker.usda").unwrap(), weaker.as_bytes());
        let report = Importer::default()
            .with_format(UsdImporter)
            .with_mode(ImportMode::Strict)
            .read_asset(&io, &root)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(report.diagnostics.is_empty());
        assert_eq!(report.scene.nodes.len(), 1);
        assert_eq!(
            placement_origins(&report.scene),
            [[1.0, 0.0, 0.0], [12.0, 0.0, 0.0], [23.0, 0.0, 0.0]],
            "{name}"
        );
    }
}

#[test]
fn empty_float_orientations_fall_back_to_quath_and_hidden_rows_do_not_draw() {
    let source = r#"#usda 1.0
def PointInstancer "Crowd" {
    rel prototypes = </Crowd/Triangle>
    int[] protoIndices = [0]
    point3f[] positions = [(0, 0, 0)]
    quatf[] orientationsf = []
    quath[] orientations = [(0.5, 0.5, 0.5, 0.5)]
    int64[] invisibleIds = []
    def Mesh "Triangle" { TRIANGLE }
}
"#;
    for source in [
        source.to_owned(),
        source.replace("quath[] orientations", "quatf[] orientations"),
    ] {
        let scene = strict(&source);
        let worlds = scene.compute_world_transforms();
        let first = scene.placements(&worlds).next().unwrap().transform;
        assert_eq!(first.transform_point3_f64([1.0, 2.0, 3.0]), [3.0, 1.0, 2.0]);
    }

    let masked = strict(&source.replace("invisibleIds = []", "invisibleIds = [0]"));
    assert!(placement_origins(&masked).is_empty());
    assert!(masked.mesh_instances.is_empty());

    let invalid = source
        .replace("invisibleIds = []", "invisibleIds = [0]")
        .replace("protoIndices = [0]", "protoIndices = [1]");
    let error = read(&invalid, ImportMode::Strict).unwrap_err();
    assert!(error.to_string().contains("protoIndices"), "{error}");
}

#[test]
fn empty_ids_use_row_ordinals_for_invisible_ids() {
    let scene = strict(
        r#"#usda 1.0
def PointInstancer "Crowd" {
    rel prototypes = </Crowd/Triangle>
    int[] protoIndices = [0, 0]
    point3f[] positions = [(1, 0, 0), (2, 0, 0)]
    int64[] ids = []
    int64[] invisibleIds = [0]
    def Mesh "Triangle" { TRIANGLE }
}
"#,
    );
    assert_eq!(placement_origins(&scene), [[2.0, 0.0, 0.0]]);
}

#[test]
fn no_inactive_id_edit_is_hidden_by_an_earlier_empty_opinion() {
    for edit in [
        "add inactiveIds = [4294967298]",
        "append inactiveIds = [4294967298]",
        "delete inactiveIds = [4294967298]",
        "reorder inactiveIds = [4294967298]",
    ] {
        let source = format!(
            r#"#usda 1.0
def PointInstancer "Crowd" (
    prepend inactiveIds = None
    {edit}
) {{
    rel prototypes = </Crowd/Triangle>
    int[] protoIndices = [0]
    point3f[] positions = [(0, 0, 0)]
    int64[] ids = [4294967298]
    def Mesh "Triangle" {{ TRIANGLE }}
}}
"#
        );
        let error = read(&source, ImportMode::Strict).unwrap_err();
        assert!(
            error.to_string().contains("inactiveIds list editing"),
            "{error}"
        );
        let report = read(&source, ImportMode::Lenient).unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "usd.point_instancer");
        assert!(
            report.diagnostics[0]
                .message
                .contains("inactiveIds list editing")
        );
        assert!(report.scene.meshes.is_empty());
        assert!(report.scene.mesh_instances.is_empty());
    }
}

#[test]
fn crate_and_text_apply_the_same_point_instancer_mask_policy() {
    let [lenient, strict] = [ImportMode::Lenient, ImportMode::Strict]
        .map(|mode| Importer::default().with_format(UsdImporter).with_mode(mode));
    let fixtures = [
        (
            "point_instancer_masks.usda",
            include_bytes!("../fixtures/point_instancer_masks.usda").as_slice(),
        ),
        (
            "point_instancer_masks.usdc",
            include_bytes!("../fixtures/point_instancer_masks.usdc").as_slice(),
        ),
    ];
    let reports = fixtures.map(|(name, bytes)| lenient.read_bytes(name, bytes).unwrap());
    for (name, bytes) in fixtures {
        let error = strict.read_bytes(name, bytes).unwrap_err();
        assert!(
            error.to_string().contains("inactiveIds list editing"),
            "{error}"
        );
    }
    let [text, crate_] = reports;
    assert_eq!(text.scene, crate_.scene);
    assert_eq!(text.diagnostics, crate_.diagnostics);
    assert_eq!(text.diagnostics.len(), 1);
    assert_eq!(text.diagnostics[0].code, "usd.point_instancer");
    text.scene.validate().unwrap();
    assert_eq!(text.scene.mesh_instances.len(), 2);
    assert_eq!(placement_origins(&text.scene), [[2.0, 0.0, 0.0]]);
}

#[test]
fn point_instancer_cannot_make_an_invisible_prototype_root_visible() {
    let scene = strict(
        r#"#usda 1.0
def PointInstancer "Crowd" {
    rel prototypes = </Crowd/HiddenRoot>
    int[] protoIndices = [0]
    point3f[] positions = [(0, 0, 0)]
    def Xform "HiddenRoot" {
        token visibility = "invisible"
        def Mesh "NoGeometryNeeded" { token visibility = "inherited" }
    }
}
"#,
    );
    assert!(scene.mesh_instances.is_empty());
    assert!(scene.meshes.is_empty());
}

#[test]
fn point_instancer_honors_visibility_on_untyped_prototype_prims() {
    let scene = strict(
        r#"#usda 1.0
def PointInstancer "Crowd" {
    rel prototypes = [</Crowd/HiddenRoot>, </Crowd/Group>]
    int[] protoIndices = [0, 1]
    point3f[] positions = [(10, 0, 0), (20, 0, 0)]
    def "HiddenRoot" {
        token visibility = "invisible"
        def Mesh "UnderHiddenRoot" {
            token visibility = "inherited"
            TRIANGLE
        }
    }
    def "Group" {
        def "HiddenBranch" {
            token visibility = "invisible"
            def Mesh "UnderHiddenBranch" { TRIANGLE }
        }
        def Mesh "Visible" { TRIANGLE }
    }
}
"#,
    );
    scene.validate().unwrap();
    assert_eq!(scene.meshes.len(), 1);
    assert_eq!(scene.meshes[0].name.as_deref(), Some("Visible"));
    assert_eq!(placement_origins(&scene), [[20.0, 0.0, 0.0]]);
}

#[test]
fn invisible_point_instancers_keep_batches_for_when_they_are_shown() {
    let mut scene = strict(
        r#"#usda 1.0
def Xform "Hidden" {
    token visibility = "invisible"
    def PointInstancer "Crowd" {
        token visibility = "inherited"
        double3 xformOp:translate = (2, 0, 0)
        uniform token[] xformOpOrder = ["xformOp:translate"]
        rel prototypes = </Hidden/Crowd/Prototype>
        int[] protoIndices = [0]
        point3f[] positions = [(3, 0, 0)]
        def Mesh "Prototype" { TRIANGLE }
    }
}
"#,
    );
    scene.validate().unwrap();
    assert_eq!(scene.nodes.len(), 2);
    assert_eq!(scene.nodes[1].name.as_deref(), Some("Crowd"));
    assert_eq!(
        scene.nodes[1]
            .transform
            .to_matrix()
            .transform_point3_f64([0.0; 3]),
        [2.0, 0.0, 0.0]
    );
    assert_eq!(scene.mesh_instances.len(), 1);
    assert_eq!(scene.nodes[1].mesh_instances.len(), 1);
    assert!(placement_origins(&scene).is_empty());
    scene.nodes[0].visible = true;
    assert_eq!(placement_origins(&scene), [[5.0, 0.0, 0.0]]);
}

#[test]
fn prototype_cycles_are_diagnosed_without_partial_batches() {
    let source = r#"#usda 1.0
def PointInstancer "A" {
    rel prototypes = [</A/Good>, </B>]
    int[] protoIndices = [0, 1]
    point3f[] positions = [(0, 0, 0), (1, 0, 0)]
    def Mesh "Good" { TRIANGLE }
}
def PointInstancer "B" {
    rel prototypes = </A>
    int[] protoIndices = [0]
    point3f[] positions = [(0, 0, 0)]
}
"#;
    let err = read(source, ImportMode::Strict).unwrap_err();
    assert!(err.to_string().contains("prototype cycle"), "{err}");
    let report = read(source, ImportMode::Lenient).unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|item| item.code == "usd.point_instancer_cycle")
    );
    assert!(placement_origins(&report.scene).is_empty());
}

#[test]
fn long_prototype_chains_use_the_configured_depth_limit() {
    let count = 48;
    let hosts: Vec<_> = (0..count)
        .map(|i| {
            let target = if i + 1 == count {
                format!("/I{i}/Last")
            } else {
                format!("/I{}", i + 1)
            };
            let mesh = if i + 1 == count {
                format!(r#"def Mesh "Last" {{ {TRIANGLE} }}"#)
            } else {
                String::new()
            };
            format!(
                r#"def PointInstancer "I{i}" {{
    rel prototypes = <{target}>
    int[] protoIndices = [0]
    point3f[] positions = [(0, 0, 0)]
    {mesh}
}}
"#
            )
        })
        .collect();
    let forward = format!("#usda 1.0\n{}", hosts.concat());
    let error = read(&forward, ImportMode::Strict).unwrap_err();
    assert!(
        error.to_string().contains("PointInstancer prototype prim"),
        "{error}"
    );
    let report = read(&forward, ImportMode::Lenient).unwrap();
    assert_eq!(report.diagnostics.len(), count - 1);
    assert_eq!(placement_origins(&report.scene), [[0.0; 3]]);

    let reversed = format!(
        "#usda 1.0\n{}",
        hosts.iter().rev().map(String::as_str).collect::<String>()
    );
    for source in [forward, reversed] {
        let error = Importer::default()
            .with_format(UsdImporter)
            .with_mode(ImportMode::Lenient)
            .with_limits(ImportLimits::default().with_max_depth(24))
            .read_bytes("chain.usda", source.as_bytes())
            .unwrap_err();
        assert!(
            matches!(
                error.kind(),
                ImportErrorKind::LimitExceeded {
                    resource: "OpenUSD prototype nesting depth",
                    maximum: 24,
                    ..
                }
            ),
            "{error}"
        );
    }
}

#[test]
fn unsupported_prototype_animation_drops_the_whole_instancer() {
    let source = r#"#usda 1.0
def PointInstancer "Crowd" {
    rel prototypes = [</Crowd/Good>, </Crowd/Bad>]
    int[] protoIndices = [0, 1]
    point3f[] positions = [(0, 0, 0), (1, 0, 0)]
    def Mesh "Good" { TRIANGLE }
    def Xform "Bad" {
        double3 xformOp:translate.timeSamples = {1: (0, 0, 0), 2: (1, 0, 0)}
        uniform token[] xformOpOrder = ["xformOp:translate"]
        def Mesh "Nested" { TRIANGLE }
    }
}
"#
    .replace("TRIANGLE", TRIANGLE);
    let error = read(&source, ImportMode::Strict).unwrap_err();
    assert!(error.to_string().contains("time-sampled"), "{error}");
    let report = read(&source, ImportMode::Lenient).unwrap();
    assert!(report.diagnostics.iter().any(|item| {
        item.code == "usd.point_instancer" && item.message.contains("time-sampled")
    }));
    assert!(placement_origins(&report.scene).is_empty());
    assert!(report.scene.meshes.is_empty());
}

#[test]
fn matches_openusd_half_rotation_and_keeps_non_trs_prototype_composition() {
    let scene = strict(
        r#"#usda 1.0
def PointInstancer "Crowd" {
    prepend rel prototypes = [</Crowd/Plain>, </Crowd/Rotated>]
    int[] protoIndices = [0, 1]
    point3f[] positions = [(0, 0, 0), (10, 0, 0)]
    quath[] orientations = [(0.70710678, 0, 0, 0.70710678), (1, 0, 0, 0)]
    float3[] scales = [(1, 1, 1), (2, 1, 1)]
    def Mesh "Plain" { TRIANGLE }
    def Mesh "Rotated" {
        float xformOp:rotateZ = 45
        uniform token[] xformOpOrder = ["xformOp:rotateZ"]
        TRIANGLE
    }
}
"#,
    );
    let worlds = scene.compute_world_transforms();
    let transforms: Vec<_> = scene.placements(&worlds).map(|p| p.transform).collect();
    assert_eq!(transforms.len(), 2);
    assert!(matches!(
        scene.mesh_instances[0].instance_transforms.as_deref(),
        Some([AuthoredTransform::Trs { .. }])
    ));
    assert!(matches!(
        scene.mesh_instances[1].instance_transforms.as_deref(),
        Some([AuthoredTransform::Matrix(_)])
    ));
    // Values from UsdGeom.PointInstancer.ComputeInstanceTransformsAtTime at Default.
    let expected = [
        [0.000213623046875, 0.999786376953125, 0.0],
        [11.414213562373096, 0.7071067811865475, 0.0],
    ];
    for (transform, expected) in transforms.into_iter().zip(expected) {
        let actual = transform.transform_point3_f64([1.0, 0.0, 0.0]);
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 2e-7),
            "{actual:?} != {expected:?}"
        );
    }
}

#[test]
fn projects_inherited_materials_for_internal_prototype_meshes() {
    let scene = strict(
        r#"#usda 1.0
def PointInstancer "Crowd" {
    rel prototypes = </Crowd/Group>
    int[] protoIndices = [0, 0]
    point3f[] positions = [(0, 0, 0), (1, 0, 0)]
    def Xform "Group" {
        rel material:binding = </Looks/Blue>
        def Mesh "Triangle" { TRIANGLE }
    }
}
def Scope "Looks" {
    def Material "Blue" {
        token outputs:surface.connect = </Looks/Blue/Surface.outputs:surface>
        def Shader "Surface" {
            uniform token info:id = "UsdPreviewSurface"
            color3f inputs:diffuseColor = (0, 0, 1)
            token outputs:surface
        }
    }
}
"#,
    );
    assert_eq!(scene.materials.len(), 1);
    let material = scene.meshes[0].primitives[0].material.unwrap();
    let pbr = scene[material].pbr_metallic_roughness.as_ref().unwrap();
    assert_eq!(pbr.base_color, [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(placement_origins(&scene).len(), 2);
}

#[test]
fn referenced_instancer_resolves_only_prototypes_in_its_projection_scope() {
    let root = br#"#usda 1.0
def Xform "Mount" (references = @library.usda@</Scene>) {}
"#;
    let library = r#"#usda 1.0
def Xform "Scene" {
    def PointInstancer "Crowd" {
        rel prototypes = <TARGET>
        int[] protoIndices = [0]
        point3f[] positions = [(2, 0, 0)]
        def Mesh "Local" { TRIANGLE }
    }
}
def Mesh "OtherRoot" { TRIANGLE }
"#;
    let primary = AssetPath::new("root.usda").unwrap();
    let read = |target, mode| {
        let mut files = MemoryAssetIo::new();
        files.insert(primary.clone(), root.as_slice());
        files.insert(
            AssetPath::new("library.usda").unwrap(),
            library
                .replace("TARGET", target)
                .replace("TRIANGLE", TRIANGLE)
                .into_bytes(),
        );
        Importer::default()
            .with_format(UsdImporter)
            .with_mode(mode)
            .read_asset(&files, &primary)
    };
    let report = read("/Scene/Crowd/Local", ImportMode::Strict).unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(placement_origins(&report.scene), [[2.0, 0.0, 0.0]]);
    let error = read("/OtherRoot", ImportMode::Strict).unwrap_err();
    assert!(error.to_string().contains("layer scope"), "{error}");
    let report = read("/OtherRoot", ImportMode::Lenient).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "usd.point_instancer");
    assert!(placement_origins(&report.scene).is_empty());
}

#[test]
fn cancelled_import_never_returns_a_batch() {
    let source = r#"#usda 1.0
def PointInstancer "Crowd" {
    rel prototypes = </Crowd/Triangle>
    int[] protoIndices = [0]
    point3f[] positions = [(0, 0, 0)]
    def Mesh "Triangle" { TRIANGLE }
}
"#
    .replace("TRIANGLE", TRIANGLE);
    let cancellation = CancellationToken::new();
    let token = cancellation.clone();
    let result = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
        .with_cancellation(cancellation)
        .with_progress(move |event| {
            if event.stage == "parse" {
                token.cancel();
            }
        })
        .read_bytes("cancelled.usda", source.as_bytes());
    let error = result.unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::Cancelled),
        "{error}"
    );
}

#[test]
fn batched_hierarchy_charges_expanded_transform_counts() {
    let count = 512;
    let indices = vec!["0"; count].join(", ");
    let positions = vec!["(0, 0, 0)"; count].join(", ");
    let leaves: String = (0..16)
        .map(|i| format!(r#"def Mesh "M{i}" {{ {TRIANGLE} }}"#))
        .collect();
    let source = format!(
        r#"#usda 1.0
def PointInstancer "Crowd" {{
    rel prototypes = </Crowd/Group>
    int[] protoIndices = [{indices}]
    point3f[] positions = [{positions}]
    def Xform "Group" {{ {leaves} }}
}}
"#
    );
    let importer = |max_total_bytes| {
        Importer::default()
            .with_format(UsdImporter)
            .with_mode(ImportMode::Strict)
            .with_limits(
                ImportLimits::default()
                    .with_max_total_bytes(max_total_bytes)
                    .with_max_nodes(18),
            )
    };
    let scene = importer(2_000_000)
        .read_bytes("budget.usda", source.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(scene.nodes.len(), 1);
    assert_eq!(placement_origins(&scene).len(), count * 16);
    let error = importer(350_000)
        .read_bytes("budget.usda", source.as_bytes())
        .unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::LimitExceeded { .. }),
        "{error}"
    );
}
