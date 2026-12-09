//! Synthetic asset stress tests at the public facade boundaries.
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg(all(
    feature = "model-csg",
    feature = "export-gltf",
    feature = "export-usd",
    feature = "format-gltf",
    feature = "format-obj",
    feature = "format-ply",
    feature = "format-stl",
    feature = "format-usd",
    feature = "eval",
    feature = "image-codec",
    feature = "postprocess"
))]

use baozi::eval::audit::{AuditConfig, AuditReport, audit_scene};
use baozi::eval::preview::{
    CoverageReport, PreviewConfig, PreviewError, PreviewMode, render_scene_preview,
};
use baozi::model as baozi_model;
use baozi::scene::{
    AttributeDomain, AuthoredTransform, Axis, FrontFaceWinding, Handedness, LogicalMesh, Mat4,
    Node, Primitive, SceneSpace, TexcoordChannel, TexcoordValues, TopologyKind, UvOrigin,
    ValidationError,
};
use baozi::{Scene, Vec3};
use baozi_model::csg::CsgControl;
use baozi_model::external::{MemoryAssetResolver, NoopAssetResolver};
use baozi_model::recipe::{InstanceNode, NodeDef};
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, RecipeBuilder,
    compile_recipe,
};

const POINTS: [[f32; 3]; 4] = [[0., 0., 0.], [1., 0., 0.], [0., 2., 0.], [0., 0., 3.]];
const FACES: [u32; 12] = [0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3];
const UVS: [[f32; 2]; 4] = [[0.125, 0.25], [0.25, 0.5], [0.5, 0.75], [0.75, 0.875]];

fn triangles(points: &[[f32; 3]], indices: &[u32]) -> Primitive {
    let mut primitive = Primitive::new(TopologyKind::Triangles, points.to_vec().into());
    primitive.indices = Some(indices.to_vec());
    primitive
}

fn uv_channel(rows: Vec<[f32; 2]>) -> TexcoordChannel {
    TexcoordChannel::new(AttributeDomain::Vertex, TexcoordValues::Vec2(rows))
}

fn placed_scene(name: &str, primitives: Vec<Primitive>) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mesh = scene.add_mesh(LogicalMesh::new(primitives));
    let mut node = Node::new();
    node.name = Some(name.into());
    let owner = scene.add_root_node(node);
    scene.add_mesh_instance(owner, mesh).unwrap();
    scene
}

fn tetrahedron() -> Scene {
    placed_scene("tetrahedron", vec![triangles(&POINTS, &FACES)])
}

fn external(scene: Scene, solid: bool) -> Result<CompiledModel, ModelError> {
    let logical_ref = "adversarial-asset".to_owned();
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert(&logical_ref, scene);
    let node = if solid {
        NodeDef::ExternalSolid {
            logical_ref,
            node_filter: None,
            material: None,
        }
    } else {
        NodeDef::ExternalPart { logical_ref }
    };
    let recipe = RecipeBuilder::new()
        .define("part", node)
        .root(InstanceNode::new("part"))
        .build()
        .unwrap();
    compile_recipe(
        &recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut resolver,
        CsgControl::default(),
    )
}

fn roundtrip(name: &str, scene: &Scene, case: &str) -> Scene {
    let (bytes, _) = baozi::export_bytes(name, scene)
        .unwrap_or_else(|error| panic!("{case}: export {name}: {error}"));
    let imported = baozi::load_bytes(name, &bytes)
        .unwrap_or_else(|error| panic!("{case}: import {name}: {error}"));
    imported
        .scene
        .validate()
        .unwrap_or_else(|error| panic!("{case}: {error}"));
    imported.scene
}

fn audit(scene: &Scene) -> AuditReport {
    audit_scene(scene, &AuditConfig::default(), None, None).unwrap()
}

fn preview_config(mode: PreviewMode) -> PreviewConfig {
    PreviewConfig::default()
        .with_width(96)
        .with_height(96)
        .with_mode(mode)
        .with_show_grid(false)
        .with_show_overlay(false)
}

fn preview(scene: &Scene, mode: PreviewMode, case: &str) -> CoverageReport {
    render_scene_preview(scene, &preview_config(mode), None)
        .unwrap_or_else(|error| panic!("{case} ({mode:?}): {error}"))
        .report
        .coverage
}

fn assert_closed(report: &AuditReport, case: &str) {
    assert_eq!(report.error_count(), 0, "{case}: {:?}", report.findings);
    let metrics = &report.metrics;
    assert!(metrics.is_watertight, "{case}: {metrics:?}");
    assert_eq!(metrics.boundary_edges, 0, "{case}: {metrics:?}");
    assert_eq!(metrics.non_manifold_edges, 0, "{case}: {metrics:?}");
    assert_eq!(metrics.non_manifold_vertices, 0, "{case}: {metrics:?}");
    assert_eq!(metrics.inconsistent_winding_edges, 0, "{case}: {metrics:?}");
}

fn assert_volume(scene: &Scene, volume: f64, case: &str) {
    let report = audit(scene);
    assert_closed(&report, case);
    assert!(
        (report.metrics.signed_volume - volume).abs() < 1e-6,
        "{case}: {:?}",
        report.metrics
    );
}

fn assert_tetrahedron_uvs(scene: &Scene, case: &str) {
    assert_eq!(scene.space.uv_origin, Some(UvOrigin::TopLeft), "{case}");
    let worlds = scene.compute_world_transforms();
    let mut corner_counts = [0; 4];
    for placement in scene.placements(&worlds) {
        for primitive in &scene[placement.mesh].primitives {
            for face in 0..primitive.face_count() {
                let uv = primitive.texcoord(0).expect("tetrahedron UV0");
                let TexcoordValues::Vec2(rows) = &uv.values else {
                    panic!("{case}: expected UV pairs")
                };
                for corner in primitive.triangle_corners(face).unwrap() {
                    let vertex = primitive.vertex_index(corner);
                    let local = primitive.positions.get_f64(vertex);
                    let point = placement.transform.transform_point3_f64(local);
                    let index = POINTS
                        .iter()
                        .position(|expected| {
                            point
                                .into_iter()
                                .zip(expected)
                                .all(|(a, b)| (a - f64::from(*b)).abs() < 1e-6)
                        })
                        .unwrap_or_else(|| panic!("{case}: unexpected placed vertex {point:?}"));
                    corner_counts[index] += 1;
                    let index_in_uv = match uv.domain {
                        AttributeDomain::Vertex => vertex,
                        AttributeDomain::Corner => corner,
                        AttributeDomain::Face => {
                            panic!("{case}: UV0 lost its per-corner variation")
                        }
                        _ => panic!("{case}: unexpected UV0 domain"),
                    };
                    assert_eq!(rows[index_in_uv], UVS[index], "{case}: vertex {index}");
                }
            }
        }
    }
    assert_eq!(corner_counts, [3; 4], "{case}");
}

