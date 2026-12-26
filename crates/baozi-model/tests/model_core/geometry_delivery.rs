use std::collections::{BTreeMap, BTreeSet};

use baozi_core::{AttributeDomain, Scene, TextureRole, TopologyKind};
use baozi_model::csg::CsgControl;
#[cfg(feature = "csg")]
use baozi_model::csg::CsgEngineKind;
use baozi_model::external::NoopAssetResolver;
#[cfg(feature = "csg")]
use baozi_model::lower::validate_f32_quantization_safety;
use baozi_model::math::dot;
use baozi_model::recipe::text::{TextError, parse_recipe_bzi};
use baozi_model::{CompileOptions, CompiledModel, ModelBudget};

fn compile(source: &str, check_precision: bool) -> Result<CompiledModel, TextError> {
    let budget = ModelBudget::default();
    parse_recipe_bzi(source, &budget, &Default::default(), &Default::default())?.compile(
        source,
        &budget,
        &CompileOptions::default().with_f32_export_precision_validation(check_precision),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn closed_euler_characteristic(scene: &Scene) -> isize {
    let mut vertices = BTreeSet::new();
    let mut edges = BTreeMap::<_, [u32; 2]>::new();
    let mut faces = 0;
    for mesh in &scene.meshes {
        for primitive in &mesh.primitives {
            assert_eq!(primitive.topology, TopologyKind::Triangles);
            for face in 0..primitive.face_count() {
                faces += 1;
                let triangle = primitive.triangle_corners(face).unwrap().map(|corner| {
                    let position = primitive.positions.get_f64(primitive.vertex_index(corner));
                    position.map(|value| if value == 0.0 { 0 } else { value.to_bits() })
                });
                vertices.extend(triangle);
                let [a, b, c] = triangle;
                for (a, b) in [(a, b), (b, c), (c, a)] {
                    assert_ne!(a, b);
                    edges.entry((a.min(b), a.max(b))).or_default()[usize::from(a > b)] += 1;
                }
            }
        }
    }
    assert!(edges.values().all(|&pair| pair == [1, 1]));
    vertices.len() as isize - edges.len() as isize + faces
}

#[cfg(feature = "csg")]
#[test]
fn robust_riveted_plinth_retains_coplanar_washer_provenance() {
    let source = r#"bzi 1
option up_axis = +Z
use "std/fasteners" as iso
material brass {}
material rivet_metal {}
material washer_metal {}
let octagon: profile = profile { outer: [
    [58mm, -63mm], [82mm, -39mm], [82mm, 39mm], [58mm, 63mm],
    [-58mm, 63mm], [-82mm, 39mm], [-82mm, -39mm], [-58mm, -63mm]
] }
plinth = extrude(octagon, 8mm, top_chamfer = 2.4mm) | translate(0, 0, 4mm) | paint(all, brass)

let r = 1.9mm
let h = 1.4mm
rivet = revolve {
    points_rz: [[0, 0], [r, 0], [r, h * 0.35], [r * 0.82, h * 0.76], [r * 0.46, h * 0.95], [0, h]],
    segments: 12
} | paint(all, rivet_metal)
f0 = rivet | rotate_x(90deg) | translate(-42mm, -62.7mm, 2.8mm)
f1 = rivet | rotate_x(90deg) | translate(-14mm, -62.7mm, 2.8mm)
f2 = rivet | rotate_x(90deg) | translate(14mm, -62.7mm, 2.8mm)
f3 = rivet | rotate_x(90deg) | translate(42mm, -62.7mm, 2.8mm)
b0 = rivet | rotate_x(-90deg) | translate(-42mm, 62.7mm, 2.8mm)
b1 = rivet | rotate_x(-90deg) | translate(-14mm, 62.7mm, 2.8mm)
b2 = rivet | rotate_x(-90deg) | translate(14mm, 62.7mm, 2.8mm)
b3 = rivet | rotate_x(-90deg) | translate(42mm, 62.7mm, 2.8mm)
l0 = rivet | rotate_y(90deg) | translate(81.7mm, -24mm, 2.8mm)
l1 = rivet | rotate_y(90deg) | translate(81.7mm, 0, 2.8mm)
l2 = rivet | rotate_y(90deg) | translate(81.7mm, 24mm, 2.8mm)
r0 = rivet | rotate_y(-90deg) | translate(-81.7mm, -24mm, 2.8mm)
r1 = rivet | rotate_y(-90deg) | translate(-81.7mm, 0, 2.8mm)
r2 = rivet | rotate_y(-90deg) | translate(-81.7mm, 24mm, 2.8mm)

washer = iso.washer(2.0) | paint(all, washer_metal)
w0 = washer | translate(-32mm, -57.8mm, 8mm)
w1 = washer | translate(32mm, -57.8mm, 8mm)
w2 = washer | translate(-32mm, 57.8mm, 8mm)
w3 = washer | translate(32mm, 57.8mm, 8mm)
front_back = union(union(union(plinth, union(f0, f1)), union(f2, f3)), union(union(b0, b1), union(b2, b3)))
sides = union(union(union(l0, l1), l2), union(union(r0, r1), r2))
solid = union(union(front_back, sides), union(union(w0, w1), union(w2, w3)))
node { source: solid }
"#;
    let budget = ModelBudget::default();
    let parsed = parse_recipe_bzi(source, &budget, &Default::default(), &Default::default())
        .expect("valid plinth recipe");
    let mut options = CompileOptions::default().with_f32_export_precision_validation(true);
    options.default_engine = CsgEngineKind::Robust;
    let model = parsed
        .compile(
            source,
            &budget,
            &options,
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap();
    assert_eq!(closed_euler_characteristic(&model.scene), 2);
    let [mesh] = model.scene.meshes.as_slice() else {
        panic!("expected one joined plinth mesh");
    };
    let materials: BTreeSet<_> = mesh
        .primitives
        .iter()
        .map(|primitive| {
            model.scene[primitive.material.unwrap()]
                .name
                .as_deref()
                .unwrap()
        })
        .collect();
    assert_eq!(
        materials,
        BTreeSet::from(["brass", "rivet_metal", "washer_metal"])
    );
}

#[test]
fn resampled_star_to_heptagon_has_watertight_caps() {
    let source = r#"bzi 1
option up_axis = +Y
body = loft {resample_segments: SAMPLES, sections: [
    {profile: {outer: [[23mm, 0mm], [8.6602540378mm, 5mm], [11.5mm, 19.918584287mm], [0mm, 10mm], [-11.5mm, 19.918584287mm], [-8.6602540378mm, 5mm], [-23mm, 0mm], [-8.6602540378mm, -5mm], [-11.5mm, -19.918584287mm], [0mm, -10mm], [11.5mm, -19.918584287mm], [8.6602540378mm, -5mm]]}},
    {profile: {outer: [[16mm, 0mm], [9.9758368297mm, 12.5093037195mm], [-3.5603349433mm, 15.5988465949mm], [-14.4155018864mm, 6.9421398259mm], [-14.4155018864mm, -6.9421398259mm], [-3.5603349433mm, -15.5988465949mm], [9.9758368297mm, -12.5093037195mm]]}, transform: {translate: [6mm, 22mm, -4mm], rotate_deg: [9deg, 41deg, -8deg]}}
]}
root {source: body}
"#;
    for samples in 12..=30 {
        let model = compile(&source.replace("SAMPLES", &samples.to_string()), true)
            .unwrap_or_else(|error| panic!("{samples} samples: {error}"));
        assert_eq!(closed_euler_characteristic(&model.scene), 2);
    }
}

#[test]
fn resampled_translated_triangle_has_watertight_caps() {
    let source = r#"bzi 1
option up_axis = +Y
let triangle: profile = profile {outer: [[-11mm, 1mm], [19mm, -9mm], [2mm, 21mm]]}
body = loft {resample_segments: SAMPLES, sections: [
    {profile: triangle},
    {profile: triangle, transform: {translate: [3mm, 30mm, 1mm]}}
]}
root {source: body}
"#;
    for samples in 3..=32 {
        let model = compile(&source.replace("SAMPLES", &samples.to_string()), true)
            .unwrap_or_else(|error| panic!("{samples} samples: {error}"));
        assert_eq!(closed_euler_characteristic(&model.scene), 2);
    }
}

#[cfg(feature = "csg")]
#[test]
fn oblique_cylinder_seam_bevel_heals_for_f32_delivery() {
    let source = r#"bzi 1
option up_axis = +Y
stock = chamfered_box(60mm, 30mm, 42mm, 3mm)
rib = box(44mm, 8mm, 5mm) | rotate_y(11deg) | translate(5mm, 17.75mm, 14mm)
joined = union(stock, rib)
tool = cylinder(15.7mm, 95mm, 48) | rotate_z(37deg) | rotate_x(17deg) | translate(11.05mm, 0.4mm, 11.3mm)
clipped = intersect(joined, tool)
cut = bevel_edges {source: clipped, selector: on_seam("stock", "tool"), width: 0.04mm, assertion: non_empty}
root {source: cut}
"#;
    let original = compile(source, false).unwrap().scene;
    assert!(validate_f32_quantization_safety(&original).is_err());
    let healed = compile(source, true).unwrap().scene;
    validate_f32_quantization_safety(&healed).unwrap();
    assert_eq!(closed_euler_characteristic(&original), 2);
    assert_eq!(closed_euler_characteristic(&healed), 2);
}

#[test]
fn gross_bevel_collapse_points_to_the_authored_definition() {
    let source = r#"bzi 1
blank = box(0.015mm, 2mm, 2mm)
far = blank | translate(500m, 0m, 0m)
housing = bevel_edges(far, convex, 0.003mm)
root {source: housing, name: chassis}
"#;
    compile(source, false).unwrap();
    let error = compile(source, true).unwrap_err().to_string();
    assert!(error.contains("precision collapse"), "{error}");
    assert!(
        error.contains("triangle vertices [[") && error.contains("]] m"),
        "{error}"
    );
    assert!(
        [
            "collapsed edge",
            "degenerate triangle",
            "flipped winding",
            "vertices weld"
        ]
        .iter()
        .any(|reason| error.contains(reason)),
        "{error}"
    );
    assert!(error.contains("node: chassis"), "{error}");
    assert!(error.starts_with("5:"), "{error}");
}

#[test]
fn procedural_normal_maps_have_handed_corner_tangents() {
    for generator in [
        r#"{kind: "diamond_knurl", cells_u: 4, cells_v: 4, depth_bp: 500}"#,
        r#"{kind: "perlin_fbm", scale: 4, octaves: 2, persistence_bp: 500, seed: 1}"#,
        r#"{kind: "worley", cells: 4, jitter_bp: 500, seed: 2}"#,
    ] {
        let source = format!(
            r#"bzi 1
texture bump = normal_map {{width: 8, height: 8, height_source: {generator}}}
material grip {{normal_texture: {{texture: bump}}}}
body = box(30mm, 20mm, 40mm)
root {{source: body, material: grip}}
"#
        );
        let model = compile(&source, true).unwrap();
        for primitive in &model.scene.meshes[0].primitives {
            assert!(
                model.scene[primitive.material.unwrap()]
                    .binding(TextureRole::Normal)
                    .is_some()
            );
            let tangents = primitive.tangents.as_ref().unwrap();
            assert_eq!(tangents.domain, AttributeDomain::Corner);
            assert_eq!(tangents.values.len(), primitive.corner_count());
            let normals = primitive.normals.as_ref().unwrap();
            assert_eq!(normals.values.len(), primitive.corner_count());
            for (&[x, y, z, sign], &normal_raw) in tangents.values.iter().zip(normals.values.iter())
            {
                let tangent = [x, y, z].map(f64::from);
                let normal = normal_raw.map(f64::from);
                assert!((dot(tangent, tangent) - 1.0).abs() < 1e-6);
                assert!(dot(tangent, normal).abs() < 1e-6);
                assert_eq!(sign.abs(), 1.0);
            }
        }
    }
}

#[test]
fn shared_spheres_keep_sixty_distinct_placements() {
    let source = r#"bzi 1
param pitch: length = 16.1mm [15mm..35mm]
shared_ball = sphere(8mm, 32, 20)
for z in 0..6 {
    for x in 0..10 {
        root {source: shared_ball, name: "ball_{x}_{z}", translate: [x * pitch, 9mm, z * pitch]}
    }
}
"#;
    let scene = compile(source, true).unwrap().scene;
    assert_eq!(scene.meshes.len(), 1);
    assert_eq!(scene.mesh_instances.len(), 60);
    let worlds = scene.compute_world_transforms();
    let nodes = scene
        .placements(&worlds)
        .map(|placement| {
            assert_eq!(placement.mesh.0, 0);
            placement.node
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(nodes.len(), 60);
}

#[test]
fn material_overrides_reuse_only_the_matching_mesh() {
    let source = r#"bzi 1
material red {base_color: [1, 0, 0, 1]}
body = sphere(8mm, 16, 12)
root {source: body, name: plain}
root {source: body, name: red_a, material: red, translate: [20mm, 0mm, 0mm]}
root {source: body, name: red_b, material: red, translate: [40mm, 0mm, 0mm]}
"#;
    let scene = compile(source, true).unwrap().scene;
    assert_eq!(scene.meshes.len(), 2);
    let instances = &scene.mesh_instances;
    assert_eq!(instances.len(), 3);
    assert_eq!(instances[1].mesh, instances[2].mesh);
    assert_ne!(instances[0].mesh, instances[1].mesh);
    assert_ne!(instances[1].node, instances[2].node);
    let material = scene[instances[1].mesh].primitives[0].material.unwrap();
    assert_eq!(scene[material].name.as_deref(), Some("red"));
}

#[cfg(feature = "csg")]
#[test]
fn translated_boolean_placements_share_the_compiled_mesh() {
    let source = r#"bzi 1
stock = box(30mm, 20mm, 40mm)
tool = box(18mm, 22mm, 25mm) | translate(10mm, 0mm, 0mm)
part = difference(stock, tool)
root {source: part, name: left, translate: [61.3mm, 0mm, 0mm]}
root {source: part, name: right, translate: [87.1mm, 0mm, 0mm]}
"#;
    let scene = compile(source, true).unwrap().scene;
    assert_eq!(scene.meshes.len(), 1);
    assert_eq!(scene.mesh_instances.len(), 2);
    assert_ne!(scene.mesh_instances[0].node, scene.mesh_instances[1].node);
}
