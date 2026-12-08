use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_4, PI, TAU};
use std::time::{Duration, Instant};

use baozi_core::{
    CancellationToken, CollisionRole, KinematicJointKind, LogicalMesh, Positions, Primitive,
    RigidBodyKind, Scene, TopologyKind,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::math::{
    IDENTITY, Vec3D, cross, dot, mul, normalize, rotate_deg, scale, sub, translate,
};
use baozi_model::mesh::{FaceId, PolyMesh};
use baozi_model::physics::convex::{convex_decomposition, convex_hull};
use baozi_model::physics::inertia::{MassProperties, from_mesh, from_poly_mesh};
use baozi_model::primitives::{extrude_profile, make_box, make_cylinder, make_sphere};
use baozi_model::profile::Profile2D;
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{
    NullResolver, TextParseBudget, check_recipe_bzi, format_recipe_bzi, parse_recipe_bzi,
};
use baozi_model::{
    CompileOptions, ModelBudget, ModelError, ModelErrorKind, ModelLedger, Recipe, compile_recipe,
};
use serde_json::{Value, json};

const ARM: &str = r#"bzi 1
option up_axis = +Y
material steel {
    density_kg_m3: 7800, static_friction: 0.6, dynamic_friction: 0.4, restitution: 0.1
}
body = box(200mm, 100mm, 400mm)
proxy = collision_proxy(body, convex_hull(8))
slider_proxy = collision_proxy(body, convex_decomposition(4, 0.02, 8))
place {
    source: body, name: base, rigid_body: {kind: static},
    children: [place {
        source: body, name: arm, material: steel,
        rigid_body: {kind: dynamic},
        joint: {name: hinge, kind: revolute, limits: {lower: -90deg, upper: 1rad, effort: 8}},
        attach: on_top(), collision: proxy,
        children: [place {
            source: body, name: slide, rigid_body: {kind: dynamic, mass_kg: 2},
            joint: {name: rail, kind: prismatic, axis: [2, 0, 0],
                    limits: {lower: 0mm, upper: 120mm, velocity: 0.5}},
            collision: slider_proxy
        }]
    }]
}
"#;

#[test]
fn bzi_collision_proxy_accepts_default_and_tuned_convex_kinds() {
    for kinds in [
        [
            "convex_hull",
            "{ convex_hull: {} }",
            "{ convex_hull: { max_vertices: 8 } }",
        ],
        [
            "convex_decomposition",
            "{ convex_decomposition: {} }",
            "{ convex_decomposition: { max_hulls: 3, max_concavity: 0.01, resolution: 6 } }",
        ],
    ] {
        let source = |kind| {
            format!(
                "bzi 1\nbody = box(15mm, 20mm, 30mm)\nproxy = collision_proxy {{ source: body, kind: {kind} }}\nnode {{ source: body, collision: proxy, rigid_body: {{ kind: static }} }}\n"
            )
        };
        let mut digests = Vec::new();
        for kind in kinds {
            let source = source(kind);
            let report = check_recipe_bzi(
                &source,
                &BTreeMap::new(),
                &Default::default(),
                &Default::default(),
                &Default::default(),
                CsgControl::default(),
                &NullResolver,
            );
            assert!(report.diagnostics.is_empty(), "{:#?}", report.diagnostics);
            let parsed = parse_recipe_bzi(
                &source,
                &Default::default(),
                &Default::default(),
                &Default::default(),
            )
            .unwrap();
            let model = compile_recipe(
                parsed.recipe(),
                &Default::default(),
                &Default::default(),
                &mut NoopAssetResolver,
                CsgControl::default(),
            )
            .unwrap();
            assert!(model.diagnostics.is_empty(), "{:#?}", model.diagnostics);
            digests.push(parsed.recipe().digest().unwrap());
        }
        assert_eq!(digests[0], digests[1]);
        assert_ne!(digests[0], digests[2]);
    }
}

#[test]
fn articulated_arm_round_trips_and_lowers_in_si_link_frames() {
    let budget = ModelBudget::default();
    let text = TextParseBudget::default();
    let templates = TemplateBudget::default();
    let parsed = parse_recipe_bzi(ARM, &budget, &text, &templates).unwrap();
    let canonical = parsed.recipe().to_canonical_json().unwrap();
    assert!(canonical.contains("\"lower_deg\":-90.0"));
    assert!(canonical.contains("\"upper_m\":0.12"));
    let recipe = Recipe::from_json_bounded(canonical.as_bytes(), &budget).unwrap();
    let formatted = format_recipe_bzi(&recipe, &budget, &text).unwrap();
    assert!(formatted.lines().any(|line| line.starts_with("place ")));
    let round_trip = parse_recipe_bzi(&formatted, &budget, &text, &templates).unwrap();
    assert_eq!(round_trip.recipe().to_canonical_json().unwrap(), canonical);
    assert_eq!(
        format_recipe_bzi(round_trip.recipe(), &budget, &text).unwrap(),
        formatted
    );
    for source in [ARM, &formatted] {
        let report = check_recipe_bzi(
            source,
            &BTreeMap::new(),
            &budget,
            &text,
            &templates,
            CsgControl::default(),
            &NullResolver,
        );
        assert_eq!(
            report.lowered_digest,
            Some(recipe.digest().unwrap()),
            "{:?}",
            report.diagnostics
        );
        assert!(
            report
                .diagnostics
                .iter()
                .all(|d| d.code != "bzi.unused_def")
        );
    }

    let scene = compile_recipe(
        round_trip.recipe(),
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
    .scene;
    scene.validate().unwrap();
    assert_eq!(scene.nodes.len(), 3);
    let base = scene.roots[0];
    let arm = scene[base].children[0];
    let slide = scene[arm].children[0];
    assert_eq!(scene[base].rigid_body.unwrap().kind, RigidBodyKind::Static);
    assert_eq!(scene[base].rigid_body.unwrap().mass_kg, 0.0);
    assert_eq!(scene[arm].parent, Some(base));
    assert_eq!(scene[slide].parent, Some(arm));
    assert!((scene[arm].transform.to_matrix().to_cols_array_2d()[3][1] - 0.05).abs() < 1e-7);
    let arm_world = scene.compute_world_transforms()[arm];
    let visual = &scene[scene[scene[arm].mesh_instances[0]].mesh];
    let (min_y, max_y) = visual
        .primitives
        .iter()
        .flat_map(|primitive| {
            (0..primitive.positions.len()).map(|i| primitive.positions.get_f64(i))
        })
        .map(|point| arm_world.transform_point3_f64(point)[1])
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), y| {
            (min.min(y), max.max(y))
        });
    assert!((min_y.midpoint(max_y) - 0.1).abs() < 1e-7);
    assert!((scene[arm].rigid_body.unwrap().mass_kg - 62.4).abs() < 1e-9);
    assert_eq!(scene[slide].rigid_body.unwrap().mass_kg, 2.0);

    let hinge = scene[arm].joint.as_ref().unwrap();
    assert_eq!(hinge.kind, KinematicJointKind::Revolute);
    assert_eq!(hinge.axis, [0.0, 0.0, 1.0]);
    let limits = hinge.limits.unwrap();
    assert!((limits.lower + std::f64::consts::FRAC_PI_2).abs() < 1e-15);
    assert!((limits.upper - 1.0).abs() < 1e-15);
    assert_eq!(limits.effort, Some(8.0));
    let rail = scene[slide].joint.as_ref().unwrap();
    assert_eq!(rail.kind, KinematicJointKind::Prismatic);
    assert_eq!(rail.axis, [1.0, 0.0, 0.0]);
    let limits = rail.limits.unwrap();
    assert_eq!([limits.lower, limits.upper], [0.0, 0.12]);
    assert_eq!(limits.velocity, Some(0.5));

    for link in [arm, slide] {
        let mut roles = scene[link].mesh_instances.iter().map(|&id| {
            assert_eq!(scene[id].node, link);
            scene[id].collision_role
        });
        assert_eq!(roles.next(), Some(CollisionRole::Visual));
        assert_eq!(roles.next(), Some(CollisionRole::Collision));
        assert_eq!(roles.next(), None);
    }
    let steel = scene
        .materials
        .iter()
        .find(|m| m.name.as_deref() == Some("steel"))
        .unwrap();
    let physics = steel.physics.unwrap();
    assert_eq!(physics.density_kg_m3, Some(7800.0));
    assert_eq!(physics.static_friction, Some(0.6));
    assert_eq!(physics.dynamic_friction, Some(0.4));
    assert_eq!(physics.restitution, Some(0.1));
}