#[test]
fn every_coordinate_convention_preserves_solid_and_glb_uvs() {
    use Axis::{NegX, NegY, NegZ, PosX, PosY, PosZ};

    // Right, up and front in authored coordinates. The physical shape is identical in every row.
    for (right, up, front) in [
        (NegY, PosX, PosZ),
        (PosY, NegX, PosZ),
        (PosX, PosY, PosZ),
        (NegX, NegY, PosZ),
        (PosX, PosZ, NegY),
        (NegX, NegZ, NegY),
    ] {
        for handedness in [Handedness::LeftHanded, Handedness::RightHanded] {
            for winding in [
                FrontFaceWinding::Clockwise,
                FrontFaceWinding::CounterClockwise,
            ] {
                for uv_origin in [UvOrigin::BottomLeft, UvOrigin::TopLeft] {
                    let case =
                        format!("up={up}, front={front}, {handedness}, {winding}, {uv_origin}");
                    let mut scene = tetrahedron();
                    scene.space = SceneSpace {
                        up_axis: Some(up),
                        front_axis: Some(front),
                        handedness: Some(handedness),
                        front_face_winding: Some(winding),
                        uv_origin: Some(uv_origin),
                        unit_scale_to_meters: Some(0.5),
                    };
                    let right = right.as_vec3()
                        * if handedness == Handedness::LeftHanded {
                            -1.
                        } else {
                            1.
                        };
                    let primitive = &mut scene.meshes[0].primitives[0];
                    primitive.positions = POINTS
                        .map(|[x, y, z]| {
                            ((right * x + up.as_vec3() * y + front.as_vec3() * z) * 2.).to_array()
                        })
                        .to_vec()
                        .into();
                    if winding == FrontFaceWinding::Clockwise {
                        for face in primitive.indices.as_mut().unwrap().as_chunks_mut::<3>().0 {
                            face.swap(1, 2);
                        }
                    }
                    let rows = primitive
                        .indices
                        .as_ref()
                        .unwrap()
                        .iter()
                        .map(|&i| {
                            let [u, v] = UVS[i as usize];
                            [
                                u,
                                if uv_origin == UvOrigin::BottomLeft {
                                    1. - v
                                } else {
                                    v
                                },
                            ]
                        })
                        .collect();
                    primitive.texcoords.push(TexcoordChannel::new(
                        AttributeDomain::Corner,
                        TexcoordValues::Vec2(rows),
                    ));
                    let solid_case = format!("{case}, ExternalSolid");
                    let solid = external(scene.clone(), true)
                        .unwrap_or_else(|error| panic!("{solid_case}: {error}"));
                    assert_volume(&solid.scene, 1., &solid_case);
                    assert_tetrahedron_uvs(&solid.scene, &solid_case);

                    let part_case = format!("{case}, ExternalPart");
                    let part = external(scene, false)
                        .unwrap_or_else(|error| panic!("{part_case}: {error}"));
                    let copy = roundtrip("convention.glb", &part.scene, &part_case);
                    let expected_sign = if handedness == Handedness::LeftHanded {
                        -1.
                    } else {
                        1.
                    };
                    let worlds = copy.compute_world_transforms();
                    for placement in copy.placements(&worlds) {
                        assert_eq!(
                            placement.transform.determinant3x3_f64().signum(),
                            expected_sign,
                            "{part_case}"
                        );
                    }
                    // The audit measures signed world volume. glTF flips face orientation for
                    // mirrored placements at render time, so a reflected wrapper contributes -1.
                    assert_volume(&copy, expected_sign, &part_case);
                    assert_tetrahedron_uvs(&copy, &part_case);
                }
            }
        }
    }
}

fn trs(translation: [f32; 3], scale: [f32; 3]) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: Vec3::from_array(translation),
        rotation: Default::default(),
        scale: Vec3::from_array(scale),
    }
}

fn transformed_tetrahedron(transform: AuthoredTransform, parent_scale: [f32; 3]) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut parent = Node::new();
    parent.transform = trs([0.; 3], parent_scale);
    let parent = scene.add_root_node(parent);
    let mut child = Node::new();
    child.transform = transform;
    let child = scene.add_child_node(parent, child).unwrap();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![triangles(&POINTS, &FACES)]));
    scene.add_mesh_instance(child, mesh).unwrap();
    scene
}

#[test]
fn mirrored_nested_and_sheared_transforms_keep_solid_orientation() {
    for (case, transform, parent_scale, volume, reflected) in [
        (
            "odd reflection",
            trs([0.; 3], [-1., 2., 1.]),
            [1.; 3],
            2.,
            4,
        ),
        (
            "double reflection",
            trs([0.; 3], [-1., -1., 1.]),
            [1.; 3],
            1.,
            0,
        ),
        ("triple reflection", trs([0.; 3], [-1.; 3]), [1.; 3], 1., 4),
        (
            "nested reflection",
            trs([0.; 3], [-1., 1., 1.]),
            [-1., 1., 1.],
            1.,
            0,
        ),
        (
            "shear",
            AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
                [1., 0., 0., 0.],
                [0.5, 1., 0., 0.],
                [0., 0.25, 1., 0.],
                [0., 0., 0., 1.],
            ])),
            [1.; 3],
            1.,
            0,
        ),
    ] {
        let scene = transformed_tetrahedron(transform, parent_scale);
        let report = audit(&scene);
        assert_eq!(report.error_count(), 0, "{case}: {:?}", report.findings);
        assert!(report.metrics.is_watertight, "{case}: {:?}", report.metrics);
        let coverage = preview(&scene, PreviewMode::Normals, case);
        assert_eq!(coverage.rendered_triangles, 4, "{case}: {coverage:?}");
        assert_eq!(coverage.reflected_faces, reflected, "{case}: {coverage:?}");
        assert!(coverage.covered_pixel_count > 0, "{case}: {coverage:?}");
        assert_eq!(
            coverage.skipped_degenerate_triangles, 0,
            "{case}: {coverage:?}"
        );
        let compiled = external(scene, true).unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_volume(&compiled.scene, volume, case);
    }
}

#[test]
fn odd_reflection_tetrahedron_preview_has_no_backfacing_pixels() {
    let scene = transformed_tetrahedron(trs([0.; 3], [-1., 2., 1.]), [1.; 3]);
    let coverage = preview(&scene, PreviewMode::Normals, "odd reflection");
    assert_eq!(coverage.backfacing_pixel_count, 0, "{coverage:?}");
}

#[test]
fn zero_scale_hidden_node_is_ignored_and_active_node_is_diagnosed() {
    let mut scene = tetrahedron();
    let mut collapsed = Node::new();
    collapsed.name = Some("collapsed".into());
    collapsed.transform = trs([4., 0., 0.], [0.; 3]);
    collapsed.visible = false;
    let collapsed = scene.add_root_node(collapsed);
    scene
        .add_mesh_instance(collapsed, scene.mesh_instances[0].mesh)
        .unwrap();
    let report = audit(&scene);
    assert_eq!(report.error_count(), 0, "{:?}", report.findings);
    let coverage = preview(&scene, PreviewMode::Clay, "hidden zero scale");
    assert_eq!(coverage.hidden_instances, 1, "{coverage:?}");
    assert_eq!(coverage.rendered_instances, 1, "{coverage:?}");
    assert_eq!(coverage.rendered_triangles, 4, "{coverage:?}");
    assert_volume(
        &external(scene.clone(), true).unwrap().scene,
        1.,
        "hidden zero scale",
    );

    scene[collapsed].visible = true;
    let error = external(scene, true).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::SingularTransform, "{error}");
    assert_eq!(error.node.as_deref(), Some("collapsed"), "{error}");
}

fn non_manifold(scene: Scene, node: &str, detail: &str) {
    let error = external(scene, true).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::NonManifoldInput, "{error}");
    assert_eq!(error.node.as_deref(), Some(node), "{error}");
    assert!(error.message.contains("external primitive 0"), "{error}");
    assert!(error.message.contains(detail), "{error}");
}

