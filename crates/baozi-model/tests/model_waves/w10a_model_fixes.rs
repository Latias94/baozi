use baozi_core::{LogicalMesh, Node, Primitive, Scene, TopologyKind};
use baozi_model::csg::CsgControl;
use baozi_model::external::{MemoryAssetResolver, NoopAssetResolver};
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{
    NullResolver, ParsedBziRecipe, SourceResolver, TextCheckReport, TextDiagnosticSeverity,
    TextError, TextParseBudget, TextPosition, check_recipe_bzi, format_source_bzi,
    parse_recipe_bzi, parse_recipe_bzi_with_control,
};
use baozi_model::{CompileOptions, CompiledModel, ModelBudget, ModelError};

fn check(source: &str, resolver: &dyn SourceResolver) -> TextCheckReport {
    check_recipe_bzi(
        source,
        &Default::default(),
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
        CsgControl::default(),
        resolver,
    )
}

fn assert_clean(source: &str) {
    let report = check(source, &NullResolver);
    assert!(report.lowered_digest.is_some(), "{:?}", report.diagnostics);
    assert_eq!(report.dropped_diagnostics, 0);
    assert!(
        report
            .diagnostics
            .iter()
            .all(|item| item.severity < TextDiagnosticSeverity::Warning),
        "{:?}",
        report.diagnostics
    );
}

fn parse(source: &str) -> ParsedBziRecipe {
    try_parse(source).unwrap()
}

fn try_parse(source: &str) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
}