fn ledger() -> ModelLedger {
    ModelLedger::new(&ModelBudget::default())
}

fn properties(mesh: &PolyMesh) -> MassProperties {
    from_poly_mesh(mesh, &IDENTITY, &mut ledger(), CsgControl::default()).unwrap()
}

fn relative(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance * expected.abs(),
        "expected {expected}, got {actual}"
    );
}

fn close<const N: usize>(actual: [f64; N], expected: [f64; N], tolerance: f64) {
    for (a, b) in actual.into_iter().zip(expected) {
        if b == 0.0 {
            assert!(a.abs() <= tolerance, "expected 0, got {a}");
        } else {
            relative(a, b, tolerance);
        }
    }
}

fn box_inertia([w, h, d]: Vec3D, mass: f64) -> [f64; 6] {
    let diagonal = [h * h + d * d, w * w + d * d, w * w + h * h].map(|value| mass * value / 12.0);
    [diagonal[0], diagonal[1], diagonal[2], 0.0, 0.0, 0.0]
}

#[test]
fn exact_box_tensors_survive_translation_rotation_and_reflection() {
    let size = [2.0, 3.0, 4.0];
    let center = [1000.0, -2500.0, 5000.0];
    let mut box_mesh = make_box(size).unwrap();
    let expected = box_inertia(size, 24.0);
    let unit = properties(&box_mesh);
    relative(unit.volume, 24.0, 1e-9);
    close(unit.center_of_mass, [0.0; 3], 1e-9);
    close(unit.inertia_tensor, expected, 1e-9);

    box_mesh.transform(&translate(center)).unwrap();
    let far = properties(&box_mesh);
    relative(far.volume, 24.0, 1e-9);
    close(far.center_of_mass, center, 1e-12);
    close(far.inertia_tensor, expected, 1e-9);

    let transform = mul(
        &translate(center),
        &mul(&rotate_deg([0.0, 0.0, 45.0]), &scale([-1.0, 2.0, 1.0])),
    );
    let rotated = from_poly_mesh(
        &make_box(size).unwrap(),
        &transform,
        &mut ledger(),
        CsgControl::default(),
    )
    .unwrap();
    let [ix, iy, iz, ..] = box_inertia([2.0, 6.0, 4.0], 48.0);
    let (s, c) = FRAC_PI_4.sin_cos();
    relative(rotated.volume, 48.0, 1e-9);
    close(rotated.center_of_mass, center, 1e-12);
    close(
        rotated.inertia_tensor,
        [
            c * c * ix + s * s * iy,
            s * s * ix + c * c * iy,
            iz,
            s * c * (ix - iy),
            0.0,
            0.0,
        ],
        1e-9,
    );
}