#[test]
fn three_face_edge_and_pinched_vertex_are_reported_and_rejected() {
    let edge = placed_scene(
        "three-face-edge",
        vec![triangles(
            &[
                [0., 0., 0.],
                [1., 0., 0.],
                [0., 1., 0.],
                [0., 0., 1.],
                [0., -1., 0.],
            ],
            &[0, 1, 2, 1, 0, 3, 0, 1, 4],
        )],
    );
    let report = audit(&edge);
    assert_eq!(report.error_count(), 0, "{:?}", report.findings);
    assert_eq!(report.metrics.non_manifold_edges, 1, "{:?}", report.metrics);
    assert!(!report.metrics.is_watertight);
    assert_soup_preview(&edge, "three-face-edge", 3);
    non_manifold(edge, "three-face-edge", "3 incidences");

    let mut points = POINTS.to_vec();
    points.extend(POINTS[1..].iter().map(|p| p.map(|v| -v)));
    let mut faces = FACES.to_vec();
    for triangle in FACES.as_chunks::<3>().0 {
        let map = |index| if index == 0 { 0 } else { index + 3 };
        faces.extend([map(triangle[0]), map(triangle[2]), map(triangle[1])]);
    }
    let pinch = placed_scene("pinch", vec![triangles(&points, &faces)]);
    let report = audit(&pinch);
    assert_eq!(report.error_count(), 0, "{:?}", report.findings);
    assert_eq!(report.metrics.boundary_edges, 0, "{:?}", report.metrics);
    assert_eq!(report.metrics.non_manifold_edges, 0, "{:?}", report.metrics);
    assert_eq!(
        report.metrics.non_manifold_vertices, 1,
        "{:?}",
        report.metrics
    );
    assert!(!report.metrics.is_watertight);
    assert_soup_preview(&pinch, "pinch", 8);
    non_manifold(pinch, "pinch", "disconnected face fans");
}

#[test]
fn t_junction_crack_duplicate_faces_and_inverted_winding_are_measured() {
    let crack = placed_scene(
        "t-junction",
        vec![triangles(
            &[
                [0., 0., 0.],
                [2., 0., 0.],
                [0., 1., 0.],
                [0., -1., 0.],
                [1., 0., 0.],
            ],
            &[0, 1, 2, 0, 3, 4, 4, 3, 1],
        )],
    );
    let report = audit(&crack);
    assert_eq!(report.error_count(), 0, "{:?}", report.findings);
    assert_eq!(report.metrics.boundary_edges, 7, "{:?}", report.metrics);
    assert!(!report.metrics.is_watertight);
    assert_soup_preview(&crack, "t-junction", 3);
    non_manifold(crack, "t-junction", "1 incidences");

    let duplicate = placed_scene("duplicate", vec![triangles(&POINTS, &[0, 2, 1, 2, 1, 0])]);
    let report = audit(&duplicate);
    assert_eq!(report.error_count(), 0, "{:?}", report.findings);
    assert_eq!(
        report.metrics.duplicate_triangles, 1,
        "{:?}",
        report.metrics
    );
    assert!(!report.metrics.is_watertight);
    assert_soup_preview(&duplicate, "duplicate", 2);

    let mut inverted = FACES;
    inverted.swap(1, 2);
    let shell = placed_scene("inverted-face", vec![triangles(&POINTS, &inverted)]);
    let report = audit(&shell);
    assert_eq!(report.error_count(), 0, "{:?}", report.findings);
    assert_eq!(
        report.metrics.inconsistent_winding_edges, 3,
        "{:?}",
        report.metrics
    );
    assert_soup_preview(&shell, "inverted-face", 4);
    non_manifold(shell, "inverted-face", "oppositely oriented");
}

fn polygon(points: &[[f32; 3]], indices: &[u32], sizes: &[u32]) -> Primitive {
    let mut primitive = Primitive::new(TopologyKind::Polygons, points.to_vec().into());
    primitive.indices = Some(indices.to_vec());
    primitive.polygon_face_sizes = Some(sizes.to_vec());
    primitive
}

const PREVIEW_MODES: [PreviewMode; 4] = [
    PreviewMode::Clay,
    PreviewMode::Normals,
    PreviewMode::Wireframe,
    PreviewMode::Meshlets,
];

fn assert_soup_preview(scene: &Scene, case: &str, triangles: usize) {
    for mode in PREVIEW_MODES {
        let coverage = preview(scene, mode, case);
        assert_eq!(
            coverage.rendered_triangles, triangles,
            "{case} {mode:?}: {coverage:?}"
        );
        assert_eq!(
            coverage.skipped_degenerate_triangles, 0,
            "{case} {mode:?}: {coverage:?}"
        );
        assert!(
            coverage.covered_pixel_count > 0,
            "{case} {mode:?}: {coverage:?}"
        );
    }
}

#[test]
fn mixed_decorative_topology_reports_unrendered_and_degenerate_geometry() {
    let points = Primitive::new(
        TopologyKind::Points,
        vec![[0., 0., 0.], [1., 1., 0.]].into(),
    );
    let lines = Primitive::new(TopologyKind::Lines, POINTS.to_vec().into());
    let concave = polygon(
        &[
            [0., 0., 0.],
            [2., 0., 0.],
            [2., 1., 0.],
            [1., 1., 0.],
            [1., 2., 0.],
            [0., 2., 0.],
        ],
        &[0, 1, 2, 3, 4, 5],
        &[6],
    );
    // The polygon ring uses four faces around an empty center, with an explicit inner boundary.
    let ring = polygon(
        &[
            [3., 0., 0.],
            [6., 0., 0.],
            [6., 3., 0.],
            [3., 3., 0.],
            [4., 1., 0.],
            [5., 1., 0.],
            [5., 2., 0.],
            [4., 2., 0.],
        ],
        &[0, 1, 5, 4, 1, 2, 6, 5, 2, 3, 7, 6, 3, 0, 4, 7],
        &[4; 4],
    );
    let soup = triangles(
        &[
            [0., 0., 2.],
            [2., 0., 2.],
            [3., 0., 2.],
            [1., 0.00001, 2.],
            [3., 1., 2.],
        ],
        &[0, 1, 2, 0, 1, 3],
    );
    let scene = placed_scene("decorative", vec![points, lines, concave, ring, soup]);
    let report = audit(&scene);
    assert_eq!(report.error_count(), 0, "{:?}", report.findings);
    assert_eq!(report.metrics.stored_vertices, 25, "{:?}", report.metrics);
    assert_eq!(
        report.metrics.degenerate_triangles, 1,
        "{:?}",
        report.metrics
    );
    assert_eq!(report.metrics.non_manifold_edges, 0, "{:?}", report.metrics);
    assert!(!report.metrics.is_watertight);
    for mode in PREVIEW_MODES {
        let coverage = preview(&scene, mode, "mixed decorative topology");
        assert_eq!(coverage.unrendered_points, 2, "{mode:?}: {coverage:?}");
        assert_eq!(
            coverage.unrendered_line_segments, 2,
            "{mode:?}: {coverage:?}"
        );
        assert_eq!(
            coverage.skipped_degenerate_triangles, 1,
            "{mode:?}: {coverage:?}"
        );
        assert_eq!(coverage.skipped_polygon_faces, 1, "{mode:?}: {coverage:?}");
        assert_eq!(coverage.rendered_triangles, 9, "{mode:?}: {coverage:?}");
        assert!(coverage.covered_pixel_count > 0, "{mode:?}: {coverage:?}");
    }
    let part = external(scene.clone(), false).unwrap();
    part.scene.validate().unwrap();
    assert_eq!(part.scene.meshes.len(), 1);
    assert_eq!(part.scene.mesh_instances.len(), 1);
    let mut expected = scene.meshes[0].primitives.clone();
    for primitive in &mut expected {
        // Modeling widens external positions before composing their placement transforms.
        primitive.positions = std::mem::take(&mut primitive.positions)
            .into_f64_vec()
            .into();
    }
    assert_eq!(part.scene.meshes[0].primitives, expected);
    non_manifold(scene, "decorative", "polygonal surface primitives");
}