fn compile(source: &str) -> CompiledModel {
    parse(source)
        .compile(
            source,
            &ModelBudget::default(),
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap()
}

const MATERIALS: &str = r#"bzi 1
material steel { density: 7850kg/m3, static_friction: 0.5, dynamic_friction: 0.4 }
material silicone { density: 1200kg/m3, static_friction: 1.1, dynamic_friction: 0.9 }
blank = box(20mm, 20mm, 10mm)
"#;

fn assert_contact(scene: &Scene, node: baozi_core::NodeId, material: &str, physics: [f64; 3]) {
    assert!(!scene[node].mesh_instances.is_empty());
    for &instance in &scene[node].mesh_instances {
        let mesh = &scene[scene[instance].mesh];
        assert!(!mesh.primitives.is_empty());
        for primitive in &mesh.primitives {
            let material_id = primitive.material.unwrap();
            assert_eq!(scene[material_id].name.as_deref(), Some(material));
            let actual = scene[material_id].physics.unwrap();
            assert_eq!(
                [
                    actual.density_kg_m3,
                    actual.static_friction,
                    actual.dynamic_friction
                ],
                physics.map(Some)
            );
        }
    }
}

#[test]
fn child_links_keep_explicit_or_painted_material_and_physics() {
    for (pad, override_field, expected, physics) in [
        (
            "blank",
            "material: silicone,",
            "silicone",
            [1200.0, 1.1, 0.9],
        ),
        ("painted", "", "silicone", [1200.0, 1.1, 0.9]),
        ("blank", "", "steel", [7850.0, 0.5, 0.4]),
    ] {
        let source = format!(
            r#"{MATERIALS}
painted = blank | paint(all, silicone)
node {{ source: blank, material: steel, rigid_body: {{ kind: dynamic }}, children: [
    node {{ source: {pad}, {override_field} rigid_body: {{ kind: dynamic }},
            joint: {{ name: finger, kind: fixed }}, translate: [0, 30mm, 0] }}
] }}
"#
        );
        let scene = compile(&source).scene;
        let base = scene.roots[0];
        let pad = scene[base].children[0];
        for (link, density) in [(base, 7850.0), (pad, physics[0])] {
            let expected_mass = 0.02 * 0.02 * 0.01 * density;
            let actual = scene[link].rigid_body.unwrap().mass_kg;
            assert!(
                (actual - expected_mass).abs() < 1e-12,
                "{actual} vs {expected_mass}"
            );
        }
        assert_contact(&scene, base, "steel", [7850.0, 0.5, 0.4]);
        assert_contact(&scene, pad, expected, physics);
    }
}

#[test]
fn folded_link_geometry_keeps_its_material() {
    let source = format!(
        r#"{MATERIALS}
painted = blank | paint(all, silicone)
assembly = group {{ children: [
    {{ source: blank, material: silicone }},
    {{ source: painted, translate: [30mm, 0, 0] }}
] }}
node {{ source: assembly, material: steel, rigid_body: {{ kind: dynamic }} }}
"#
    );
    let scene = compile(&source).scene;
    let link = scene.roots[0];
    let expected_mass = 2.0 * 0.02 * 0.02 * 0.01 * 1200.0;
    let mass = scene[link].rigid_body.unwrap().mass_kg;
    assert!((mass - expected_mass).abs() < 1e-12, "{mass}");
    assert_eq!(scene[link].mesh_instances.len(), 2);
    assert_contact(&scene, link, "silicone", [1200.0, 1.1, 0.9]);
}

#[test]
fn paint_on_a_child_link_blocks_the_ancestor_fallback_for_its_other_meshes() {
    let source = format!(
        r#"{MATERIALS}
pad = blank | paint(all, silicone)
finger = group {{ children: [{{ source: pad }}, {{ source: blank, translate: [30mm, 0, 0] }}] }}
node {{ source: blank, material: steel, rigid_body: {{ kind: static }}, children: [
    node {{ source: finger, rigid_body: {{ kind: dynamic, mass: 9.6g }}, collision: blank,
            joint: {{ name: finger_joint, kind: fixed }}, translate: [0, 30mm, 0] }}
] }}
"#
    );
    let scene = compile(&source).scene;
    let finger = scene[scene.roots[0]].children[0];
    let [pad, blank, collision] = scene[finger].mesh_instances.as_slice() else {
        panic!("expected two visual parts and explicit collision geometry");
    };
    let materials = |id: baozi_core::MeshInstanceId| {
        scene[scene[id].mesh]
            .primitives
            .iter()
            .map(|primitive| primitive.material.unwrap())
    };
    assert!(materials(*pad).all(|id| scene[id].name.as_deref() == Some("silicone")));
    assert!(
        materials(*blank)
            .chain(materials(*collision))
            .all(|id| id.0 == 0)
    );
    assert_eq!(
        scene[*collision].collision_role,
        baozi_core::CollisionRole::Collision
    );
}

#[test]
#[cfg(feature = "csg")]
fn boolean_faces_keep_the_child_links_density_and_contact_material() {
    let source = format!(
        r#"{MATERIALS}
stock = blank | paint(all, silicone)
tool = box(10mm, 30mm, 5mm) | paint(all, silicone)
pad = difference(stock, tool)
node {{ source: blank, material: steel, rigid_body: {{ kind: static }}, children: [
    node {{ source: pad, rigid_body: {{ kind: dynamic }}, joint: {{ name: finger, kind: fixed }},
            translate: [0, 30mm, 0] }}
] }}
"#
    );
    let scene = compile(&source).scene;
    let pad = scene[scene.roots[0]].children[0];
    let mass = scene[pad].rigid_body.unwrap().mass_kg;
    assert!((mass - 0.0036).abs() < 1e-12, "{mass}");
    assert_contact(&scene, pad, "silicone", [1200.0, 1.1, 0.9]);
}

#[test]
fn direct_override_and_inherited_material_do_not_share_the_wrong_mesh() {
    let source = format!(
        r#"{MATERIALS}
painted = blank | paint(all, silicone)
node {{ source: painted, material: steel }}
node {{ source: blank, material: steel, children: [
    node {{ source: painted, translate: [30mm, 0, 0] }}
] }}
"#
    );
    let scene = compile(&source).scene;
    assert_contact(&scene, scene.roots[0], "steel", [7850.0, 0.5, 0.4]);
    assert_contact(
        &scene,
        scene[scene.roots[1]].children[0],
        "silicone",
        [1200.0, 1.1, 0.9],
    );
}

#[test]
fn standard_modules_check_without_warnings() {
    assert_clean(
        r#"bzi 1
use "std/fasteners" as iso
use "std/profiles" as prof
assert approx_eq(iso.metric(2.5)[0], 2.5mm, 1e-12m)
assert approx_eq(iso.bolt_clearance(4), 4.5mm, 1e-12m)
assert approx_eq(iso.shcs_head_d(4), 7mm, 1e-12m)
assert approx_eq(iso.shcs_head_h(4), 4mm, 1e-12m)
bolt = iso.shcs_bolt(4, 12mm)
nut = iso.hex_nut(4)
washer = iso.washer(4)
cutter = iso.counterbore_cutter(4, 12mm, 2mm)
panel = prof.mounting_tab(20mm, 10mm, 2mm) | extrude(2mm)
flange = prof.iso9409_flange(50mm, 3mm, 4, 32mm, 10mm) | extrude(2mm)
keyed = circle(20mm) | difference_2d(prof.keyed_bore(8mm, 4mm, 2mm)) | extrude(3mm)
node { source: bolt }
node { source: nut }
node { source: washer }
node { source: cutter }
node { source: panel }
node { source: flange }
node { source: keyed }
"#,
    );
}

#[cfg(feature = "csg")]
const M6_FASTENERS: &str = r#"use "std/fasteners" as iso
node { name: bolt, source: iso.shcs_bolt(6.0, 20mm) }
node { name: nut, source: iso.hex_nut(6.0) }
node { name: washer, source: iso.washer(6.0) }
node { name: counterbore, source: iso.counterbore_cutter(6.0, 10mm, 2mm) }
node { name: wide_cutter, source: iso.counterbore_cutter(6.0, 10mm, 2mm, radial_clearance = 0.5mm) }
node { name: wide_nut, source: iso.hex_nut(6.0, bore_clearance = 0.5mm) }
"#;

#[cfg(feature = "csg")]
fn fastener_mesh<'a>(scene: &'a Scene, name: &str) -> &'a LogicalMesh {
    let node = scene
        .nodes
        .iter()
        .find(|node| node.name.as_deref() == Some(name))
        .unwrap();
    let [instance] = node.mesh_instances.as_slice() else {
        panic!("expected one mesh instance for {name}");
    };
    &scene[scene[*instance].mesh]
}