#[test]
fn cylindrical_and_spherical_tensors_match_tessellated_solids() {
    let (r, h, sides) = (1.25_f64, 3.0_f64, 128);
    let cylinder = properties(&make_cylinder(r, r, h, sides).unwrap());
    let phi = TAU / f64::from(sides);
    let volume = f64::from(sides) * phi.sin() * r * r * h / 2.0;
    let polar = r * r * (2.0 + phi.cos()) / 6.0;
    let transverse = polar / 2.0 + h * h / 12.0;
    relative(cylinder.volume, volume, 1e-9);
    close(
        cylinder.inertia_tensor,
        [
            volume * transverse,
            volume * polar,
            volume * transverse,
            0.0,
            0.0,
            0.0,
        ],
        1e-9,
    );
    relative(cylinder.volume, PI * r * r * h, 5e-4);

    let sphere = properties(&make_sphere(r, 64, 32).unwrap());
    let volume = 4.0 / 3.0 * PI * r.powi(3);
    let inertia = 0.4 * volume * r * r;
    relative(sphere.volume, volume, 0.008);
    close(
        sphere.inertia_tensor,
        [inertia, inertia, inertia, 0.0, 0.0, 0.0],
        0.008,
    );
    close(sphere.center_of_mass, [0.0; 3], 1e-12);
}