fn nonfinite_scene(attribute: &str, value: f32) -> Scene {
    let mut primitive = triangles(&POINTS, &FACES);
    if attribute == "positions" {
        let mut points = POINTS;
        points[1][0] = value;
        primitive.positions = points.to_vec().into();
    } else {
        let mut uvs = UVS;
        uvs[1][0] = value;
        primitive.texcoords.push(uv_channel(uvs.to_vec()));
    }
    placed_scene("nonfinite-tetrahedron", vec![primitive])
}

#[test]
fn nonfinite_positions_and_uvs_are_reported_without_panics() {
    for attribute in ["positions", "texture coordinates"] {
        for value in [f32::NAN, f32::INFINITY] {
            let scene = nonfinite_scene(attribute, value);
            assert!(
                matches!(scene.validate(), Err(ValidationError::NonFiniteValue(field)) if field == attribute)
            );
            let report = audit(&scene);
            assert_eq!(
                report.error_count(),
                1,
                "{attribute}={value}: {:?}",
                report.findings
            );
            assert!(
                report
                    .findings
                    .iter()
                    .any(|finding| finding.code == "scene.invalid"
                        && finding.message.contains(attribute)),
                "{:?}",
                report.findings
            );
            for mode in PREVIEW_MODES {
                if attribute == "positions" {
                    let error =
                        render_scene_preview(&scene, &preview_config(mode), None).unwrap_err();
                    assert!(
                        matches!(error, PreviewError::Eval(baozi::EvalError::NonFinite(_))),
                        "{mode:?}: {error}"
                    );
                } else {
                    // The diagnostic modes consume geometry only, even when UV validation fails.
                    assert_eq!(preview(&scene, mode, "nonfinite UVs").rendered_triangles, 4);
                }
            }
            let error = external(scene, true).unwrap_err();
            assert_eq!(error.kind, ModelErrorKind::ExternalAssetError, "{error}");
            assert!(error.message.contains(attribute), "{error}");
        }
    }
}

#[test]
fn external_solid_identifies_the_nonfinite_node_and_primitive() {
    for attribute in ["positions", "texture coordinates"] {
        for value in [f32::NAN, f32::INFINITY] {
            let error = external(nonfinite_scene(attribute, value), true).unwrap_err();
            assert_eq!(
                error.node.as_deref(),
                Some("nonfinite-tetrahedron"),
                "{attribute}={value}: {error}"
            );
            assert!(
                error.message.contains("external primitive 0"),
                "{attribute}={value}: {error}"
            );
        }
    }
}

fn encoded_image(bytes: Vec<u8>, media_type: &str) -> baozi::scene::ImageData {
    baozi::scene::ImageData::Encoded {
        bytes: bytes.into(),
        media_type: Some(media_type.into()),
        uri: None,
    }
}

fn png_pixel(color: png::ColorType, depth: png::BitDepth, pixel: &[u8]) -> baozi::scene::ImageData {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(color);
    encoder.set_depth(depth);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(pixel).unwrap();
    writer.finish().unwrap();
    encoded_image(bytes, "image/png")
}

fn texture(scene: &mut Scene, data: baozi::scene::ImageData) -> baozi::scene::TextureId {
    use baozi::scene::{Image, Texture};
    let image = scene.add_image(Image::new(data));
    scene.add_texture(Texture::new(image))
}

fn texture_fixture() -> Scene {
    use baozi::scene::{
        AlphaMode, BlendMode, Material, PbrMetallicRoughness, ShadingModel, TextureBinding,
        TextureRole, ToonFactors, TypedAttribute, Vec2,
    };
    use png::{BitDepth, ColorType};

    let mut primitive = triangles(&POINTS[..3], &[0, 1, 2]);
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0., 0., 1.]; 3],
    ));
    primitive.texcoords = vec![
        uv_channel(vec![[0., 0.], [1., 0.], [0., 1.]]),
        uv_channel(vec![[0., 0.], [0., 1.], [1., 0.]]),
    ];
    let mut scene = placed_scene("multi-uv", vec![primitive.clone(), primitive]);
    let color = texture(
        &mut scene,
        png_pixel(ColorType::Rgba, BitDepth::Eight, &[255, 32, 16, 192]),
    );
    let ao = texture(
        &mut scene,
        png_pixel(ColorType::Grayscale, BitDepth::Eight, &[112]),
    );
    let mr = texture(
        &mut scene,
        png_pixel(ColorType::Rgb, BitDepth::Eight, &[11, 64, 203]),
    );
    let normal = texture(
        &mut scene,
        png_pixel(ColorType::Rgb, BitDepth::Sixteen, &[128, 0, 60, 0, 250, 0]),
    );
    let mut normal = TextureBinding::new(TextureRole::Normal, normal);
    normal.uv_set = 1;
    normal.transform.offset = Vec2::new(0.125, 0.25);
    normal.transform.rotation = std::f32::consts::FRAC_PI_2;
    normal.transform.scale = Vec2::new(2., 0.5);
    let mut mask = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
    mask.name = Some("mask".into());
    mask.alpha_mode = AlphaMode::Mask { cutoff: 0.4 };
    mask.bindings = vec![
        TextureBinding::new(TextureRole::BaseColor, color),
        TextureBinding::new(TextureRole::Occlusion, ao),
        TextureBinding::new(TextureRole::MetallicRoughness, mr),
        normal,
    ];
    let mut blend = mask.clone();
    blend.name = Some("blend".into());
    blend.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    blend.double_sided = true;
    for (index, material) in [mask, blend].into_iter().enumerate() {
        let id = scene.add_material(material);
        scene.meshes[0].primitives[index].material = Some(id);
    }

    let mut toon = Material::default();
    toon.shading_model = ShadingModel::Toon;
    let mut factors = ToonFactors::default();
    factors.shade_color = [0.3, 0.45, 0.6];
    factors.shading_shift = -0.2;
    factors.rim_fresnel_power = 2.;
    toon.toon = Some(factors);
    scene.add_material(toon);
    let mut unlit = Material::default();
    unlit.shading_model = ShadingModel::Unlit;
    scene.add_material(unlit);
    scene
}

fn decode_pixel(scene: &Scene, texture: baozi::scene::TextureId) -> [u8; 4] {
    use baozi::image_codec::{DecodeLimits, decode_image_rgba8};
    let decoded = decode_image_rgba8(
        &scene[scene[texture].image],
        DecodeLimits::default(),
        &baozi::CancellationToken::new(),
    )
    .unwrap();
    assert_eq!((decoded.width, decoded.height), (1, 1));
    decoded.bytes.as_ref().try_into().unwrap()
}

