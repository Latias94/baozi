use baozi_core::{
    AttributeDomain, ColorInterpretation, MetadataValue, Primitive, Scene, TexcoordValues,
    TopologyKind,
};
use baozi_format_usd::UsdImporter;
use baozi_import::{
    CancellationToken, CustomPropertiesOptions, ImportErrorKind, ImportLimits, ImportMode, Importer,
};
use glam::Vec3;

fn importer(mode: ImportMode) -> Importer {
    Importer::default().with_format(UsdImporter).with_mode(mode)
}

fn strict(source: &str) -> Scene {
    let report = importer(ImportMode::Strict)
        .read_bytes("implicit.usda", source.as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    report.scene.validate().unwrap();
    report.scene
}

fn close(actual: Vec3, expected: Vec3) {
    assert!(actual.abs_diff_eq(expected, 1e-6), "{actual} != {expected}");
}

fn bounds(primitive: &Primitive, min: [f32; 3], max: [f32; 3]) {
    let points = primitive.positions.as_f32().unwrap();
    let points = points.iter().copied().map(Vec3::from_array);
    close(
        points.clone().fold(Vec3::splat(f32::INFINITY), Vec3::min),
        min.into(),
    );
    close(
        points.fold(Vec3::splat(f32::NEG_INFINITY), Vec3::max),
        max.into(),
    );
}

fn vertex_normals(primitive: &Primitive) -> &[[f32; 3]] {
    let normals = primitive.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Vertex);
    &normals.values
}

fn vertex_uvs(primitive: &Primitive) -> &[[f32; 2]] {
    let [channel] = primitive.texcoords.as_slice() else {
        panic!("expected one UV channel");
    };
    assert_eq!(channel.domain, AttributeDomain::Vertex);
    assert_eq!(channel.name.as_deref(), Some("st"));
    let TexcoordValues::Vec2(values) = &channel.values else {
        panic!("expected two UV components");
    };
    values
}

fn triangles(primitive: &Primitive) -> &[[u32; 3]] {
    let (triangles, remainder) = primitive.indices.as_ref().unwrap().as_chunks::<3>();
    assert!(remainder.is_empty());
    triangles
}

#[test]
fn instanced_dimensions_use_the_static_geometry_loss_policy() {
    let source = r#"#usda 1.0
def PointInstancer "Cloud" {
    rel prototypes = </Cloud/Box>
    int[] protoIndices = [0]
    point3f[] positions = [(0, 0, 0)]
    def Cube "Box" {
        double size.timeSamples = { 1: 4, 2: 8 }
    }
}
"#;
    let importer = Importer::default().with_format(UsdImporter);
    let report = importer
        .read_bytes("instances.usda", source.as_bytes())
        .unwrap();
    assert_eq!(report.diagnostics[0].code, "usd.mesh_time_samples");
    assert_eq!(report.scene.mesh_instances.len(), 1);
    assert!(
        report.scene.meshes[0].primitives[0]
            .positions
            .as_f32()
            .unwrap()
            .iter()
            .all(|p| p.iter().all(|v| v.abs() == 2.0))
    );
    let error = importer
        .with_mode(ImportMode::Strict)
        .read_bytes("instances.usda", source.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("time-sampled size"));
}

fn assert_winding(primitive: &Primitive, sign: f32) {
    let positions = primitive.positions.as_f32().unwrap();
    let normals = vertex_normals(primitive);
    for triangle in triangles(primitive) {
        let point = |i: u32| Vec3::from_array(positions[i as usize]);
        let [a, b, c] = [point(triangle[0]), point(triangle[1]), point(triangle[2])];
        let cross = (b - a).cross(c - a);
        for &index in triangle {
            let normal = Vec3::from_array(normals[index as usize]);
            assert!((normal.length() - 1.0).abs() < 1e-6, "{normal}");
            assert!(
                sign * cross.dot(normal) > 0.0,
                "{triangle:?}: {cross}, {normal}"
            );
        }
    }
}