#[test]
fn cavity_subtracts_its_signed_mass_and_parallel_axis_moments() {
    let outer_size = [6.0, 4.0, 5.0];
    let inner_size = [2.0; 3];
    let mut outer = make_box(outer_size).unwrap();
    let mut inner = make_box(inner_size).unwrap();
    let offset = [0.75, -0.5, 1.0];
    inner.transform(&translate(offset)).unwrap();
    let first = u32::try_from(outer.positions.len()).unwrap();
    outer.positions.extend(inner.positions);
    outer.faces.extend(inner.faces.into_iter().map(|mut face| {
        face.corners.reverse();
        for corner in &mut face.corners {
            corner.vertex.0 += first;
        }
        face
    }));
    let mut hollow_mesh = PolyMesh::new(outer.positions, outer.faces, outer.tags).unwrap();
    hollow_mesh
        .transform(&translate([1000.0, -2500.0, 5000.0]))
        .unwrap();
    let result = properties(&hollow_mesh);
    let net = 120.0 - 8.0;
    let [x, y, z] = offset;
    let factor = 120.0 * 8.0 / net;
    let shift = [
        y * y + z * z,
        x * x + z * z,
        x * x + y * y,
        -x * y,
        -x * z,
        -y * z,
    ];
    let a = box_inertia(outer_size, 120.0);
    let b = box_inertia(inner_size, 8.0);
    relative(result.volume, net, 1e-9);
    close(
        result.center_of_mass,
        [
            1000.0 - 8.0 * x / net,
            -2500.0 - 8.0 * y / net,
            5000.0 - 8.0 * z / net,
        ],
        1e-12,
    );
    close(
        result.inertia_tensor,
        std::array::from_fn(|i| a[i] - b[i] - factor * shift[i]),
        1e-9,
    );
}

#[test]
fn triangle_primitives_weld_across_material_boundaries_and_reject_open_meshes() {
    let box_mesh = make_box([2.0, 3.0, 4.0]).unwrap();
    let mut mesh = logical_triangle_sides(&box_mesh);
    let transform = translate([1000.0, -2500.0, 5000.0]);
    let result = from_mesh(&mesh, &transform, &mut ledger(), CsgControl::default()).unwrap();
    relative(result.volume, 24.0, 1e-9);
    close(
        result.inertia_tensor,
        box_inertia([2.0, 3.0, 4.0], 24.0),
        1e-9,
    );
    mesh.primitives.pop();
    assert_eq!(
        from_mesh(&mesh, &transform, &mut ledger(), CsgControl::default())
            .unwrap_err()
            .kind,
        ModelErrorKind::InvalidRecipe
    );
}

fn logical_triangle_sides(mesh: &PolyMesh) -> LogicalMesh {
    LogicalMesh::new(
        mesh.faces
            .iter()
            .enumerate()
            .map(|(i, face)| {
                let points = mesh
                    .triangulate_face(FaceId(u32::try_from(i).unwrap()))
                    .unwrap()
                    .into_iter()
                    .flatten()
                    .map(|local| mesh.positions[face.corners[local].vertex.0 as usize])
                    .collect();
                Primitive::new(TopologyKind::Triangles, Positions::F64(points))
            })
            .collect(),
    )
}

fn compile_json(document: &Value) -> Result<Scene, ModelError> {
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(document).unwrap(), &budget)?;
    compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .map(|model| model.scene)
}

#[test]
fn compound_link_uses_parallel_axis_and_mass_override_precedence() {
    let mut doc = json!({
        "schema_version":1,
        "materials":{"steel":{"density_kg_m3":10},"other":{"density_kg_m3":10}},
        "defs":{
            "block":{"op":"box","size":[1,2,3]},
            "parts":{"op":"group","children":[
                {"source":"block","material":"steel","transform":{"translate":[-2,0,0]}},
                {"source":"block","material":"other","transform":{"translate":[2,0,0]}}
            ]}
        },
        "roots":[{"source":"parts","name":"compound","rigid_body":{"kind":"dynamic"}}]
    });
    let scene = compile_json(&doc).unwrap();
    assert_eq!(scene.nodes.len(), 1);
    let node = &scene[scene.roots[0]];
    assert_eq!(node.mesh_instances.len(), 2);
    let body = node.rigid_body.unwrap();
    relative(body.mass_kg, 120.0, 1e-9);
    close(body.center_of_mass, [0.0; 3], 1e-12);
    close(
        body.inertia_tensor,
        [130.0, 580.0, 530.0, 0.0, 0.0, 0.0],
        1e-9,
    );

    doc["materials"]["other"]["density_kg_m3"] = json!(20);
    let scene = compile_json(&doc).unwrap();
    let body = scene[scene.roots[0]].rigid_body.unwrap();
    relative(body.mass_kg, 180.0, 1e-9);
    close(body.center_of_mass, [2.0 / 3.0, 0.0, 0.0], 1e-12);
    close(
        body.inertia_tensor,
        [195.0, 790.0, 715.0, 0.0, 0.0, 0.0],
        1e-9,
    );
    doc["roots"][0]["rigid_body"]["density_kg_m3"] = json!(5);
    let scene = compile_json(&doc).unwrap();
    let body = scene[scene.roots[0]].rigid_body.unwrap();
    relative(body.mass_kg, 60.0, 1e-9);
    close(
        body.inertia_tensor,
        [65.0, 290.0, 265.0, 0.0, 0.0, 0.0],
        1e-9,
    );
    doc["roots"][0]["rigid_body"]["mass_kg"] = json!(12);
    let scene = compile_json(&doc).unwrap();
    let body = scene[scene.roots[0]].rigid_body.unwrap();
    assert_eq!(body.mass_kg, 12.0);
    close(body.inertia_tensor, [13.0, 58.0, 53.0, 0.0, 0.0, 0.0], 1e-9);
}