#[test]
fn engine_texture_packing_is_pixel_exact_and_uses_the_normal_uv_frame() {
    use baozi::eval::audit::AuditTarget;
    use baozi::image_codec::{FlipNormalGreen, PackPbrChannels};
    use baozi::postprocess::{BakeTextureTransforms, GenerateBakedTextureTangents, Pipeline};
    use baozi::scene::{TangentBasis, TextureChannelSwizzle as Swizzle, TextureRole::*};

    let source = texture_fixture();
    let source_material = &source.materials[0];
    let original_normal = source_material.binding(Normal).unwrap();
    let original_color = source_material.binding(BaseColor).unwrap();
    let original_uvs = &source.meshes[0].primitives[0].texcoords;
    assert_eq!(
        decode_pixel(&source, original_normal.texture),
        [128, 60, 249, 255]
    );
    assert_eq!(
        decode_pixel(&source, original_color.texture),
        [255, 32, 16, 192]
    );
    for (target, pack, primary, secondary, swizzles, pixels) in [
        (
            AuditTarget::Bevy,
            PackPbrChannels::orm(),
            MetallicRoughness,
            Occlusion,
            [Swizzle::BLUE_GREEN, Swizzle::RED],
            [112, 64, 203, 255],
        ),
        (
            AuditTarget::Unity,
            PackPbrChannels::unity_metallic_smoothness(),
            Metallic,
            Glossiness,
            [Swizzle::RED, Swizzle::ALPHA],
            [203, 0, 0, 191],
        ),
    ] {
        let mut scene = source.clone();
        Pipeline::new()
            .with(pack)
            .with(FlipNormalGreen::new())
            .with(BakeTextureTransforms)
            .with(GenerateBakedTextureTangents)
            .run(&mut scene)
            .unwrap();
        scene.validate().unwrap();
        let packed = scene.materials[0].binding(primary).unwrap().texture;
        assert_eq!(scene.images.len(), source.images.len() + 1, "{target:?}");
        assert_eq!(decode_pixel(&scene, packed), pixels, "{target:?}");
        assert_eq!(
            decode_pixel(&scene, original_normal.texture),
            [128, 195, 249, 255],
            "{target:?}"
        );
        for index in 0..2 {
            let material = &scene.materials[index];
            let a = material.binding(primary).unwrap();
            let b = material.binding(secondary).unwrap();
            assert_eq!((a.texture, b.texture), (packed, packed), "{target:?}");
            assert_eq!([a.swizzle, b.swizzle], swizzles, "{target:?}");
            assert_eq!(material.binding(BaseColor), Some(original_color));
            assert_eq!(material.alpha_mode, source.materials[index].alpha_mode);
            assert_eq!(material.double_sided, source.materials[index].double_sided);
            let normal = material.binding(Normal).unwrap();
            assert_eq!(normal.transform, Default::default());
            let primitive = &scene.meshes[0].primitives[index];
            assert_eq!(&primitive.texcoords[0], &original_uvs[0]);
            assert_eq!(normal.uv_set, 1);
            let normal_uvs = primitive.texcoord(normal.uv_set).unwrap();
            let TexcoordValues::Vec2(authored) = &original_uvs[1].values else {
                panic!("authored UV1")
            };
            let TexcoordValues::Vec2(baked) = &normal_uvs.values else {
                panic!("baked normal UV")
            };
            assert_eq!(normal_uvs.domain, AttributeDomain::Vertex);
            assert_eq!(baked.len(), 3);
            for (&uv, &actual) in authored.iter().zip(baked) {
                let expected = original_normal.transform.apply(uv.into()).to_array();
                assert!(
                    actual
                        .into_iter()
                        .zip(expected)
                        .all(|(a, b)| (a - b).abs() < 1e-6),
                    "{target:?}: {actual:?} != {expected:?}"
                );
            }
            let tangent = primitive
                .tangents
                .as_ref()
                .expect("normal map tangent frame");
            assert_eq!(tangent.basis, TangentBasis::MikkTSpace(normal.uv_set));
            assert_eq!(tangent.values.len(), 3);
            for &[x, y, z, w] in &tangent.values {
                assert!(
                    (x + 1.).abs() < 1e-6 && y.abs() < 1e-6 && z.abs() < 1e-6,
                    "{target:?}: {tangent:?}"
                );
                assert!(matches!(w, -1. | 1.), "{target:?}: {tangent:?}");
            }
        }
        assert_eq!(scene.materials[2..], source.materials[2..]);
        let report = audit_scene(&scene, &AuditConfig::for_target(target), None, None).unwrap();
        assert_eq!(report.error_count(), 0, "{target:?}: {:?}", report.findings);
        assert_eq!(
            preview(&scene, PreviewMode::Clay, "engine texture fixture").rendered_triangles,
            2
        );
    }
}

#[test]
fn corrupt_png_and_unsupported_texture_sources_have_distinct_failure_modes() {
    use baozi::image_codec::{FlipNormalGreen, PackPbrChannels};
    use baozi::postprocess::{PassContext, PostProcessErrorKind, PostProcessPass};
    use baozi::scene::{ImageData, TextureRole};

    for (label, data) in [
        (
            "URI-only",
            ImageData::External {
                uri: "unavailable.png".into(),
                media_type: Some("image/png".into()),
            },
        ),
        (
            "KTX2",
            encoded_image(b"\xabKTX 20\xbb\r\n\x1a\n".to_vec(), "image/ktx2"),
        ),
        (
            "corrupt PNG",
            encoded_image(b"\x89PNG\r\n\x1a\ntruncated".to_vec(), "image/png"),
        ),
    ] {
        for (pass, role, skip_code) in [
            (
                &PackPbrChannels::orm() as &dyn PostProcessPass,
                TextureRole::MetallicRoughness,
                "image.pbr_pack_skipped_unsupported",
            ),
            (
                &PackPbrChannels::unity_metallic_smoothness(),
                TextureRole::MetallicRoughness,
                "image.pbr_pack_skipped_unsupported",
            ),
            (
                &FlipNormalGreen::new(),
                TextureRole::Normal,
                "image.normal_flip_skipped_unsupported",
            ),
        ] {
            let mut scene = texture_fixture();
            let replacement = texture(&mut scene, data.clone());
            // A valid material precedes the hostile source, exercising transactional failure.
            let binding = scene.materials[1]
                .bindings
                .iter_mut()
                .find(|binding| binding.role == role)
                .unwrap();
            binding.texture = replacement;
            let before = scene.clone();
            let mut context = PassContext::default();
            let result = pass.run(&mut scene, &mut context);
            if label == "corrupt PNG" {
                let error = result.unwrap_err();
                assert!(
                    matches!(error.kind(), PostProcessErrorKind::Invalid(_)),
                    "{}: {error}",
                    pass.name()
                );
                assert!(
                    error.to_string().contains("PNG"),
                    "{}: {error}",
                    pass.name()
                );
                assert_eq!(scene, before, "{}: partial update", pass.name());
            } else {
                result.unwrap_or_else(|error| panic!("{label}, {}: {error}", pass.name()));
                assert_eq!(
                    context
                        .diagnostics()
                        .iter()
                        .filter(|item| item.code == skip_code)
                        .count(),
                    1,
                    "{label}, {}: {:?}",
                    pass.name(),
                    context.diagnostics()
                );
                assert_eq!(&scene[replacement], &before[replacement]);
                assert_eq!(
                    scene[scene[replacement].image],
                    before[before[replacement].image]
                );
                assert_eq!(
                    scene.materials[1].binding(role),
                    before.materials[1].binding(role)
                );
            }
            let report = audit(&scene);
            assert_eq!(report.error_count(), 0, "{label}: {:?}", report.findings);
            let image = &report.images[scene[replacement].image.index()];
            assert_eq!(image.is_external_uri, label == "URI-only");
            assert_eq!(image.is_ktx2, label == "KTX2");
            assert_eq!(
                preview(&scene, PreviewMode::Normals, label).rendered_triangles,
                2
            );
        }
    }
}