#[test]
fn tessellates_all_seven_primitives_with_openusd_schema_defaults() {
    let scene = strict(
        r#"#usda 1.0
def Cube "Box" {}
def Sphere "Ball" {}
def Cylinder "Tube" {}
def Cylinder_1 "Frustum" {}
def Cone "Tip" {}
def Capsule "Pill" {}
def Capsule_1 "Taper" {}
"#,
    );
    assert_eq!(scene.mesh_instances.len(), 7);
    assert_eq!(scene.meshes.len(), 7);
    for (mesh, (name, radial_extent)) in scene.meshes.iter().zip([
        ("Box", 1.0),
        ("Ball", 1.0),
        ("Tube", 1.0),
        ("Frustum", 1.0),
        ("Tip", 1.0),
        ("Pill", 0.5),
        ("Taper", 0.5),
    ]) {
        assert_eq!(mesh.name.as_deref(), Some(name));
        let [primitive] = mesh.primitives.as_slice() else {
            panic!("expected one drawable primitive for {name}");
        };
        assert_eq!(primitive.topology, TopologyKind::Triangles);
        bounds(
            primitive,
            [-radial_extent, -radial_extent, -1.0],
            [radial_extent, radial_extent, 1.0],
        );
        assert_winding(primitive, 1.0);
        assert!(
            vertex_uvs(primitive)
                .iter()
                .flatten()
                .all(|v| (0.0..=1.0).contains(v))
        );
    }

    let cube = &scene.meshes[0].primitives[0];
    assert_eq!(cube.positions.len(), 24);
    assert_eq!(cube.corner_count(), 36);
    let (face_uvs, extra_uvs) = vertex_uvs(cube).as_chunks::<4>();
    let (face_normals, extra_normals) = vertex_normals(cube).as_chunks::<4>();
    assert!(extra_uvs.is_empty() && extra_normals.is_empty());
    for (uvs, normals) in face_uvs.iter().zip(face_normals) {
        for uv in [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]] {
            assert!(uvs.contains(&uv));
        }
        assert_eq!(*normals, [normals[0]; 4]);
    }
}

#[test]
fn cylinder_axes_winding_and_cap_seams_preserve_normals_and_uvs() {
    let scene = strict(
        r#"#usda 1.0
def Cylinder_1 "Right" {
    double height = 4
    double radiusTop = 2
    double radiusBottom = 1
    uniform token axis = "X"
}
def Cylinder_1 "Left" {
    double height = 4
    double radiusTop = 2
    double radiusBottom = 1
    uniform token axis = "X"
    uniform token orientation = "leftHanded"
}
def Cone "ConeY" {
    double height = 6
    uniform token axis = "Y"
}
"#,
    );
    let right = &scene.meshes[0].primitives[0];
    let left = &scene.meshes[1].primitives[0];
    let cone = &scene.meshes[2].primitives[0];
    bounds(right, [-2.0; 3], [2.0; 3]);
    bounds(cone, [-1.0, -3.0, -1.0], [1.0, 3.0, 1.0]);
    assert_winding(right, 1.0);
    assert_winding(left, -1.0);
    assert_winding(cone, 1.0);
    assert_eq!(right.positions, left.positions);
    assert_eq!(right.normals, left.normals);
    for (&[a, b, c], &left) in triangles(right).iter().zip(triangles(left)) {
        assert_eq!(left, [a, c, b]);
    }

    let points = right.positions.as_f32().unwrap();
    let normals = vertex_normals(right);
    let uvs = vertex_uvs(right);
    let cap_target = [2.0, 2.0, 0.0];
    let rim = points
        .iter()
        .enumerate()
        .filter(|&(_, point)| point == &cap_target);
    let mut side_uvs = Vec::new();
    let mut cap = 0;
    for (index, _) in rim {
        if normals[index] == [1.0, 0.0, 0.0] {
            cap += 1;
            assert_ne!(uvs[index], [0.5, 0.5]);
        } else {
            close(
                normals[index].into(),
                Vec3::new(-0.25, 1.0, 0.0).normalize(),
            );
            side_uvs.push(uvs[index]);
        }
    }
    assert_eq!(cap, 1);
    assert_eq!(side_uvs, [[0.0, 1.0], [1.0, 1.0]]);
    assert!(cone.positions.as_f32().unwrap().contains(&[0.0, 3.0, 0.0]));
}