#[test]
fn single_solid_material_densities_and_rigid_scale_are_checked() {
    let mut doc = json!({
        "schema_version":1,
        "materials":{"steel":{"density_kg_m3":10},"paint":{"density_kg_m3":20}},
        "defs":{
            "box":{"op":"box","size":[1,2,3]},
            "steel":{"op":"paint_material","source":"box","selector":"all","material":"steel"},
            "painted":{"op":"paint_material","source":"steel","selector":{"tag":"cap_top"},"material":"paint","assertion":"non_empty"}
        },
        "roots":[{"source":"painted","rigid_body":{"kind":"dynamic"}}]
    });
    let error = compile_json(&doc).unwrap_err();
    assert!(
        error.message.contains("ambiguous material densities"),
        "{error}"
    );
    doc["roots"][0]["material"] = json!("steel");
    doc["roots"][0]["transform"] = json!({"scale":[-2,2,2],"rotate_deg":[15,30,45]});
    let scene = compile_json(&doc).unwrap();
    scene.validate().unwrap();
    let body = scene[scene.roots[0]].rigid_body.unwrap();
    relative(body.mass_kg, 480.0, 1e-9);
    // Express the analytic box tensor in the exact delivered link frame.
    let [_, up, forward, _] = scene[scene.roots[0]]
        .local_transform_f64()
        .to_matrix_f64()
        .map(|[x, y, z, _]| [x, y, z]);
    let y = normalize(up).unwrap();
    let x = normalize(cross(y, normalize(forward).unwrap())).unwrap();
    let z = cross(x, y);
    let authored = rotate_deg([15.0, 30.0, 45.0]);
    let authored_axes: [Vec3D; 3] =
        std::array::from_fn(|column| std::array::from_fn(|row| authored[row][column]));
    let axes = [x, y, z].map(|axis| authored_axes.map(|authored_axis| dot(axis, authored_axis)));
    let [ix, iy, iz, ..] = box_inertia([2.0, 4.0, 6.0], 480.0);
    let expected = [(0, 0), (1, 1), (2, 2), (0, 1), (0, 2), (1, 2)].map(|(i, j)| {
        [ix, iy, iz]
            .into_iter()
            .enumerate()
            .map(|(k, moment)| axes[i][k] * moment * axes[j][k])
            .sum::<f64>()
    });
    for (actual, expected) in body.inertia_tensor.into_iter().zip(expected) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }
    for scale in [[1, 2, 1], [0, 0, 0]] {
        doc["roots"][0]["transform"]["scale"] = json!(scale);
        let error = compile_json(&doc).unwrap_err();
        assert!(error.message.contains("scale"), "{error}");
    }
    doc["roots"][0]["transform"] = json!({});
    doc["roots"][0]["source"] = json!("box");
    doc["roots"][0].as_object_mut().unwrap().remove("material");
    let error = compile_json(&doc).unwrap_err();
    assert!(error.message.contains("without density"), "{error}");
}

fn bracket() -> PolyMesh {
    prism(vec![
        [0., 0.],
        [3., 0.],
        [3., 1.],
        [1., 1.],
        [1., 3.],
        [0., 3.],
    ])
}

fn channel() -> PolyMesh {
    prism(vec![
        [0., 0.],
        [3., 0.],
        [3., 3.],
        [2., 3.],
        [2., 1.],
        [1., 1.],
        [1., 3.],
        [0., 3.],
    ])
}