#[cfg(feature = "csg")]
fn fastener_point(primitive: &Primitive, vertex: usize, y_up: bool) -> [f64; 3] {
    let [x, y, z] = primitive.positions.get_f64(vertex);
    if y_up { [x, -z, y] } else { [x, y, z] }
}

#[cfg(feature = "csg")]
fn upper_surface(mesh: &LogicalMesh, y_up: bool, [x, y]: [f64; 2]) -> Option<f64> {
    use baozi_model::math::{cross, sub};

    mesh.primitives
        .iter()
        .flat_map(|primitive| {
            assert_eq!(primitive.topology, TopologyKind::Triangles);
            (0..primitive.face_count()).filter_map(move |face| {
                let [a, b, c] = [0, 1, 2].map(|corner| {
                    let vertex = primitive.try_vertex_index(face * 3 + corner).unwrap();
                    fastener_point(primitive, vertex, y_up)
                });
                let normal = cross(sub(b, a), sub(c, a));
                if normal[2].abs() <= 1e-18 {
                    return None;
                }
                let sample = [x, y, 0.0];
                let inside = [(a, b), (b, c), (c, a)].into_iter().all(|(start, end)| {
                    let side = cross(sub(end, start), sub(sample, start))[2];
                    side * normal[2].signum() >= -1e-18
                });
                inside.then(|| a[2] - (normal[0] * (x - a[0]) + normal[1] * (y - a[1])) / normal[2])
            })
        })
        .max_by(f64::total_cmp)
}

#[cfg(feature = "csg")]
fn assert_fastener_dimension(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
}