#[test]
fn glb_preserves_texture_transform_on_uv1_and_alpha_modes() {
    use baozi::scene::TextureRole::{BaseColor, Normal};

    let mut scene = texture_fixture();
    scene.materials.truncate(2);
    baozi::postprocess::Pipeline::new()
        .with(baozi::image_codec::PackPbrChannels::orm())
        .run(&mut scene)
        .unwrap();
    let copy = roundtrip("multi-uv.glb", &scene, "KHR_texture_transform");
    for material in &copy.materials {
        let source = scene
            .materials
            .iter()
            .find(|source| source.name == material.name)
            .unwrap();
        assert_eq!(material.alpha_mode, source.alpha_mode);
        assert_eq!(material.double_sided, source.double_sided);
        assert_eq!(material.binding(BaseColor).unwrap().uv_set, 0);
        let normal = material.binding(Normal).unwrap();
        assert_eq!(normal.uv_set, 1);
        assert_eq!(normal.transform, source.binding(Normal).unwrap().transform);
    }
    assert_eq!(copy.materials.len(), 2);
    assert_eq!(copy.meshes[0].primitives.len(), 2);
    assert!(
        copy.meshes[0]
            .primitives
            .iter()
            .all(|primitive| primitive.texcoords.len() == 2)
    );
}

#[test]
fn skinned_morph_samples_and_eight_influences_survive_glb() {
    use baozi::eval::audit::audit_scene_at_pose;
    use baozi::eval::preview::render_pose_preview;
    use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
    use baozi::scene::{
        AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
        InfluenceRows, MorphDelta, MorphTargetDeltas, MorphTargetInfo, Skin,
    };

    let mut scene = tetrahedron();
    let mut joints = Vec::new();
    for index in 0..8 {
        let mut joint = Node::new();
        joint.name = Some(format!("joint-{index}"));
        joints.push(scene.add_root_node(joint));
    }
    let skin = scene.add_skin(Skin::new(joints.clone(), vec![Mat4::IDENTITY; 8]));
    let instance = scene.mesh_instances_iter().next().unwrap().0;
    scene[instance].skin = Some(skin);
    let mesh = &mut scene.meshes[0];
    mesh.morph_targets
        .push(MorphTargetInfo::default().with_name(Some("rise".into())));
    mesh.default_morph_weights.push(0.);
    mesh.primitives[0].morph_deltas.push(
        MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(vec![[0., 2., 0.]; 4]))),
    );
    mesh.primitives[0].influences = Some(InfluenceRows::new(
        vec![0, 8, 16, 24, 32],
        (0..8).cycle().take(32).collect(),
        vec![0.125; 32],
    ));
    let empty = scene.add_animation(AnimationClip::new(0., vec![]));
    let motion = scene.add_animation(AnimationClip::new(
        1.,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(joints[7]),
                AnimationInterpolation::Step,
                vec![0.25],
                AnimationValues::Vec3(vec![[2., 0., 0.]]),
            ),
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(joints[0]),
                AnimationInterpolation::Step,
                vec![0., 1.],
                AnimationValues::Vec3(vec![[0.; 3], [0., 0., 4.]]),
            ),
            AnimationChannel::new(
                AnimationTarget::MeshInstanceMorphWeights(instance),
                AnimationInterpolation::CubicSpline,
                vec![0., 1.],
                AnimationValues::MorphWeights {
                    target_count: 1,
                    values: vec![0., 0., 0., 0., 1., 0.],
                },
            ),
        ],
    ));
    scene.validate().unwrap();
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let config = preview_config(PreviewMode::Normals);
    let rest = preview(&scene, PreviewMode::Normals, "skinned rest pose");
    evaluator
        .evaluate_clip(&scene, empty, 0., &mut pose)
        .unwrap();
    assert_eq!(
        render_pose_preview(&scene, &pose, &config, None)
            .unwrap()
            .report
            .coverage,
        rest
    );
    let mut deformed = EvaluatedPrimitive::default();
    for (time, expected) in [(0.5, [0.25, 1., 0.]), (1., [0.25, 2., 0.5])] {
        evaluator
            .evaluate_clip(&scene, motion, time, &mut pose)
            .unwrap();
        assert_eq!(pose.skin_palette_world(skin).unwrap().len(), 8);
        assert_eq!(pose.morph_weights(instance).unwrap(), &[time as f32]);
        evaluator
            .deform_positions_f64_at(&scene, &pose, instance, 0, 0, &mut deformed)
            .unwrap();
        assert_eq!(deformed.positions_f64()[0], expected, "time {time}");
        let coverage = render_pose_preview(&scene, &pose, &config, None)
            .unwrap()
            .report
            .coverage;
        assert_eq!(coverage.rendered_triangles, 4, "time {time}: {coverage:?}");
        assert_eq!(
            coverage.bounds_min,
            Some(expected),
            "time {time}: {coverage:?}"
        );
        let report =
            audit_scene_at_pose(&scene, &pose, &AuditConfig::default(), None, None).unwrap();
        assert_closed(&report, "animated skin and morph");
        assert_eq!(
            report.metrics.bounds_min_meters,
            Some(expected),
            "time {time}: {report:?}"
        );
    }

    let (bytes, report) = baozi::export_bytes("deformed.glb", &scene).unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|item| item.code == "gltf.empty_animation")
    );
    let copy = baozi::load_bytes("deformed.glb", &bytes).unwrap().scene;
    copy.validate().unwrap();
    assert_eq!(copy.animations.len(), 1);
    assert_eq!(copy.skins[0].joints.len(), 8);
    let copy_instance = copy.mesh_instances_iter().next().unwrap().0;
    let rows = copy[copy[copy_instance].mesh].primitives[0]
        .influences
        .as_ref()
        .unwrap();
    for vertex in 0..4 {
        let (joints, weights) = rows.row(vertex).unwrap();
        let mut joint_ids = joints.to_vec();
        joint_ids.sort_unstable();
        assert_eq!(joint_ids, [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(weights, [0.125; 8]);
    }
    let mut pose = ScenePose::from_rest(&copy).unwrap();
    let clip = copy.animations_iter().next().unwrap().0;
    evaluator
        .evaluate_clip(&copy, clip, 0.5, &mut pose)
        .unwrap();
    evaluator
        .deform_positions_f64_at(&copy, &pose, copy_instance, 0, 0, &mut deformed)
        .unwrap();
    assert_eq!(deformed.positions_f64()[0], [0.25, 1., 0.]);
}

#[test]
fn negative_timestamp_is_diagnosed_by_evaluation_audit_and_glb_export() {
    use baozi::eval::{SceneEvaluator, ScenePose};
    use baozi::scene::{
        AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    };

    let mut scene = tetrahedron();
    let invalid = scene.add_animation(AnimationClip::new(
        0.,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(scene.roots[0]),
            AnimationInterpolation::Step,
            vec![-0.25],
            AnimationValues::Vec3(vec![[1., 0., 0.]]),
        )],
    ));
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let error = SceneEvaluator::new()
        .evaluate_clip(&scene, invalid, 0., &mut pose)
        .unwrap_err();
    assert!(
        matches!(
            error,
            baozi::EvalError::InvalidData("invalid animation key range")
        ),
        "{error}"
    );
    let audit = audit(&scene);
    assert_eq!(audit.error_count(), 1, "{:?}", audit.findings);
    assert!(
        audit
            .findings
            .iter()
            .any(|item| item.code == "scene.invalid" && item.message.contains("animation"))
    );
    assert_eq!(
        preview(&scene, PreviewMode::Clay, "negative timestamp rest pose").rendered_triangles,
        4
    );
    let error = baozi::export_bytes("negative-time.glb", &scene).unwrap_err();
    assert!(
        matches!(
            error.kind(),
            baozi::export::ExportErrorKind::Validation(ValidationError::InvalidAnimation(0))
        ),
        "{error}"
    );
}