fn prism(outer: Vec<[f64; 2]>) -> PolyMesh {
    extrude_profile(
        &Profile2D::from_loops(outer, Vec::new()).unwrap(),
        1.0,
        None,
        None,
    )
    .unwrap()
}

fn hull(points: &[Vec3D], max_vertices: Option<u32>) -> PolyMesh {
    convex_hull(points, max_vertices, &mut ledger(), CsgControl::default()).unwrap()
}

fn signed_distance(hull: &PolyMesh, point: Vec3D) -> f64 {
    hull.faces
        .iter()
        .map(|face| {
            let [a, b, c] =
                std::array::from_fn(|i| hull.positions[face.corners[i].vertex.0 as usize]);
            let normal = normalize(cross(sub(b, a), sub(c, a))).unwrap();
            dot(normal, sub(point, a))
        })
        .fold(f64::NEG_INFINITY, f64::max)
}

fn encloses(hull: &PolyMesh, points: &[Vec3D]) {
    for &point in points {
        assert!(
            signed_distance(hull, point) <= 1e-6,
            "outside point {point:?}"
        );
    }
}

#[test]
fn quickhull_conservatively_encloses_l_bracket_and_star_prism() {
    let bracket = bracket();
    let bracket_hull = hull(&bracket.positions, None);
    relative(properties(&bracket_hull).volume, 7.0, 1e-9);
    encloses(&bracket_hull, &bracket.positions);

    let star = prism(
        (0..10)
            .map(|i| {
                let radius = if i % 2 == 0 { 2.0 } else { 0.8 };
                let (s, c) = (f64::from(i) * TAU / 10.0).sin_cos();
                [radius * c, radius * s]
            })
            .collect(),
    );
    let exact = hull(&star.positions, None);
    relative(properties(&exact).volume, 10.0 * (TAU / 5.0).sin(), 1e-9);
    encloses(&exact, &star.positions);
    let mut shuffled = star.positions.clone();
    shuffled.reverse();
    shuffled.push(star.positions[0]);
    let reordered = hull(&shuffled, None);
    assert_eq!(exact.positions, reordered.positions);
    assert_eq!(exact.faces, reordered.faces);

    let bounded = hull(&star.positions, Some(8));
    assert!(bounded.positions.len() <= 8);
    encloses(&bounded, &star.positions);
    assert!(properties(&bounded).volume >= properties(&exact).volume);
}

#[test]
fn capped_outer_planes_enclose_a_truncated_tetrahedron_or_return_an_error() {
    let truncated = [
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [0.25, 0., 0.],
        [0., 0.25, 0.],
        [0., 0., 0.25],
    ];
    let tetrahedron = hull(&truncated, Some(4));
    assert_eq!(tetrahedron.positions.len(), 4);
    encloses(&tetrahedron, &truncated);
    relative(properties(&tetrahedron).volume, 1.0 / 6.0, 1e-9);
    let cube = make_box([1.0; 3]).unwrap();
    let error = convex_hull(
        &cube.positions,
        Some(4),
        &mut ledger(),
        CsgControl::default(),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("cannot enclose"));
    let coplanar = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [1., 1., 0.]];
    for (points, cap) in [(&cube.positions[..], Some(3)), (&coplanar[..], None)] {
        assert_eq!(
            convex_hull(points, cap, &mut ledger(), CsgControl::default())
                .unwrap_err()
                .kind,
            ModelErrorKind::InvalidRecipe
        );
    }
}

#[test]
fn binary_decomposition_tightens_closed_bracket_and_channel_hulls() {
    for (source, expected_volume) in [(bracket(), 5.0), (channel(), 7.0)] {
        let outer = hull(&source.positions, None);
        let pieces =
            convex_decomposition(&source, 4, 0.01, 6, &mut ledger(), CsgControl::default())
                .unwrap();
        assert!((2..=4).contains(&pieces.len()));
        let mut volume = 0.0;
        for piece in &pieces {
            encloses(piece, &piece.positions);
            volume += properties(piece).volume;
        }
        for &point in &source.positions {
            assert!(
                pieces
                    .iter()
                    .any(|piece| signed_distance(piece, point) <= 1e-6)
            );
        }
        relative(volume, expected_volume, 1e-9);
        assert!(volume < properties(&outer).volume);
    }
}

