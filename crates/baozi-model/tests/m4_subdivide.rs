//! Numerical and delivery contracts for crease-aware subdivision.

use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::material::UvScaleMode;
use baozi_model::math::{Vec3D, dot, length, sub};
use baozi_model::mesh::{Corner, Face, FaceId, PolyMesh, VertId};
use baozi_model::ops::subdivide::{CreaseRule, SubdivisionScheme, subdivide_with_control};
use baozi_model::ops::{
    Axis, DeformKind, ShellDirection, make_deform, make_shell, slice_along_axis,
};
use baozi_model::primitives::{extrude_profile, make_box};
use baozi_model::profile::Profile2D;
use baozi_model::selector::{AdjacentFaceMatch, EdgeSelector, SelectorAssertion};
use baozi_model::{
    CompileOptions, ModelBudget, ModelErrorKind, ModelLedger, Recipe, compile_recipe,
};
use serde_json::json;

use SubdivisionScheme::{CatmullClark, Loop};

fn ledger() -> ModelLedger {
    ModelLedger::new(&ModelBudget::default())
}

fn refine(mesh: &PolyMesh, scheme: SubdivisionScheme, creases: &[CreaseRule]) -> PolyMesh {
    subdivide_with_control(
        mesh,
        1,
        scheme,
        creases,
        true,
        &mut ledger(),
        CsgControl::default(),
    )
    .unwrap()
}

fn tagged_mesh<const N: usize, const F: usize>(
    positions: Vec<Vec3D>,
    boundaries: [[u32; N]; F],
) -> PolyMesh {
    let mut tags = baozi_model::material::TagInterner::default();
    let faces = boundaries
        .into_iter()
        .enumerate()
        .map(|(index, boundary)| Face {
            corners: boundary
                .map(|vertex| Corner {
                    vertex: VertId(vertex),
                    uv0: [0.0; 2],
                })
                .into(),
            meta: baozi_model::material::FaceMeta {
                tags: vec![tags.intern(format!("face-{index}"))],
                ..Default::default()
            },
        })
        .collect();
    PolyMesh::new(positions, faces, tags).unwrap()
}

fn tetrahedron() -> PolyMesh {
    tagged_mesh(
        vec![
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [0.0, 0.0, 3.0],
        ],
        [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    )
}

fn between_tags(first: &str, second: &str, weight: f64) -> CreaseRule {
    CreaseRule {
        selector: EdgeSelector::And(
            [first, second]
                .map(|tag| EdgeSelector::FaceTag {
                    tag: tag.to_owned(),
                    match_mode: AdjacentFaceMatch::Any,
                })
                .into(),
        ),
        weight,
        assertion: SelectorAssertion::ExactCount(1),
    }
}

fn all_edges(weight: f64, count: usize) -> CreaseRule {
    CreaseRule {
        selector: EdgeSelector::All,
        weight,
        assertion: SelectorAssertion::ExactCount(count),
    }
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected}"
    );
}

fn point_near(actual: Vec3D, expected: Vec3D) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        near(actual, expected, 1e-12);
    }
}

fn vertex_at(mesh: &PolyMesh, expected: Vec3D) -> VertId {
    let index = mesh
        .positions
        .iter()
        .position(|point| (0..3).all(|axis| (point[axis] - expected[axis]).abs() < 1e-12))
        .unwrap_or_else(|| panic!("no output vertex at {expected:?}"));
    VertId(index as u32)
}