#[test]
#[cfg(feature = "csg")]
fn standard_fasteners_have_matching_geometry_and_a_centered_socket_in_both_axes() {
    let scenes = ["+Z", "+Y"]
        .map(|axis| compile(&format!("bzi 1\noption up_axis = {axis}\n{M6_FASTENERS}")).scene);
    for name in [
        "bolt",
        "nut",
        "washer",
        "counterbore",
        "wide_cutter",
        "wide_nut",
    ] {
        let summary = |y_up: bool| {
            let mesh = fastener_mesh(&scenes[usize::from(y_up)], name);
            let mut bounds = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
            let mut counts = [0; 2];
            for primitive in &mesh.primitives {
                counts[0] += primitive.positions.len();
                counts[1] += primitive.face_count();
                for vertex in 0..primitive.positions.len() {
                    for (axis, value) in fastener_point(primitive, vertex, y_up)
                        .into_iter()
                        .enumerate()
                    {
                        bounds[0][axis] = bounds[0][axis].min(value);
                        bounds[1][axis] = bounds[1][axis].max(value);
                    }
                }
            }
            (counts, bounds)
        };
        let (z_counts, z_bounds) = summary(false);
        let (y_counts, y_bounds) = summary(true);
        assert_eq!(z_counts, y_counts, "{name}");
        for (z, y) in z_bounds
            .into_iter()
            .flatten()
            .zip(y_bounds.into_iter().flatten())
        {
            assert_fastener_dimension(z, y);
        }
    }

    for (index, scene) in scenes.iter().enumerate() {
        let y_up = index == 1;
        let bolt = fastener_mesh(scene, "bolt");
        let height = |point| upper_surface(bolt, y_up, point).unwrap();
        assert_fastener_dimension(height([0.0, 0.0]), 0.003);
        for step in 0..12 {
            let (sin, cos) = (f64::from(step) * std::f64::consts::PI / 6.0).sin_cos();
            // A radius between the hexagon's apothem and circumradius alternates between the
            // floor at each corner and the uncut top over the midpoint of each side.
            let expected = if step % 2 == 0 { 0.003 } else { 0.006 };
            assert_fastener_dimension(height([0.0027 * cos, 0.0027 * sin]), expected);
            assert_fastener_dimension(height([0.004 * cos, 0.004 * sin]), 0.006);
        }
        let height = |name, x| upper_surface(fastener_mesh(scene, name), y_up, [x, 0.0]);
        assert_eq!(height("counterbore", 0.0054), None);
        assert_fastener_dimension(height("wide_cutter", 0.0054).unwrap(), 0.008);
        assert_fastener_dimension(height("nut", 0.0034).unwrap(), 0.0025);
        assert_eq!(height("wide_nut", 0.0034), None);
    }
}

#[test]
#[cfg(feature = "csg")]
fn standard_fasteners_clear_the_coaxial_nut_washer_and_counterbore() {
    for m in [2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0] {
        let source = format!(
            r#"bzi 1
option up_axis = +Y
use "std/fasteners" as iso
let d = iso.metric({m:.1})
assert d[0] < d[8] && d[8] < d[6]
let top = d[3] + 1mm
bolt = iso.shcs_bolt({m:.1}, 16mm)
nut = iso.hex_nut({m:.1}) | translate(0, -11mm, 0)
washer = iso.washer({m:.1}) | translate(0, -4.5mm, 0)
cutter = iso.counterbore_cutter({m:.1}, 4mm, 2mm)
plate = box(40mm, top + 3mm, 40mm) | translate(0, (top - 3mm) / 2, 0) | difference(cutter)
probe = bolt | scale([1.005, 1, 1.005])
node {{ source: bolt }}
node {{ source: nut }}
node {{ source: washer }}
node {{ source: plate }}
node {{ source: intersect(probe, nut), name: nut_overlap }}
node {{ source: intersect(probe, washer), name: washer_overlap }}
node {{ source: intersect(probe, plate), name: plate_overlap }}
"#
        );
        let model = compile(&source);
        // Even a radially enlarged bolt must have no solid intersection.
        assert_eq!(model.scene.roots.len(), 7, "M{m}");
        for &node in &model.scene.roots[..4] {
            assert!(!model.scene[node].mesh_instances.is_empty(), "M{m}");
        }
        for &node in &model.scene.roots[4..6] {
            let node = &model.scene[node];
            assert!(node.mesh_instances.is_empty(), "M{m} {:?}", node.name);
        }
        // The head can seat against the shoulder at Y=0 with zero shared volume.
        let scene = &model.scene;
        for &id in &scene[scene.roots[6]].mesh_instances {
            for primitive in &scene[scene[id].mesh].primitives {
                for i in 0..primitive.positions.len() {
                    let y = primitive.positions.get_f64(i)[1];
                    assert!(y.abs() < 1e-12, "M{m} plate overlap at Y={y} m");
                }
            }
        }
    }
}