#[test]
fn unequal_capsule_radii_match_openusds_tangent_collar_and_spherical_caps() {
    let scene = strict(
        r#"#usda 1.0
def Capsule_1 "Taper" {
    double height = 2
    double radiusBottom = 1.5
    double radiusTop = 0.5
}
"#,
    );
    let primitive = &scene.meshes[0].primitives[0];
    assert_winding(primitive, 1.0);
    let points = primitive.positions.as_f32().unwrap();
    let normals = vertex_normals(primitive);
    let uvs = vertex_uvs(primitive);
    // Both collar rings retain the authored radii and share the frustum's normal.
    for target in [Vec3::new(1.5, 0.0, -1.0), Vec3::new(0.5, 0.0, 1.0)] {
        let rows: Vec<_> = points
            .iter()
            .zip(normals)
            .zip(uvs)
            .filter(|&((&p, _), _)| Vec3::from_array(p).abs_diff_eq(target, 1e-6))
            .collect();
        assert_eq!(rows.len(), 2);
        for &((_, &normal), _) in &rows {
            close(normal.into(), Vec3::new(1.0, 0.0, 0.5).normalize());
        }
        assert_eq!(rows[0].1[0], 0.0);
        assert_eq!(rows[1].1[0], 1.0);
        assert_eq!(rows[0].1[1], rows[1].1[1]);
    }
    // The slope is 1/2, so collar-to-center distances follow from a right triangle.
    let bottom = -1.75 - 1.5 * 1.25f32.sqrt();
    let top = 0.75 + 0.5 * 1.25f32.sqrt();
    assert!(
        points
            .iter()
            .any(|point| Vec3::from_array(*point).abs_diff_eq(Vec3::new(0.0, 0.0, bottom), 1e-6))
    );
    assert!(
        points
            .iter()
            .any(|point| Vec3::from_array(*point).abs_diff_eq(Vec3::new(0.0, 0.0, top), 1e-6))
    );
}