#[test]
fn grooved_jaw_decomposition_bills_only_delivered_hulls() {
    let mut outline = vec![[-0.030, -0.018], [0.030, -0.018], [0.030, 0.018]];
    for groove in (0..10).rev() {
        let center = (f64::from(groove) - 4.5) * 0.0055;
        outline.extend((0..50).map(|step| {
            let angle = PI * f64::from(step) / 49.0;
            [center + 0.0023 * angle.cos(), 0.018 - 0.014 * angle.sin()]
        }));
    }
    outline.push([-0.030, 0.018]);
    let profile = Profile2D::from_loops(outline, vec![]).unwrap();
    let mut source = extrude_profile(&profile, 0.011, None, None).unwrap();
    source.transform(&rotate_deg([7.0, 13.0, -4.0])).unwrap();
    let mut budget = ledger();
    let pieces =
        convex_decomposition(&source, 4, 0.02, 8, &mut budget, CsgControl::default()).unwrap();
    assert!((2..=4).contains(&pieces.len()));
    assert_eq!(
        budget.usage().vertices,
        pieces.iter().map(|h| h.positions.len()).sum::<usize>()
    );
    assert_eq!(
        budget.usage().triangles,
        pieces.iter().map(|h| h.faces.len()).sum::<usize>()
    );
    for &point in &source.positions {
        assert!(
            pieces
                .iter()
                .any(|piece| signed_distance(piece, point) <= 1e-12)
        );
    }
    let mut scene = Scene::new();
    for piece in pieces {
        let mut primitive =
            Primitive::new(TopologyKind::Triangles, Positions::F64(piece.positions));
        primitive.indices = Some(
            piece
                .faces
                .iter()
                .flat_map(|face| face.corners.iter().map(|corner| corner.vertex.0))
                .collect(),
        );
        scene.meshes.push(LogicalMesh::new(vec![primitive]));
    }
    baozi_model::lower::validate_f32_quantization_safety(&scene).unwrap();
}

#[test]
fn decomposition_charges_candidate_splits_and_honors_interruptions() {
    let source = channel();
    let control = CsgControl::default();
    let mut baseline = ledger();
    convex_decomposition(&source, 1, 0.01, 32, &mut baseline, control).unwrap();
    let mut tight = ModelLedger::new(&ModelBudget {
        max_triangles: baseline.usage().triangles,
        ..ModelBudget::default()
    });
    let error = convex_decomposition(&source, 4, 0.01, 32, &mut tight, control).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert!(error.message.starts_with("work steps:"), "{error}");
    assert_eq!(tight.usage().triangles, 0);

    let token = CancellationToken::new();
    let mut spent = ledger();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(15));
            token.cancel();
        });
        let control = CsgControl {
            cancel: Some(&token),
            ..control
        };
        let error = convex_decomposition(&source, 32, 1e-12, 32, &mut spent, control).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::Cancelled);
    });
    assert_eq!(spent.usage().triangles, 0);

    let error = convex_decomposition(
        &source,
        4,
        0.01,
        32,
        &mut ledger(),
        CsgControl {
            deadline: Some(Instant::now()),
            ..control
        },
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::DeadlineExceeded);
}

#[test]
fn decomposition_validates_caps_before_billing_geometry() {
    let source = bracket();
    for (hulls, concavity, resolution) in [
        (0, 0.01, 4),
        (33, 0.01, 4),
        (4, 0.01, 3),
        (4, 0.01, 33),
        (4, 0.0, 4),
        (4, f64::NAN, 4),
    ] {
        let mut ledger = ledger();
        let error = convex_decomposition(
            &source,
            hulls,
            concavity,
            resolution,
            &mut ledger,
            CsgControl::default(),
        )
        .unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert_eq!(ledger.usage().triangles, 0);
    }
}

#[test]
fn collision_edges_participate_in_reference_and_cycle_checks() {
    let mut doc = json!({
        "schema_version":1,
        "defs":{
            "body":{"op":"box","size":[1,1,1]},
            "assembly":{"op":"group","children":[{"source":"body","collision":"proxy"}]}
        },
        "roots":[{"source":"assembly"}]
    });
    assert_eq!(
        compile_json(&doc).unwrap_err().kind,
        ModelErrorKind::UnknownReference
    );
    doc["defs"]["proxy"] = json!({"op":"collision_proxy","source":"assembly","kind":"box"});
    assert_eq!(
        compile_json(&doc).unwrap_err().kind,
        ModelErrorKind::CycleDetected
    );
}