struct Submodule(&'static str);

impl SourceResolver for Submodule {
    fn resolve(&self, id: &str) -> Result<Option<String>, ModelError> {
        Ok((id == "sub.bzi").then(|| self.0.to_owned()))
    }
}

#[test]
fn module_diagnostics_keep_module_coordinates_out_of_entry_spans() {
    let source = "bzi 1\nuse \"./sub.bzi\" as sub\nlet ans = sub.value()\n";
    for (module, code, site) in [
        (
            "bzi 1\n\n\n\nfn value() -> bool { 1.0 == 2.0 }",
            "bzi.float_equality",
            "sub.bzi:5:22:",
        ),
        (
            "bzi 1\n\n\n\nfn value() -> bool { bogus() }",
            "bzi.unknown_call",
            "sub.bzi:5:22:",
        ),
        ("bzi 1\n\n\n\n@", "bzi.invalid_recipe", "sub.bzi:5:1:"),
    ] {
        let report = check(source, &Submodule(module));
        let item = report
            .diagnostics
            .iter()
            .find(|item| item.code == code)
            .unwrap_or_else(|| panic!("{code}: {:?}", report.diagnostics));
        assert!(item.message.starts_with(site), "{item:?}");
        assert_eq!(item.location, None, "{item:?}");
        assert_eq!(item.span, None, "{item:?}");
    }
    let report = check(
        "bzi 1\nuse \"std/fasteners\" as iso\nlet wrong = iso.bolt_clearance(99)\n",
        &NullResolver,
    );
    let item = report
        .diagnostics
        .iter()
        .find(|item| item.severity == TextDiagnosticSeverity::Error)
        .expect("invalid fastener size");
    assert_eq!(item.code, "bzi.assertion_failed");
    assert!(item.message.starts_with("std/fasteners:22:12:"), "{item:?}");
    assert_eq!((item.span, item.location), (None, None));

    let report = check("bzi 1\nlet a = unknown_here()\n", &NullResolver);
    let item = &report.diagnostics[0];
    assert_eq!(item.location.unwrap().line, 2);
    assert!(item.span.is_some());
}

#[test]
fn open_solid_in_an_imported_assembly_reports_the_definition_span() {
    let source = "bzi 1\nuse \"./sub.bzi\" as sub\nnode { assembly: sub.broken() }\n";
    for module in [
        r#"bzi 1

assembly broken() {
    sheet = external_part("sheet")
    node { name: link, source: sheet, rigid_body: { kind: dynamic, mass: 1kg } }
}
"#,
        r#"bzi 1

assembly broken() {
    sheet = external_part("sheet")
    node { name: link, rigid_body: { kind: dynamic, mass: 1kg }, children: [
        node { name: open_panel, source: sheet }
    ] }
}
"#,
    ] {
        let mut external = Scene::new();
        let node = external.add_root_node(Node::new());
        let mesh = external.add_mesh(LogicalMesh::new(vec![Primitive::new(
            TopologyKind::Triangles,
            vec![[0.0_f64; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
        )]));
        external.add_mesh_instance(node, mesh).unwrap();
        let mut assets = MemoryAssetResolver::new();
        assets.insert("sheet", external);
        let parsed = parse_recipe_bzi_with_control(
            source,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            CsgControl::default(),
            &Submodule(module),
        )
        .unwrap();
        let error = parsed
            .compile(
                source,
                &Default::default(),
                &Default::default(),
                &mut assets,
                CsgControl::default(),
            )
            .unwrap_err();
        assert!(
            error.error.message.contains("expected a closed solid"),
            "{error}"
        );
        assert_eq!(error.module_id(), Some("sub.bzi"), "{error}");
        assert_eq!(
            error.position,
            Some(TextPosition {
                line: 4,
                column: 13
            }),
            "{error}"
        );
    }
}

#[test]
#[cfg(feature = "csg")]
fn named_socket_gap_is_axial_at_the_center_of_a_hollow_bore() {
    const DEFS: &str = r#"bzi 1
outer = cylinder(20mm, 40mm, 32)
bore = cylinder(11mm, 50mm, 32)
hollow = difference(outer, bore) | define_sockets {
    sockets: [{ name: out, origin: [0, 3mm, 0], up: +Z, forward: +Y }]
}
shaft = box(2mm, 2mm, 2mm) | define_sockets {
    sockets: [{ name: inlet, origin: [0, 0, 0], up: +Z, forward: +Y }]
}
"#;
    let place = r#"node { source: hollow, name: parent, rigid_body: { kind: static }, children: [
    node { source: shaft, name: child, rigid_body: { kind: dynamic, mass: 1g },
           joint: { kind: fixed, name: out_joint },
           attach: { kind: socket, parent_socket: named(out), child_socket: named(inlet), gap: 2mm } }
] }"#;
    let pair = r#"joined = hollow | attach_socket { target_socket: named(out), child: shaft,
    child_socket: named(inlet), gap: 2mm, target_name: parent, child_name: child }
node { source: joined }"#;
    for suffix in [place, pair] {
        let model = compile(&format!("{DEFS}{suffix}\n"));
        let parent = model
            .sockets
            .iter()
            .find(|(key, _)| key.ends_with("/parent/out") || *key == "parent/out")
            .unwrap()
            .1;
        let child = model
            .sockets
            .iter()
            .find(|(key, _)| key.ends_with("/child/inlet"))
            .unwrap()
            .1;
        for (i, expected) in [0.0, 0.002, 0.0].into_iter().enumerate() {
            let delta = child.origin[i] - parent.origin[i];
            assert!((delta - expected).abs() < 1e-12, "axis {i}, delta {delta}");
        }
    }
}