#[test]
fn catmull_clark_cube_uses_the_better_warped_quad_diagonal_and_shell_rejects_it() {
    let mesh = refine(&make_box([2.0; 3]).unwrap(), CatmullClark, &[]);
    assert_eq!(
        (mesh.positions.len(), mesh.edges().len(), mesh.faces.len()),
        (26, 48, 24)
    );
    let corner = vertex_at(&mesh, [5.0 / 9.0; 3]);
    let face_point = vertex_at(&mesh, [0.0, 0.0, 1.0]);
    let edges = [
        vertex_at(&mesh, [0.75, 0.0, 0.75]),
        vertex_at(&mesh, [0.0, 0.75, 0.75]),
    ];
    let (index, quad) = mesh
        .faces
        .iter()
        .enumerate()
        .find(|(_, face)| {
            [corner, face_point, edges[0], edges[1]]
                .iter()
                .all(|vertex| face.corners.iter().any(|entry| entry.vertex == *vertex))
        })
        .unwrap();
    let triangles = mesh.triangulate_face(FaceId(index as u32)).unwrap();
    let delivered: Vec<_> = triangles
        .into_iter()
        .map(|triangle| triangle.map(|index| quad.corners[index].vertex))
        .collect();
    assert_eq!(delivered.len(), 2);
    assert!(
        delivered
            .iter()
            .all(|triangle| triangle.contains(&corner) && triangle.contains(&face_point))
    );
    near(mesh.signed_volume(), 10.0 / 3.0, 1e-12);
    let err = make_shell(
        &mesh,
        0.1,
        ShellDirection::Inward,
        None,
        &SelectorAssertion::None,
        &mut ledger(),
        None,
    )
    .unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
    assert!(err.message.contains("non-planar") && err.message.contains("tessellated"));
}