#[test]
fn reflected_and_collapsed_point_placements_keep_render_coverage() {
    use baozi::eval::ScenePose;
    use baozi::eval::preview::render_pose_preview;

    let mut scene = tetrahedron();
    scene.mesh_instances[0].instance_transforms = Some(vec![
        AuthoredTransform::IDENTITY,
        trs([4., 0., 0.], [-1., 1., 1.]),
        trs([8., 0., 0.], [0.; 3]),
    ]);
    let copy = roundtrip("instancer.glb", &scene, "point placements");
    for (label, sample) in [("source", scene), ("GLB", copy)] {
        let report = audit(&sample);
        assert_eq!(report.error_count(), 0, "{label}: {:?}", report.findings);
        assert_eq!(
            report.metrics.evaluated_triangles, 12,
            "{label}: {:?}",
            report.metrics
        );
        assert_eq!(
            report.metrics.degenerate_triangles, 4,
            "{label}: {:?}",
            report.metrics
        );
        let rest = preview(&sample, PreviewMode::Normals, label);
        assert_eq!(rest.rendered_triangles, 8, "{label}: {rest:?}");
        assert_eq!(rest.rendered_instances, 2, "{label}: {rest:?}");
        assert_eq!(rest.reflected_faces, 4, "{label}: {rest:?}");
        assert_eq!(rest.skipped_degenerate_triangles, 4, "{label}: {rest:?}");
        assert_eq!(rest.backfacing_pixel_count, 0, "{label}: {rest:?}");
        assert_eq!(rest.bounds_min, Some([0., 0., 0.]), "{label}: {rest:?}");
        assert_eq!(rest.bounds_max, Some([8., 2., 3.]), "{label}: {rest:?}");
        let pose = ScenePose::from_rest(&sample).unwrap();
        let sampled =
            render_pose_preview(&sample, &pose, &preview_config(PreviewMode::Normals), None)
                .unwrap();
        assert_eq!(sampled.report.coverage, rest, "{label}");
    }
}

#[test]
fn camera_and_light_only_scene_has_empty_rest_and_pose_previews() {
    use baozi::eval::ScenePose;
    use baozi::eval::preview::render_pose_preview;
    use baozi::scene::{Camera, Light};

    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let camera = scene.add_camera(Camera::default());
    let light = scene.add_light(Light::default());
    let mut node = Node::new();
    node.cameras.push(camera);
    node.lights.push(light);
    scene.add_root_node(node);
    let copy = roundtrip("cameras-and-lights.glb", &scene, "no meshes");
    for sample in [scene, copy] {
        assert_eq!(sample.cameras.len(), 1);
        assert_eq!(sample.lights.len(), 1);
        assert!(sample.meshes.is_empty());
        let report = audit(&sample);
        assert_eq!(report.error_count(), 0, "{:?}", report.findings);
        assert_eq!(report.metrics.evaluated_triangles, 0);
        assert_eq!(report.metrics.bounds_min_meters, None);
        let rest = preview(&sample, PreviewMode::Clay, "no meshes");
        assert!(rest.is_empty_scene, "{rest:?}");
        assert_eq!(rest.covered_pixel_count, 0, "{rest:?}");
        let pose = ScenePose::from_rest(&sample).unwrap();
        let posed =
            render_pose_preview(&sample, &pose, &preview_config(PreviewMode::Clay), None).unwrap();
        assert_eq!(posed.report.coverage, rest);
    }
}

const TETRAHEDRON_OBJ: &[u8] = b"v 0 0 0\nv 1 0 0\nv 0 2 0\nv 0 0 3\n\
        vt 0.125 0.75\nvt 0.25 0.5\nvt 0.5 0.25\nvt 0.75 0.125\n\
        f 1/1 3/3 2/2\nf 1/1 2/2 4/4\nf 1/1 4/4 3/3\nf 2/2 3/3 4/4\n";

#[test]
fn obj_ply_stl_and_usda_tetrahedra_interoperate_with_glb_and_usdz() {
    use std::fmt::Write;

    let ply = b"ply\nformat ascii 1.0\nelement vertex 4\n\
        property float x\nproperty float y\nproperty float z\nelement face 4\n\
        property list uchar int vertex_indices\nend_header\n\
        0 0 0\n1 0 0\n0 2 0\n0 0 3\n3 0 2 1\n3 0 1 3\n3 0 3 2\n3 1 2 3\n";
    let usda = br#"#usda 1.0
(
    upAxis = "Y"
    metersPerUnit = 1
)
def Mesh "Tetrahedron" {
    uniform token subdivisionScheme = "none"
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 2, 0), (0, 0, 3)]
    int[] faceVertexCounts = [3, 3, 3, 3]
    int[] faceVertexIndices = [0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3]
}
"#;
    let mut stl = String::from("solid tetrahedron\n");
    for face in FACES.as_chunks::<3>().0 {
        let [a, b, c] = [face[0], face[1], face[2]].map(|i| Vec3::from_array(POINTS[i as usize]));
        let [x, y, z] = (b - a).cross(c - a).normalize_or_zero().to_array();
        writeln!(stl, "facet normal {x} {y} {z}\nouter loop").unwrap();
        for [x, y, z] in [a, b, c].map(Vec3::to_array) {
            writeln!(stl, "vertex {x} {y} {z}").unwrap();
        }
        stl.push_str("endloop\nendfacet\n");
    }
    stl.push_str("endsolid tetrahedron\n");
    let importer = baozi::Importer::default().with_mode(baozi::ImportMode::Strict);
    for (name, bytes) in [
        ("interop.obj", TETRAHEDRON_OBJ),
        ("interop.ply", ply.as_slice()),
        ("interop.stl", stl.as_bytes()),
        ("interop.usda", usda.as_slice()),
    ] {
        let scene = importer
            .read_bytes(name, bytes)
            .unwrap_or_else(|error| panic!("{name}: {error}"))
            .scene;
        scene.validate().unwrap();
        let compiled = external(scene, true).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_volume(&compiled.scene, 1., name);
        for output in ["interop.glb", "interop.usdz"] {
            let case = format!("{name} to {output}");
            let copy = roundtrip(output, &compiled.scene, &case);
            assert_volume(&copy, 1., &case);
            let report = audit(&copy);
            let mut extent = report.metrics.extents_meters.unwrap();
            extent.sort_by(f64::total_cmp);
            assert_eq!(extent, [1., 2., 3.], "{case}");
            let coverage = preview(&copy, PreviewMode::Clay, &case);
            assert_eq!(coverage.rendered_triangles, 4, "{case}: {coverage:?}");
            assert!(coverage.covered_pixel_count > 0, "{case}: {coverage:?}");
            assert_eq!(
                coverage.skipped_degenerate_triangles, 0,
                "{case}: {coverage:?}"
            );
            assert_eq!(coverage.skipped_polygon_faces, 0, "{case}: {coverage:?}");
            if name == "interop.obj" && output == "interop.glb" {
                assert_tetrahedron_uvs(&copy, &case);
            }
        }
    }
}