#[test]
fn named_socket_gap_preserves_its_sign_on_a_solid_face() {
    for (gap_mm, expected_x) in [(2, -0.002), (-2, 0.002)] {
        let source = format!(
            r#"bzi 1
base = box(10mm, 10mm, 10mm) | define_sockets {{
    sockets: [{{ name: out, origin: [-5mm, 0, 0], up: +Y, forward: -X }}]
}}
pad = box(4mm, 4mm, 4mm) | define_sockets {{
    sockets: [{{ name: inlet, origin: [2mm, 0, 0], up: +Y, forward: -X }}]
}}
node {{ source: base, name: base, children: [node {{ source: pad, name: child,
    attach: {{ kind: socket, parent_socket: named(out), child_socket: named(inlet), gap: {gap_mm}mm }}
}}] }}
"#
        );
        let model = compile(&source);
        let parent = &model.sockets["base/out"];
        let child = &model.sockets["base/@0/child/inlet"];
        assert!((child.origin[0] - parent.origin[0] - expected_x).abs() < 1e-12);
        assert_eq!(&child.origin[1..], &parent.origin[1..]);
        let relation = &model.mating_relations[0];
        assert_eq!(relation.plane_normal_local, [-1.0, 0.0, 0.0]);
        assert_eq!(relation.expected_gap_meters, f64::from(gap_mm) * 0.001);
    }
}

#[test]
fn formatter_keeps_unary_signs_tight_and_binary_operators_spaced() {
    let input = "bzi 1\nlet d = -(1mm+ + 2mm)\nbody=box(d,2mm,3mm)|define_sockets{\
        sockets:[{name:a,origin:[0,0,0],up:+ Z,forward:- Y},{name:b,origin:[0,0,0],up:+ X,forward:+ Z}]}\n";
    let format = |source| {
        format_source_bzi(source, &ModelBudget::default(), &TextParseBudget::default()).unwrap()
    };
    let output = format(input);
    for part in ["+Z", "-Y", "+X", "-(1mm + +2mm)"] {
        assert!(output.contains(part), "{output}");
    }
    assert_eq!(format(&output), output);
}