#[test]
fn loop_tetrahedron_stencils_and_warren_valence_four() {
    let mesh = refine(&tetrahedron(), Loop, &[]);
    assert_eq!(
        (mesh.positions.len(), mesh.edges().len(), mesh.faces.len()),
        (10, 24, 16)
    );
    point_near(mesh.positions[0], [0.75, 0.375, 0.5625]);
    vertex_at(&mesh, [1.5, 0.25, 0.375]);
    let pyramid = tagged_mesh(
        vec![
            [-1.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
            [0.0, 0.0, 2.0],
        ],
        [
            [0, 2, 1],
            [0, 3, 2],
            [0, 1, 4],
            [1, 2, 4],
            [2, 3, 4],
            [3, 0, 4],
        ],
    );
    point_near(refine(&pyramid, Loop, &[]).positions[4], [0.0, 0.0, 1.25]);
}

#[test]
fn sdc_parent_child_rules_cover_epsilon_fractional_dart_and_corner() {
    let source = tetrahedron();
    let epsilon = 1.0 / 1_048_576.0;
    for (scheme, smooth, fractional) in [
        (
            CatmullClark,
            [20.0 / 27.0, 10.0 / 27.0, 5.0 / 9.0],
            [49.0 / 72.0, 49.0 / 144.0, 5.0 / 12.0],
        ),
        (
            Loop,
            [0.75, 0.375, 0.5625],
            [11.0 / 16.0, 11.0 / 32.0, 27.0 / 64.0],
        ),
    ] {
        for (weights, expected) in [
            ([2.0, 2.0, 0.0], [0.5, 0.25, 0.0]),
            (
                [2.0, 2.0, epsilon],
                [1_048_575.0 / 2_097_152.0, 1_048_575.0 / 4_194_304.0, 0.0],
            ),
            ([2.0, 0.25, 0.0], fractional),
            ([2.0, 0.25, 0.75], smooth.map(|component| component * 0.5)),
            ([2.0, 0.0, 0.0], smooth),
            ([1.0, 1.0, 0.0], [0.5, 0.25, 0.0]),
            ([2.0, 2.0, 1.0], [0.0; 3]),
            ([2.0, 2.0, 2.0], [0.0; 3]),
        ] {
            let creases = [
                between_tags("face-0", "face-1", weights[0]),
                between_tags("face-0", "face-2", weights[1]),
                between_tags("face-1", "face-2", weights[2]),
                between_tags("face-0", "face-1", 0.0),
            ];
            let mesh = refine(&source, scheme, &creases);
            point_near(mesh.positions[0], expected);
            if weights[0] >= 1.0 {
                vertex_at(&mesh, [2.0, 0.0, 0.0]);
            }
        }
    }
}

#[test]
fn concave_caps_are_pretriangulated_while_convex_ngons_remain_logical_faces() {
    let l_shape = vec![[0., 0.], [3., 0.], [3., 1.], [1., 1.], [1., 3.], [0., 3.]];
    let pentagon = vec![[0., 0.], [2., 0.], [3., 1.], [1., 3.], [0., 2.]];
    for (profile, edges, faces, volume) in [(l_shape, 18, 48, 5.0), (pentagon, 15, 30, 6.0)] {
        let source = extrude_profile(
            &Profile2D {
                outer: profile,
                holes: vec![],
            },
            1.0,
            None,
            None,
        )
        .unwrap();
        let mesh = refine(&source, CatmullClark, &[all_edges(1.0, edges)]);
        assert_eq!(mesh.faces.len(), faces);
        assert_eq!(mesh.hard_edges().len(), 2 * edges);
        assert_eq!(mesh.positions[..source.positions.len()], source.positions);
        near(mesh.signed_volume(), volume, 1e-12);
    }
}

#[test]
fn loop_charges_pretriangulation_and_each_level_before_expansion() {
    let source = make_box([2.0; 3]).unwrap();
    for (max_triangles, max_vertices, charged) in [(11, 100, 0), (59, 100, 12), (60, 33, 12)] {
        let mut ledger = ModelLedger::new(&ModelBudget {
            max_triangles,
            max_vertices,
            ..Default::default()
        });
        let error = subdivide_with_control(
            &source,
            1,
            Loop,
            &[],
            true,
            &mut ledger,
            CsgControl::default(),
        )
        .unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
        assert_eq!(ledger.usage().triangles, charged);
    }
    let mut ledger = ledger();
    let mesh = subdivide_with_control(
        &source,
        1,
        Loop,
        &[all_edges(1.0, 12)],
        true,
        &mut ledger,
        CsgControl::default(),
    )
    .unwrap();
    assert_eq!(ledger.usage().vertices, 8 + 26);
    assert_eq!(ledger.usage().triangles, 12 + 48);
    assert_eq!(mesh.hard_edges().len(), 24);

    let mut second_level = ModelLedger::new(&ModelBudget {
        max_triangles: 48 + 192 - 1,
        ..Default::default()
    });
    let error = subdivide_with_control(
        &source,
        2,
        CatmullClark,
        &[],
        true,
        &mut second_level,
        CsgControl::default(),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert_eq!(
        (
            second_level.usage().vertices,
            second_level.usage().triangles
        ),
        (26, 48)
    );
}

#[test]
fn public_subdivision_rejects_a_deep_crease_selector() {
    let selector = (0..512).fold(EdgeSelector::All, |inner, _| {
        EdgeSelector::Not(Box::new(inner))
    });
    let error = subdivide_with_control(
        &make_box([2.0; 3]).unwrap(),
        1,
        CatmullClark,
        &[CreaseRule {
            selector,
            weight: 1.0,
            assertion: SelectorAssertion::None,
        }],
        true,
        &mut ledger(),
        CsgControl::default(),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert!(error.message.contains("nesting"), "{error}");
}

#[test]
fn subdivide_rejects_a_two_valent_collinear_vertex() {
    let mut source = make_box([2.0; 3]).unwrap();
    let vertex = VertId(source.positions.len() as u32);
    let [a, b] = [source.positions[0], source.positions[1]];
    source
        .positions
        .push(std::array::from_fn(|i| a[i].midpoint(b[i])));
    for face in &mut source.faces {
        let next = (0..face.corners.len()).find(|&i| {
            let a = face.corners[i].vertex.0;
            let b = face.corners[(i + 1) % face.corners.len()].vertex.0;
            [a.min(b), a.max(b)] == [0, 1]
        });
        if let Some(i) = next {
            face.corners.insert(
                i + 1,
                Corner {
                    vertex,
                    uv0: [0.0; 2],
                },
            );
        }
    }
    source.rebuild_adjacency().unwrap();
    source.validate_closed_manifold().unwrap();
    let error = subdivide_with_control(
        &source,
        1,
        CatmullClark,
        &[],
        true,
        &mut ledger(),
        CsgControl::default(),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("valence at least 3"));
}

#[test]
fn multilevel_sharpness_decays_and_nested_calls_remap_display_edges() {
    let (source, rule) = sharp_box(2.0);
    let refine_twice = |weight| {
        subdivide_with_control(
            &source,
            2,
            CatmullClark,
            &[CreaseRule {
                weight,
                ..rule.clone()
            }],
            true,
            &mut ledger(),
            CsgControl::default(),
        )
        .unwrap()
    };
    let sharp = refine_twice(2.0);
    assert_eq!(
        (
            sharp.positions.len(),
            sharp.edges().len(),
            sharp.faces.len()
        ),
        (98, 192, 96)
    );
    assert_eq!(sharp.hard_edges().len(), 4);
    vertex_at(&sharp, [7.0 / 9.0, 5.0 / 18.0, 7.0 / 9.0]);
    assert!(refine_twice(2.0_f64.next_down()).hard_edges().is_empty());

    let once = refine(&source, CatmullClark, &[rule]);
    let nested = refine(&once, CatmullClark, &[]);
    assert_eq!(nested.hard_edges().len(), 4);
    for edge in once.hard_edges() {
        for vertex in edge {
            assert!(
                nested
                    .hard_edges()
                    .iter()
                    .any(|child| child.contains(vertex))
            );
        }
    }
}

#[test]
fn slice_remaps_a_crease_across_warped_source_faces() {
    let (source, rule) = sharp_box(1.0);
    let creased = refine(&source, CatmullClark, &[rule]);
    let mesh = slice_along_axis(&creased, Axis::Y, 3, &mut ledger(), None).unwrap();
    assert_eq!(mesh.hard_edges().len(), 4);
    for edge in mesh.hard_edges() {
        assert!(mesh.edges().iter().any(|entry| entry.vertices == *edge));
        for vertex in edge {
            let [x, y, z] = mesh.positions[vertex.0 as usize];
            near(x, z, 1e-12);
            near(x, 1.0 - y.abs() * 0.8, 1e-12);
        }
    }
    let deformed = make_deform(
        &creased,
        DeformKind::Taper {
            axis: Axis::Y,
            scale_start: [1.0; 2],
            scale_end: [1.1; 2],
        },
        Some(3),
        &mut ledger(),
        None,
    )
    .unwrap();
    assert_eq!(deformed.hard_edges(), mesh.hard_edges());
    let bounds = creased.aabb().unwrap();
    let relative_y = |y| (y - bounds.min[1]) / (bounds.max[1] - bounds.min[1]);
    for vertex in deformed.hard_edges().iter().flatten() {
        let [x, y, z] = mesh.positions[vertex.0 as usize];
        let scale = 1.0 + 0.1 * relative_y(y);
        let expected = [0, 2].map(|axis| bounds.min[axis].midpoint(bounds.max[axis]));
        point_near(
            deformed.positions[vertex.0 as usize],
            [
                expected[0] + scale * (x - expected[0]),
                y,
                expected[1] + scale * (z - expected[1]),
            ],
        );
    }
}

#[test]
fn default_crease_assertion_is_omitted_on_round_trip() {
    let source = json!({"selector": "all", "weight": 1.0});
    let rule: CreaseRule = serde_json::from_value(source.clone()).unwrap();
    assert_eq!(rule.assertion, SelectorAssertion::None);
    assert_eq!(serde_json::to_value(rule).unwrap(), source);
    let exact = serde_json::to_value(all_edges(1.0, 12)).unwrap();
    assert_eq!(exact["assertion"], json!({"exact_count": 12}));
}

fn sharp_box(weight: f64) -> (PolyMesh, CreaseRule) {
    let mut mesh = make_box([2.0; 3]).unwrap();
    mesh.faces[1].meta.tags.push(mesh.tags.intern("x-max"));
    mesh.faces[5].meta.tags.push(mesh.tags.intern("z-max"));
    (mesh, between_tags("x-max", "z-max", weight))
}

fn edge_normals(
    triangles: impl IntoIterator<Item = ([Vec3D; 3], [[f32; 3]; 3])>,
    edge: [Vec3D; 2],
) -> Vec<[Vec3D; 2]> {
    triangles
        .into_iter()
        .filter_map(|(points, normals)| {
            let [a, b] = edge.map(|point| {
                points
                    .iter()
                    .position(|&other| length(sub(point, other)) < 1e-8)
            });
            Some([normals[a?].map(f64::from), normals[b?].map(f64::from)])
        })
        .collect()
}

fn corner_stream(
    mesh: &baozi_core::LogicalMesh,
) -> impl Iterator<Item = ([Vec3D; 3], [[f32; 3]; 3])> + '_ {
    mesh.primitives.iter().flat_map(|primitive| {
        let normals = &primitive.normals.as_ref().unwrap().values;
        normals
            .as_chunks::<3>()
            .0
            .iter()
            .enumerate()
            .map(move |(triangle, normals)| {
                let points = std::array::from_fn(|corner| {
                    primitive
                        .positions
                        .get_f64(primitive.vertex_index(3 * triangle + corner))
                });
                (points, *normals)
            })
    })
}

#[test]
fn open_crease_and_dart_split_corner_normals_and_mirror_reflects_both_sides() {
    let rule = between_tags("x-max", "z-max", 1.0);
    let input = json!({
        "schema_version": 1,
        "defs": {
            "cube": {"op":"box", "size":[2,2,2]},
            "x": {"op":"tag_faces", "source":"cube", "tag":"x-max",
                  "selector":{"facing":{"dir":[1,0,0], "angle_tol_deg":0}}},
            "z": {"op":"tag_faces", "source":"x", "tag":"z-max",
                  "selector":{"facing":{"dir":[0,0,1], "angle_tol_deg":0}}},
            "refined": {"op":"subdivide", "source":"z", "levels":1, "creases":[rule]},
            "mirror": {"op":"mirror", "source":"refined", "axis":"x"},
            "smooth": {"op":"subdivide", "source":"z", "levels":1}
        },
        "roots":[{"source":"refined"},{"source":"mirror"},{"source":"smooth"}]
    });
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(&input).unwrap(), &budget).unwrap();
    let model = compile_recipe(
        &recipe,
        &budget,
        &CompileOptions {
            smooth_angle_deg: 180.0,
            ..Default::default()
        },
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap();
    let [original, mirror, smooth] = model.scene.meshes.as_slice() else {
        panic!("expected three meshes")
    };
    let [left, right] = edge_normals(corner_stream(original), [[1., 0., 1.], [5.0 / 9.0; 3]])[..]
    else {
        panic!("expected both crease sides");
    };
    for (a, b) in left.into_iter().zip(right) {
        assert!(
            dot(a, b) < 0.99,
            "both crease sides have the same normal: {a:?} and {b:?}"
        );
    }
    let reflect = |[x, y, z]: Vec3D| [-x, y, z];
    let reflected_edge = [[1., 0., 1.], [5.0 / 9.0; 3]].map(reflect);
    let reflected = edge_normals(corner_stream(mirror), reflected_edge);
    assert_eq!(reflected.len(), 2);
    for side in [left, right] {
        assert!(reflected.iter().any(|other| {
            side.into_iter()
                .zip(other)
                .all(|(a, &b)| length(sub(reflect(a), b)) < 1e-6)
        }));
    }
    let smooth_edge = [[0.75, 0., 0.75], [5.0 / 9.0; 3]];
    let [left, right] = edge_normals(corner_stream(smooth), smooth_edge)[..] else {
        panic!("expected both smooth sides");
    };
    assert_eq!(left, right);
}

#[test]
fn face_corner_uvs_preserve_seams_and_become_attached() {
    let mut source = tetrahedron();
    for (i, face) in source.faces.iter_mut().enumerate() {
        face.meta.uv_scale_mode = UvScaleMode::WorldTexelDensity;
        for (j, corner) in face.corners.iter_mut().enumerate() {
            corner.uv0 = [10.0 * i as f32 + j as f32, 0.0];
        }
    }
    for (scheme, midpoint) in [
        (CatmullClark, [5.0 / 3.0, 1.0 / 6.0, 0.25]),
        (Loop, [1.5, 0.25, 0.375]),
    ] {
        let mesh = refine(&source, scheme, &[]);
        let shared = vertex_at(&mesh, midpoint);
        let mut uv = Vec::new();
        for face in &mesh.faces {
            assert_eq!(face.meta.uv_scale_mode, UvScaleMode::AttachedToLocal);
            assert!(face.meta.uv_basis.is_none());
            for corner in &face.corners {
                if corner.vertex == shared && !uv.contains(&corner.uv0) {
                    uv.push(corner.uv0);
                }
            }
        }
        assert_eq!(uv, [[1.0, 0.0], [10.5, 0.0]]);
    }
}

#[cfg(feature = "csg")]
#[test]
fn catmull_clark_reaches_csg_with_the_delivered_geometry() {
    use baozi_model::csg::ManifoldSolid;
    use baozi_model::math::{IDENTITY, cross};

    let mesh = refine(&make_box([2.0; 3]).unwrap(), CatmullClark, &[]);
    let solid =
        ManifoldSolid::from_mesh(&mesh, &IDENTITY, None, &mut ledger(), CsgControl::default())
            .unwrap();
    let surface = solid.reconstruct_surface(180.0).unwrap();
    assert_eq!((surface.positions.len(), surface.triangles.len()), (26, 48));
    let volume = surface
        .triangles
        .iter()
        .map(|tri| {
            let [a, b, c] = tri.vertices.map(|v| surface.positions[v as usize]);
            dot(a, cross(b, c)) / 6.0
        })
        .sum::<f64>();
    near(volume, 10.0 / 3.0, 1e-12);
    let diagonal = [[5.0 / 9.0; 3], [0.0, 0.0, 1.0]];
    let sides = edge_normals(
        surface.triangles.iter().map(|tri| {
            (
                tri.vertices.map(|v| surface.positions[v as usize]),
                tri.normals,
            )
        }),
        diagonal,
    );
    assert_eq!(sides.len(), 2, "CSG changed the selected quad diagonal");
}

#[cfg(feature = "csg")]
#[test]
fn csg_preserves_both_sides_of_the_crease_after_a_large_translation() {
    use baozi_model::csg::ManifoldSolid;
    use baozi_model::math::{IDENTITY, translate};

    let (mesh, rule) = sharp_box(1.0);
    let mesh = refine(&mesh, CatmullClark, &[rule]);
    let solid =
        ManifoldSolid::from_mesh(&mesh, &IDENTITY, None, &mut ledger(), CsgControl::default())
            .unwrap();
    let offset = f64::from(1_u32 << 28);
    let normals = |solid: &ManifoldSolid, x| {
        let surface = solid.reconstruct_surface(180.0).unwrap();
        let sides = edge_normals(
            surface.triangles.iter().map(|tri| {
                (
                    tri.vertices.map(|id| surface.positions[id as usize]),
                    tri.normals,
                )
            }),
            [[1., 0., 1.], [5.0 / 9.0; 3]].map(|[a, b, c]| [a + x, b, c]),
        );
        let [left, right] = sides[..] else {
            panic!("expected two sides of the hard edge")
        };
        for (a, b) in left.into_iter().zip(right) {
            assert!(dot(a, b) < 0.99, "CSG smoothed the crease at X offset {x}");
        }
        sides
    };
    let expected = normals(&solid, 0.0);
    let shifted = solid.transform(&translate([offset, 0.0, 0.0])).unwrap();
    let actual = normals(&shifted, offset);
    for side in expected {
        assert!(actual.iter().any(|other| {
            side.into_iter()
                .zip(other)
                .all(|(a, &b)| length(sub(a, b)) < 1e-6)
        }));
    }
}

#[cfg(feature = "csg")]
#[test]
fn boolean_retains_the_cut_child_of_a_crease_and_its_seam() {
    use baozi_model::csg::{BooleanOp, CsgEngineKind, ManifoldSolid};
    use baozi_model::math::{IDENTITY, translate};

    let (source, rule) = sharp_box(1.0);
    let source = refine(&source, CatmullClark, &[rule]);
    let mut ledger = ledger();
    let control = CsgControl::default();
    let stock = ManifoldSolid::from_mesh(&source, &IDENTITY, None, &mut ledger, control).unwrap();
    let cutter = ManifoldSolid::from_mesh(
        &make_box([4.0; 3]).unwrap(),
        &translate([0.0, -1.75, 0.0]),
        None,
        &mut ledger,
        control,
    )
    .unwrap();
    let surface = stock
        .boolean(
            &cutter,
            BooleanOp::Intersection,
            CsgEngineKind::Exact,
            &mut ledger,
            control,
        )
        .unwrap()
        .reconstruct_surface(180.0)
        .unwrap();
    assert!(surface.boolean_seam_edge_count > 0);
    let stock_id = *stock.provenance().runs.keys().next().unwrap();
    let sides = edge_normals(
        surface
            .triangles
            .iter()
            .filter(|tri| tri.run_original_id == stock_id)
            .map(|tri| {
                (
                    tri.vertices.map(|v| surface.positions[v as usize]),
                    tri.normals,
                )
            }),
        [[1.0, 0.0, 1.0], [0.8, 0.25, 0.8]],
    );
    assert_eq!(
        sides.len(),
        2,
        "expected two retained stock faces at the cut crease"
    );
    assert!(dot(sides[0][0], sides[1][0]) < 0.99);
}