#[test]
fn handles_collapsed_rings_and_rejects_unrepresentable_dimensions() {
    let scene = strict(
        r#"#usda 1.0
def Cylinder_1 "Pointed" { double radiusTop = 0 }
def Capsule "Ball" { double height = 0 }
"#,
    );
    let pointed = &scene.meshes[0].primitives[0];
    bounds(pointed, [-1.0; 3], [1.0; 3]);
    assert_winding(pointed, 1.0);
    let ball = &scene.meshes[1].primitives[0];
    bounds(ball, [-0.5; 3], [0.5; 3]);
    assert_winding(ball, 1.0);

    for (declaration, property) in [
        (r#"def Sphere "Bad" { double radius = nan }"#, "radius"),
        (r#"def Cube "Bad" { double size = -1 }"#, "size"),
        (
            r#"def Capsule_1 "Bad" {
                double height = 0.001
                double radiusBottom = 1e30
            }"#,
            "capsule extent",
        ),
    ] {
        let source = format!("#usda 1.0\n{declaration}\n");
        let error = importer(ImportMode::Strict)
            .read_bytes("dimensions.usda", source.as_bytes())
            .unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
        assert!(error.to_string().contains(property), "{error}");
    }
}

#[test]
fn applies_display_attributes_and_preserves_mesh_stage_integration() {
    let report = importer(ImportMode::Strict)
        .with_option(CustomPropertiesOptions::CaptureAll)
        .read_bytes(
            "appearance.usda",
            br#"#usda 1.0
def Material "Inherited" {
    token outputs:surface.connect = </Inherited/Preview.outputs:surface>
    def Shader "Preview" {
        uniform token info:id = "UsdPreviewSurface"
        token outputs:surface
    }
}
def Material "Direct" {
    token outputs:surface.connect = </Direct/Preview.outputs:surface>
    def Shader "Preview" {
        uniform token info:id = "UsdPreviewSurface"
        token outputs:surface
    }
}
def Xform "World" {
    rel material:binding = </Inherited>
    def Cube "Painted" {
        custom double size = 4
        custom string studio:asset = "prop"
        uniform bool doubleSided = true
        color3f[] primvars:displayColor = [(1, 0.5, 0.25), (0.25, 0.5, 1)] (
            colorSpace = "srgb"
        )
        int[] primvars:displayColor:indices = [1]
        float[] primvars:displayOpacity = [0.5]
        double3 xformOp:translate = (1, 2, 3)
        uniform token[] xformOpOrder = ["xformOp:translate"]
    }
    def Sphere "Local" {
        rel material:binding = </Direct>
        float[] primvars:displayOpacity = [0.25]
    }
    def Xform "Hidden" {
        token visibility = "invisible"
        def Cone "HiddenCone" {}
    }
}
"#,
        )
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    let scene = report.scene;
    scene.validate().unwrap();
    assert_eq!(scene.meshes.len(), 3);
    let hidden = scene.mesh_instances[2].node;
    assert_eq!(scene[hidden].name.as_deref(), Some("HiddenCone"));
    assert!(!scene.is_node_visible(hidden));
    let cube = &scene.meshes[0];
    let primitive = &cube.primitives[0];
    bounds(primitive, [-2.0; 3], [2.0; 3]);
    let [color] = primitive.colors.as_slice() else {
        panic!("expected combined display RGBA");
    };
    assert_eq!(color.name.as_deref(), Some("displayColor"));
    assert_eq!(color.color_space, ColorInterpretation::SrgbColor);
    assert_eq!(color.domain, AttributeDomain::Vertex);
    assert_eq!(color.values, [[0.25, 0.5, 1.0, 0.5]; 24]);
    let material = &scene[primitive.material.unwrap()];
    assert_eq!(material.name.as_deref(), Some("Inherited"));
    assert!(material.double_sided);
    let local = &scene.meshes[1].primitives[0];
    assert_eq!(
        scene[local.material.unwrap()].name.as_deref(),
        Some("Direct")
    );
    assert!(
        local.colors[0]
            .values
            .iter()
            .all(|&color| color == [1.0, 1.0, 1.0, 0.25])
    );

    let MetadataValue::Map(metadata) = &cube.metadata["usd.custom"] else {
        panic!("expected captured custom properties");
    };
    assert_eq!(metadata.len(), 1);
    assert_eq!(
        metadata["studio:asset"],
        MetadataValue::String("prop".into())
    );
    let worlds = scene.compute_world_transforms();
    let first = scene.placements(&worlds).next().unwrap();
    assert_eq!(
        first.transform.transform_point3_f64([0.0; 3]),
        [1.0, 2.0, 3.0]
    );
}

#[test]
fn inherits_display_components_independently_past_declarations_and_value_blocks() {
    let scene = strict(
        r#"#usda 1.0
def Xform "Tinted" {
    color3f[] primvars:displayColor = [(1, 0, 0), (0.25, 0.5, 1)] (
        interpolation = "constant"
        colorSpace = "srgb"
    )
    int[] primvars:displayColor:indices = [1]
    float[] primvars:displayOpacity = [0.5]
    def Cube "Inherited" {
        uniform token[] xformOpOrder = ["!resetXformStack!"]
        color3f[] primvars:displayColor (interpolation = "vertex")
    }
    def Sphere "LocalOpacity" {
        float[] primvars:displayOpacity = [0.25]
    }
    def Mesh "LocalVertexColor" {
        uniform token subdivisionScheme = "none"
        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
        color3f[] primvars:displayColor = [(1, 0, 0), (0, 1, 0), (0, 0, 1)] (
            interpolation = "vertex"
        )
    }
    def Mesh "LocalColorBlock" {
        uniform token subdivisionScheme = "none"
        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
        color3f[] primvars:displayColor = None
    }
    def Xform "AncestorBlocks" {
        color3f[] primvars:displayColor = None (interpolation = "vertex")
        float[] primvars:displayOpacity = None
        def Cone "InheritedPastBlocks" {}
        def Sphere "RepeatedColorBlock" {
            color3f[] primvars:displayColor = None
        }
    }
    def Xform "NonConstant" {
        color3f[] primvars:displayColor = [(0, 1, 0)] (interpolation = "vertex")
        def Cube "OpacityOnly" {}
    }
}
"#,
    );
    scene.validate().unwrap();
    let colors = |name| {
        &scene
            .meshes
            .iter()
            .find(|mesh| mesh.name.as_deref() == Some(name))
            .unwrap()
            .primitives[0]
            .colors
    };
    for (name, rgba, color_space) in [
        (
            "Inherited",
            [0.25, 0.5, 1.0, 0.5],
            ColorInterpretation::SrgbColor,
        ),
        (
            "LocalOpacity",
            [0.25, 0.5, 1.0, 0.25],
            ColorInterpretation::SrgbColor,
        ),
        (
            "InheritedPastBlocks",
            [0.25, 0.5, 1.0, 0.5],
            ColorInterpretation::SrgbColor,
        ),
        (
            "LocalColorBlock",
            [0.25, 0.5, 1.0, 0.5],
            ColorInterpretation::SrgbColor,
        ),
        (
            "RepeatedColorBlock",
            [0.25, 0.5, 1.0, 0.5],
            ColorInterpretation::SrgbColor,
        ),
        (
            "OpacityOnly",
            [1.0, 1.0, 1.0, 0.5],
            ColorInterpretation::LinearColor,
        ),
    ] {
        let [channel] = colors(name).as_slice() else {
            panic!("{name}: expected a display color channel");
        };
        assert_eq!(channel.domain, AttributeDomain::Vertex, "{name}");
        assert_eq!(channel.color_space, color_space, "{name}");
        assert!(channel.values.iter().all(|&value| value == rgba), "{name}");
    }
    assert_eq!(
        colors("LocalVertexColor")[0].values,
        [
            [1.0, 0.0, 0.0, 0.5],
            [0.0, 1.0, 0.0, 0.5],
            [0.0, 0.0, 1.0, 0.5]
        ]
    );
}

#[test]
fn shares_implicit_prototype_geometry_across_instancers_and_ordinary_placement() {
    let scene = strict(
        r#"#usda 1.0
def Cube "Prototype" {
    double3 xformOp:translate = (0, 2, 0)
    uniform token[] xformOpOrder = ["xformOp:translate"]
}
def PointInstancer "First" {
    rel prototypes = [</Prototype>, <Nested>]
    int[] protoIndices = [0, 1]
    point3f[] positions = [(10, 0, 0), (20, 0, 0)]
    def Cone "Nested" {
        double height = 4
        uniform token axis = "Y"
        double3 xformOp:translate = (0, 0, 3)
        double xformOp:translateY.timeSamples = {0: 10, 24: 30}
        uniform token[] xformOpOrder = ["xformOp:translateY", "xformOp:missing", "!resetXformStack!", "xformOp:translate"]
    }
}
def PointInstancer "Second" {
    rel prototypes = [</Prototype>, </First/Nested>]
    int[] protoIndices = [0, 1]
    point3f[] positions = [(30, 0, 0), (40, 0, 0)]
}
"#,
    );
    assert_eq!(scene.meshes.len(), 2);
    assert_eq!(scene.mesh_instances.len(), 5);
    assert!(
        !scene
            .nodes
            .iter()
            .any(|node| node.name.as_deref() == Some("Nested"))
    );
    let worlds = scene.compute_world_transforms();
    let mut placements: Vec<_> = scene
        .placements(&worlds)
        .map(|placement| {
            let mesh = &scene[placement.mesh];
            let name = mesh.name.as_deref().unwrap();
            let origin = placement.transform.transform_point3_f64([0.0; 3]);
            (origin, name)
        })
        .collect();
    placements.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    assert_eq!(
        placements,
        [
            ([0.0, 2.0, 0.0], "Prototype"),
            ([10.0, 2.0, 0.0], "Prototype"),
            ([20.0, 0.0, 3.0], "Nested"),
            ([30.0, 2.0, 0.0], "Prototype"),
            ([40.0, 0.0, 3.0], "Nested"),
        ]
    );
}

#[test]
fn animated_dimensions_recover_to_the_default_or_earliest_sample() {
    let source = br#"#usda 1.0
def Cylinder_1 "Animated" {
    double height = 6
    double height.timeSamples = { 1: 12, 2: 14 }
    double radiusTop.timeSamples = { 10: 4, 2: 2 }
    double radiusBottom.timeSamples = {}
}
"#;
    let error = importer(ImportMode::Strict)
        .read_bytes("animated.usda", source)
        .unwrap_err();
    assert!(error.to_string().contains("time-sampled height"), "{error}");
    let report = importer(ImportMode::Lenient)
        .read_bytes("animated.usda", source)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 2);
    assert!(
        report
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code == "usd.mesh_time_samples")
    );
    bounds(
        &report.scene.meshes[0].primitives[0],
        [-2.0, -2.0, -3.0],
        [2.0, 2.0, 3.0],
    );
}