#[test]
fn positional_in_box_and_group_lower_like_record_forms() {
    let source = r#"bzi 1
a = box(10mm, 10mm, 10mm)
b = a | tag_faces(in_box([0, 0, 0], [10mm, 10mm, 10mm]), "region")
joined = group(a, b)
listed = group([a, b])
node { source: joined }
node { source: listed }
"#;
    assert_clean(source);
    let records = source
        .replace(
            "in_box([0, 0, 0], [10mm, 10mm, 10mm])",
            "in_box { min: [0, 0, 0], max: [10mm, 10mm, 10mm] }",
        )
        .replace(
            "group(a, b)",
            "group { children: [{ source: a }, { source: b }] }",
        )
        .replace(
            "group([a, b])",
            "group { children: [{ source: a }, { source: b }] }",
        );
    assert_eq!(
        parse(source).recipe().digest().unwrap(),
        parse(&records).recipe().digest().unwrap()
    );
}

#[test]
fn casts_work_for_expressions_and_preserve_typed_overrides() {
    assert_clean(
        r#"bzi 1
param count: uint = 1
override count = uint(3)
let n = uint(float(1 + 2))
let pi_times_zero: uint = uint(0.0 * pi)
let max_uint = uint(18446744073709551615)
let width: float = float(n)
assert n == count && pi_times_zero == 0
assert max_uint == 18446744073709551615
assert approx_eq(width, 3.0, 0.0)
body = cylinder(1mm, width * 1mm, n)
node { source: body }
"#,
    );
    for (expr, code) in [
        ("uint(-1)", "bzi.invalid_cast"),
        ("uint(3.25)", "bzi.invalid_cast"),
        ("uint(1mm)", "bzi.dimension_mismatch"),
        ("uint(18446744073709551616.0)", "bzi.invalid_cast"),
        ("float(3mm)", "bzi.dimension_mismatch"),
        ("float(9007199254740993)", "bzi.inexact_int_to_float"),
    ] {
        let report = check(&format!("bzi 1\nlet x = {expr}\n"), &NullResolver);
        assert!(!report.passed(), "accepted {expr}");
        assert!(
            report.diagnostics.iter().any(|item| item.code == code),
            "{expr}: {:?}",
            report.diagnostics
        );
    }
}

#[test]
fn escaped_newlines_are_valid_decal_text() {
    assert_clean(
        r#"bzi 1
body = box(40mm, 5mm, 40mm) | project_decal(top,
  planar { origin: [0, 2.5mm, 0], u_axis: +X, v_axis: -Z,
           width_m: 20mm, height_m: 20mm, max_depth_m: 1mm, front_facing_only: true },
  text { text: "CLASS 1 LASER PRODUCT\n905nm ±10nm", color: [1, 1, 1, 1] }, 128, 4)
node { source: body }
"#,
    );
}

#[test]
fn call_and_definition_diagnostics_name_the_author_action() {
    let bad_call = "bzi 1\nbody = foo()\n";
    let report = check(bad_call, &NullResolver);
    let unknown = report
        .diagnostics
        .iter()
        .find(|item| item.code == "bzi.unknown_call")
        .unwrap();
    assert_eq!(
        unknown.message,
        "unknown callable or geometry operation \"foo\""
    );
    let error = try_parse(bad_call).unwrap_err();
    assert_eq!(error.code(), Some(unknown.code));
    assert_eq!(error.error.message, unknown.message);

    for source in [
        "bzi 1\nx = circle(5mm)\n",
        "bzi 1\nx = 5mm\n",
        "bzi 1\npart bad() -> shape {\n  x = circle(5mm)\n  box(1mm, 1mm, 1mm)\n}\n",
    ] {
        let report = check(source, &NullResolver);
        let item = report
            .diagnostics
            .iter()
            .find(|item| item.code == "bzi.type_mismatch")
            .unwrap();
        assert!(
            item.message
                .contains("use 'let x = ...' for non-shape bindings"),
            "{item:?}"
        );
        let error = try_parse(source).unwrap_err();
        assert_eq!(error.code(), Some(item.code));
        assert_eq!(error.error.message, item.message);
    }
}