#[test]
fn obj_tetrahedron_glb_preview_has_no_backfacing_pixels() {
    let scene = baozi::Importer::default()
        .with_mode(baozi::ImportMode::Strict)
        .read_bytes("interop.obj", TETRAHEDRON_OBJ)
        .unwrap()
        .scene;
    let compiled = external(scene, true).unwrap();
    let copy = roundtrip("interop.glb", &compiled.scene, "interop.obj to interop.glb");
    let coverage = preview(&copy, PreviewMode::Clay, "interop.obj to interop.glb");
    assert_eq!(coverage.backfacing_pixel_count, 0, "{coverage:?}");
}

const CSG_MATERIALS: [&str; 2] = ["steel", "copper"];

fn randomized_csg_recipe(seed: u64) -> baozi_model::Recipe {
    use baozi_model::csg::BooleanOp;
    use baozi_model::material::MaterialDef;
    use baozi_model::recipe::TransformDef;
    use baozi_model::selector::FaceSelector;

    let mut state = seed ^ 0x3d18_146c_b517_2d09;
    let mut sample = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        f64::from((state >> 32) as u32) / f64::from(u32::MAX)
    };
    let [x, y, z] = std::array::from_fn(|_| 1.2 + 0.6 * sample());
    let tool = match (seed / 3) % 3 {
        0 => NodeDef::Box { size: [x, y, z] },
        1 => NodeDef::ChamferedBox {
            size: [x, y, z],
            chamfer: 0.15,
        },
        _ => NodeDef::Cylinder {
            radius_bottom: x / 2.,
            radius_top: z / 2.,
            height: y,
            segments: 12,
            circumscribed: false,
        },
    };
    let paint = |source: &str, material: &str| NodeDef::PaintMaterial {
        source: source.into(),
        material: material.into(),
        selector: FaceSelector::All,
        assertion: Default::default(),
    };
    let op = [
        BooleanOp::Union,
        BooleanOp::Difference,
        BooleanOp::Intersection,
    ][(seed % 3) as usize];
    let mut builder = RecipeBuilder::new().named(format!("csg-{seed}"));
    for (name, base_color) in CSG_MATERIALS
        .into_iter()
        .zip([[0.3, 0.4, 0.6, 1.], [0.7, 0.24, 0.1, 1.]])
    {
        builder = builder.material(name, {
            let mut material = MaterialDef::default();
            material.base_color = base_color;
            material
        });
    }
    builder
        .box_part("stock-geometry", [4.; 3])
        .define("stock", paint("stock-geometry", CSG_MATERIALS[0]))
        .define("tool-geometry", tool)
        .define("tool", paint("tool-geometry", CSG_MATERIALS[1]))
        .define(
            "placed-tool",
            NodeDef::Transform {
                source: "tool".into(),
                transform: TransformDef {
                    translate: [1.8 + 0.4 * sample(), sample() - 0.5, sample() - 0.5],
                    ..TransformDef::default()
                },
            },
        )
        .define(
            "result",
            NodeDef::Boolean {
                op,
                left: "stock".into(),
                right: "placed-tool".into(),
                engine: None,
            },
        )
        .root(InstanceNode::new("result"))
        .build()
        .unwrap()
}

fn assert_csg_glb_roundtrip(seed: u64) {
    use std::collections::BTreeSet;

    let case = format!("CSG seed {seed}");
    let compiled = compile_recipe(
        &randomized_csg_recipe(seed),
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap_or_else(|error| panic!("{case}: {error}"));
    let copy = roundtrip("randomized-csg.glb", &compiled.scene, &case);
    for scene in [&compiled.scene, &copy] {
        scene
            .validate()
            .unwrap_or_else(|error| panic!("{case}: {error}"));
    }
    let used_materials = |scene: &Scene| -> BTreeSet<String> {
        scene
            .meshes
            .iter()
            .flat_map(|mesh| &mesh.primitives)
            .map(|primitive| {
                let material = primitive
                    .material
                    .unwrap_or_else(|| panic!("{case}: missing material"));
                let name = scene[material]
                    .name
                    .as_deref()
                    .unwrap_or_else(|| panic!("{case}: unnamed material"));
                assert!(
                    CSG_MATERIALS.contains(&name),
                    "{case}: unexpected material {name}"
                );
                name.to_owned()
            })
            .collect()
    };
    let authored = used_materials(&compiled.scene);
    assert!(authored.len() >= 2, "{case}: {authored:?}");
    assert_eq!(used_materials(&copy), authored, "{case}");
    let report = audit(&copy);
    assert_closed(&report, &case);
    let volume = report.metrics.signed_volume;
    assert!(
        volume.is_finite() && volume > 0.,
        "{case}: signed volume {volume}"
    );
    let coverage = preview(&copy, PreviewMode::Clay, &case);
    assert!(coverage.covered_pixel_count > 0, "{case}: {coverage:?}");
    assert_eq!(
        coverage.rendered_triangles, report.metrics.evaluated_triangles,
        "{case}: {coverage:?}"
    );
    assert_eq!(coverage.backfacing_pixel_count, 0, "{case}: {coverage:?}");
    assert_eq!(
        coverage.skipped_degenerate_triangles, 0,
        "{case}: {coverage:?}"
    );
    assert_eq!(coverage.skipped_polygon_faces, 0, "{case}: {coverage:?}");
    assert_eq!(
        coverage.unrendered_point_primitives, 0,
        "{case}: {coverage:?}"
    );
    assert_eq!(
        coverage.unrendered_line_primitives, 0,
        "{case}: {coverage:?}"
    );
}

macro_rules! csg_glb_seeds {
    ($($name:ident: $seed:literal),+ $(,)?) => {$ (
        #[test]
        fn $name() {
            assert_csg_glb_roundtrip($seed);
        }
    )+};
}

csg_glb_seeds! {
    csg_glb_seed_00: 0,
    csg_glb_seed_01: 1,
    csg_glb_seed_02: 2,
    csg_glb_seed_03: 3,
    csg_glb_seed_04: 4,
    csg_glb_seed_05: 5,
    csg_glb_seed_06: 6,
    csg_glb_seed_07: 7,
    csg_glb_seed_08: 8,
    csg_glb_seed_09: 9,
    csg_glb_seed_10: 10,
    csg_glb_seed_11: 11,
    csg_glb_seed_12: 12,
    csg_glb_seed_13: 13,
    csg_glb_seed_14: 14,
    csg_glb_seed_15: 15,
    csg_glb_seed_16: 16,
    csg_glb_seed_17: 17,
    csg_glb_seed_18: 18,
    csg_glb_seed_19: 19,
}