#[test]
fn tessellation_shares_cumulative_geometry_and_byte_limits() {
    let cubes = b"#usda 1.0\ndef Cube \"First\" {}\ndef Cube \"Second\" {}\n";
    for (resource, exact, limits) in [
        (
            "vertices",
            48,
            ImportLimits::default().with_max_vertices(47),
        ),
        ("indices", 72, ImportLimits::default().with_max_indices(71)),
    ] {
        let error = importer(ImportMode::Strict)
            .with_limits(limits)
            .read_bytes("cubes.usda", cubes)
            .unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource: name, actual, .. } if *name == resource && *actual == exact),
            "{error}"
        );
    }
    importer(ImportMode::Strict)
        .with_limits(
            ImportLimits::default()
                .with_max_vertices(48)
                .with_max_indices(72),
        )
        .read_bytes("cubes.usda", cubes)
        .unwrap();

    let importer = importer(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_total_bytes(45_000));
    importer
        .read_bytes("sphere.usda", b"#usda 1.0\ndef Sphere \"First\" {}\n")
        .unwrap();
    let error = importer
        .read_bytes(
            "spheres.usda",
            b"#usda 1.0\ndef Sphere \"First\" {}\ndef Sphere \"Second\" {}\n",
        )
        .unwrap_err();
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "OpenUSD decoded bytes",
                ..
            }
        ),
        "{error}"
    );
}

#[test]
fn cancelled_import_does_not_return_generated_meshes() {
    let cancellation = CancellationToken::new();
    let token = cancellation.clone();
    let error = importer(ImportMode::Strict)
        .with_cancellation(cancellation)
        .with_progress(move |event| {
            if event.stage == "parse" {
                token.cancel();
            }
        })
        .read_bytes("cancelled.usda", b"#usda 1.0\ndef Sphere \"Ball\" {}\n")
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
}
