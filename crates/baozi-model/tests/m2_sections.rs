//! Delivered geometry, parameterization and resource contracts of section primitives.

use baozi_core::CancellationToken;
use baozi_model::material::MaterialSlotId;
use baozi_model::math::{Vec3D, add, dot, length, mul_scalar, sub};
use baozi_model::mesh::{EdgeId, FaceId, PolyMesh};
use baozi_model::primitives::{make_loft, make_sweep};
use baozi_model::profile::Profile2D;
use baozi_model::recipe::TransformDef;
use baozi_model::{LoftSection, ModelBudget, ModelErrorKind, ModelLedger, Path3D};

const MAT: MaterialSlotId = MaterialSlotId(7);
fn ledger() -> ModelLedger {
    ModelLedger::new(&ModelBudget::default())
}
fn rect() -> Profile2D {
    Profile2D::rect(1.0, 1.0).unwrap()
}
fn hollow() -> Profile2D {
    let mut p = rect();
    let mut hole = Profile2D::rect(0.5, 0.5).unwrap().outer;
    hole.reverse();
    p.holes.push(hole);
    p
}
fn arc(angle: f64, n: u32) -> Path3D {
    let mut p = Path3D::arc([0.0; 3], 4.0, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], angle, n).unwrap();
    p.up_hint = Some([0.0, 0.0, 1.0]);
    p
}
fn section(profile: Profile2D, y: f64) -> LoftSection {
    LoftSection {
        profile,
        transform: TransformDef {
            translate: [0.0, y, 0.0],
            ..Default::default()
        },
        seam_index: None,
    }
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}
fn line() -> Path3D {
    Path3D::polyline(vec![[0.0; 3], [0.0, 1.0, 0.0], [0.0, 4.0, 0.0]], false).unwrap()
}
fn selectable(mesh: &PolyMesh) -> usize {
    (0..mesh.edges().len())
        .filter(|&i| !mesh.is_construction_edge(EdgeId(i as u32)))
        .count()
}
fn sweep(p: &Profile2D, path: &Path3D) -> PolyMesh {
    make_sweep(p, path, None, MAT, &mut ledger(), None).unwrap()
}

#[test]
fn sampled_path_constructors_keep_endpoints_and_reject_bad_inputs() {
    let a = [0.0; 3];
    let b = [1.0, 0.0, 0.0];
    let c = [2.0, 1.0, 0.0];
    let d = [3.0, 1.0, 0.0];
    let bez = Path3D::cubic_bezier(a, b, c, d, 8).unwrap();
    assert_eq!((bez.points[0], bez.points[8]), (a, d));
    assert_eq!(bez.points[4], [1.5, 0.5, 0.0]);
    let cat = Path3D::catmull_rom(&[a, b, c, d], false, 3).unwrap();
    assert_eq!(
        cat.points.iter().step_by(3).copied().collect::<Vec<_>>(),
        [a, b, c, d]
    );
    let cat = Path3D::catmull_rom(&[a, b, [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]], true, 3).unwrap();
    assert_eq!(cat.points.len(), 12);
    assert_ne!(cat.points[11], a);
    assert_eq!(arc(360.0, 12).points.len(), 12);
    for p in [
        Path3D::catmull_rom(&[a, b, c], true, 200),
        Path3D::cubic_bezier(a, b, c, d, 513),
    ] {
        assert_eq!(p.unwrap_err().kind, ModelErrorKind::BudgetExceeded);
    }
    assert!(Path3D::arc(a, 1.0, b, b, 90.0, 8).is_err());
    assert!(Path3D::polyline(vec![a, b, a], true).is_err());
    assert!(Path3D::cubic_bezier(a, [f64::NAN; 3], c, d, 1).is_err());
}

#[test]
fn straight_sweep_caps_material_and_logical_edges() {
    let mesh = sweep(&rect(), &line());
    assert_eq!(mesh.positions[0], [-0.5, 0.0, 0.5]);
    near(mesh.signed_volume(), 4.0);
    assert_eq!(
        (mesh.positions.len(), mesh.faces.len(), selectable(&mesh)),
        (12, 12, 20)
    );
    for (i, face) in mesh.faces.iter().enumerate() {
        assert_eq!(face.meta.material, MAT);
        if let Some(basis) = face.meta.uv_basis {
            assert_eq!(face.meta.smoothing_group, 0);
            let start = face
                .meta
                .tags
                .contains(&mesh.tags.get("sweep_cap_start").unwrap());
            near(
                mesh.face_normal(FaceId(i as u32)).unwrap()[1],
                if start { -1.0 } else { 1.0 },
            );
            for c in &face.corners {
                assert_eq!(c.uv0, basis.project(mesh.positions[c.vertex.0 as usize]));
            }
        } else {
            assert_eq!(face.corners.len(), 4);
            assert_eq!(face.meta.smoothing_group, 1);
            assert_eq!(mesh.triangulate_face(FaceId(i as u32)).unwrap().len(), 2);
        }
    }
}

#[test]
fn sweep_twist_and_taper_use_metric_distance_and_miters_only_stretch_in_plane() {
    let mut p = line();
    p.twist_deg = 60.0;
    let mesh = make_sweep(&rect(), &p, Some(0.2), MAT, &mut ledger(), None).unwrap();
    let (sin, cos) = 15f64.to_radians().sin_cos();
    near(mesh.positions[4][0], 0.4 * (-cos + sin));
    near(mesh.positions[4][2], 0.4 * (sin + cos));
    near(length(sub(mesh.positions[9], mesh.positions[8])), 0.2);
    let mut bend =
        Path3D::polyline(vec![[0.0; 3], [4.0, 0.0, 0.0], [4.0, 4.0, 0.0]], false).unwrap();
    bend.up_hint = Some([0.0, 0.0, 1.0]);
    let mesh = sweep(&rect(), &bend);
    near(length(sub(mesh.positions[5], mesh.positions[4])), 1.0);
    near(
        length(sub(mesh.positions[6], mesh.positions[5])),
        2f64.sqrt(),
    );
}

#[test]
fn hollow_arc_pipes_and_torus_weld_both_uv_seams() {
    for angle in [90.0, 180.0, 360.0] {
        let path = arc(angle, 16);
        let mut ledger = ledger();
        let mesh = make_sweep(&hollow(), &path, None, MAT, &mut ledger, None).unwrap();
        let r = path.points.len();
        let caps = if path.closed { 0 } else { 16 };
        assert_eq!(ledger.usage().vertices, 8 * r);
        assert_eq!(ledger.usage().triangles, 256 + caps);
        assert_eq!(mesh.faces.len(), 128 + caps);
        assert_eq!(selectable(&mesh), 8 * (r + 16));
        assert_eq!(mesh.tags.get("sweep_cap_start").is_none(), path.closed);
        mesh.validate_surface_mesh(&mut ledger, None).unwrap();
        let total: f64 = (0..16)
            .map(|i| length(sub(path.points[(i + 1) % r], path.points[i])))
            .sum();
        for (i, face) in mesh
            .faces
            .iter()
            .enumerate()
            .filter(|(_, f)| f.corners.len() == 4)
        {
            let hole = face
                .meta
                .tags
                .contains(&mesh.tags.get("sweep_hole").unwrap());
            let center = face.corners.iter().fold([0.0; 3], |v, c| {
                add(v, mul_scalar(mesh.positions[c.vertex.0 as usize], 0.25))
            });
            let spine = face.corners.iter().fold([0.0; 3], |v, c| {
                add(v, mul_scalar(path.points[c.vertex.0 as usize / 8], 0.25))
            });
            let sign = dot(
                mesh.face_normal(FaceId(i as u32)).unwrap(),
                sub(center, spine),
            );
            assert!(if hole { sign < 0.0 } else { sign > 0.0 });
            assert_eq!(face.meta.smoothing_group, if hole { 2 } else { 1 });
        }
        for (vertex, perimeter) in [(0, 4.0), (4, 2.0)] {
            let values: Vec<_> = mesh
                .faces
                .iter()
                .filter(|f| f.corners.len() == 4)
                .flat_map(|f| &f.corners)
                .filter(|c| c.vertex.0 == vertex)
                .map(|c| c.uv0)
                .collect();
            for u in [0.0, perimeter] {
                assert!(values.contains(&[u, 0.0]));
                if path.closed {
                    assert!(values.contains(&[u, total as f32]));
                }
            }
        }
    }
}

#[test]
fn sweep_rejects_invalid_frames_setbacks_and_twist() {
    let mut ring = arc(360.0, 16);
    assert!(make_sweep(&rect(), &ring, Some(1.0), MAT, &mut ledger(), None).is_err());
    for twist in [77.0, 1080.0, 360.0 * 65.0, f64::INFINITY] {
        ring.twist_deg = twist;
        assert_eq!(
            make_sweep(&rect(), &ring, None, MAT, &mut ledger(), None)
                .unwrap_err()
                .kind,
            ModelErrorKind::InvalidRecipe
        );
    }
    ring.twist_deg = 360.0;
    sweep(&rect(), &ring);
    let mut p = line();
    for hint in [[0.0; 3], [0.0, 1.0, 0.0], [f64::NAN; 3]] {
        p.up_hint = Some(hint);
        assert!(make_sweep(&rect(), &p, None, MAT, &mut ledger(), None).is_err());
    }
    let tight = Path3D::arc([0.0; 3], 0.3, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], 180.0, 12).unwrap();
    assert!(make_sweep(&rect(), &tight, None, MAT, &mut ledger(), None).is_err());
}

#[test]
fn polyline_turn_limit_is_independent_of_the_sweep_miter_limit() {
    let points = |angle_deg: f64| {
        let (sin, cos) = angle_deg.to_radians().sin_cos();
        vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0 + cos, sin, 0.0]]
    };
    let profile = Profile2D::rect(0.1, 0.1).unwrap();
    let at_limit = Path3D::polyline(points(120.0), false).unwrap();
    assert!(sweep(&profile, &at_limit).signed_volume() > 0.0);
    for angle in [135.0, 178.5] {
        let path = Path3D::polyline(points(angle), false).unwrap();
        let err = make_sweep(&profile, &path, None, MAT, &mut ledger(), None).unwrap_err();
        assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
        assert!(err.message.contains("miter limit"));
    }
    for angle in [179.0, 179.5, 180.0] {
        assert_eq!(
            Path3D::polyline(points(angle), false).unwrap_err().kind,
            ModelErrorKind::InvalidRecipe
        );
    }
}

#[test]
fn loft_resamples_preserving_corners_and_accepts_reverse_progression() {
    let square = section(rect(), 2.0);
    let mut eight = section(Profile2D::circle(0.4, 8).unwrap(), 0.0);
    eight.transform.rotate_deg[1] = 18.0;
    let mesh = make_loft(
        &[square.clone(), eight.clone()],
        false,
        Some(8),
        MAT,
        &mut ledger(),
        None,
    )
    .unwrap();
    assert_eq!(
        (mesh.positions.len(), mesh.faces.len(), selectable(&mesh)),
        (16, 20, 24)
    );
    for &[x, z] in &square.profile.outer {
        assert!(mesh.positions[..8].contains(&[x, 2.0, z]));
    }
    assert!(mesh.tags.get("loft_cap_end").is_some());
    assert!(mesh.signed_volume() > 0.0);
    let sections = [square, eight];
    assert!(make_loft(&sections, false, None, MAT, &mut ledger(), None).is_err());
    let downsampled = make_loft(&sections, false, Some(7), MAT, &mut ledger(), None).unwrap();
    assert_eq!(downsampled.positions.len(), 14);
    assert!(downsampled.signed_volume() > 0.0);
}

#[test]
fn loft_explicit_seams_override_automatic_minimum_distance() {
    let mut a = section(rect(), 0.0);
    let mut b = section(rect(), 3.0);
    b.profile.outer.rotate_left(1);
    let build = |a, b| make_loft(&[a, b], false, None, MAT, &mut ledger(), None).unwrap();
    let auto = build(a.clone(), b.clone());
    assert_eq!(sub(auto.positions[4], auto.positions[0]), [0.0, 3.0, 0.0]);
    a.seam_index = Some(0);
    b.seam_index = Some(0);
    let explicit = build(a, b);
    assert_eq!(
        sub(explicit.positions[4], explicit.positions[0]),
        [1.0, 3.0, 0.0]
    );
}

fn torus_sections() -> Vec<LoftSection> {
    (0..12)
        .map(|i| {
            let angle = i as f64 * 30.0;
            let (s, c) = angle.to_radians().sin_cos();
            let mut sec = section(rect(), 0.0);
            sec.transform.translate = [4.0 * c, 4.0 * s, 0.0];
            sec.transform.rotate_deg[2] = angle;
            sec
        })
        .collect()
}
#[test]
fn closed_loft_validates_orientability_and_shift_closure() {
    let mut sections = torus_sections();
    let mesh = make_loft(&sections, true, None, MAT, &mut ledger(), None).unwrap();
    assert_eq!(mesh.positions.len(), 48);
    assert_eq!(mesh.faces.len(), 48);
    assert!(mesh.tags.get("loft_cap_start").is_none());
    assert!(mesh.signed_volume() > 0.0);
    for (i, s) in sections.iter_mut().enumerate() {
        s.transform.rotate_deg[1] = 7.5 * i as f64;
    }
    let err = make_loft(&sections, true, None, MAT, &mut ledger(), None).unwrap_err();
    assert!(err.message.contains("correspondences"), "{err}");
}

#[test]
fn loft_rejects_holes_reflections_coincident_sections_and_bow_ties() {
    let a = section(rect(), 0.0);
    for mut b in [section(hollow(), 2.0), a.clone(), section(rect(), -2.0)] {
        if b.transform.translate[1] < 0.0 {
            b.transform.scale[0] = -1.0;
        }
        assert!(make_loft(&[a.clone(), b], false, None, MAT, &mut ledger(), None).is_err());
    }
    let mut flipped = section(rect(), 2.0);
    flipped.transform.rotate_deg[0] = 180.0;
    assert!(make_loft(&[a.clone(), flipped], false, None, MAT, &mut ledger(), None).is_err());
    let mut invalid = section(rect(), 2.0);
    invalid.seam_index = Some(4);
    assert!(make_loft(&[a, invalid], false, None, MAT, &mut ledger(), None).is_err());
}

#[test]
fn both_primitives_honor_memory_geometry_work_and_cancellation() {
    let p = line();
    let sections = [section(rect(), 0.0), section(rect(), 2.0)];
    let token = CancellationToken::new();
    token.cancel();
    for budget in [
        ModelBudget {
            max_vertices: 7,
            ..Default::default()
        },
        ModelBudget {
            max_triangles: 7,
            ..Default::default()
        },
        ModelBudget {
            max_memory_bytes: 1,
            ..Default::default()
        },
        ModelBudget::default(),
    ] {
        let cancel = (budget == ModelBudget::default()).then_some(&token);
        let kind = if cancel.is_some() {
            ModelErrorKind::Cancelled
        } else {
            ModelErrorKind::BudgetExceeded
        };
        for err in [
            make_sweep(
                &rect(),
                &p,
                None,
                MAT,
                &mut ModelLedger::new(&budget),
                cancel,
            ),
            make_loft(
                &sections,
                false,
                None,
                MAT,
                &mut ModelLedger::new(&budget),
                cancel,
            ),
        ] {
            assert_eq!(err.unwrap_err().kind, kind);
        }
    }
    for loft in [false, true] {
        let mut l = ledger();
        l.charge_work(l.max_work_steps()).unwrap();
        let e = if loft {
            make_loft(&sections, false, None, MAT, &mut l, None)
        } else {
            make_sweep(&rect(), &p, None, MAT, &mut l, None)
        };
        assert_eq!(e.unwrap_err().kind, ModelErrorKind::BudgetExceeded);
        assert_eq!(l.usage().vertices, 0);
    }
}

#[test]
fn nonplanar_closed_frame_spreads_holonomy_across_the_closing_segment() {
    use baozi_model::math::{cross, normalize};
    let mut path = arc(360.0, 17);
    for (i, p) in path.points.iter_mut().enumerate() {
        let angle = std::f64::consts::TAU * i as f64 / 17.0;
        p[2] = (angle * 2.0).sin() + 0.4 * (angle * 3.0 + 0.3).cos();
        p[0] *= 1.0 + 0.18 * (angle + 0.7).cos();
    }
    let mesh = sweep(&rect(), &path);
    let n = path.points.len();
    let chord = |i: usize| sub(path.points[(i + 1) % n], path.points[i]);
    let axis = |i: usize| normalize(chord(i)).unwrap();
    let tangent = |i: usize| normalize(add(axis((i + n - 1) % n), axis(i))).unwrap();
    let normal = |i: usize| {
        let prev = axis((i + n - 1) % n);
        let next = axis(i);
        let bend = normalize(sub(next, prev)).unwrap();
        let stretched = sub(mesh.positions[i * 4 + 1], mesh.positions[i * 4]);
        let factor = ((1.0 + dot(prev, next)) * 0.5).sqrt();
        normalize(add(
            stretched,
            mul_scalar(bend, dot(stretched, bend) * (factor - 1.0)),
        ))
        .unwrap()
    };
    let reflection = |x: Vec3D, v: Vec3D| sub(x, mul_scalar(v, 2.0 * dot(x, v) / dot(v, v)));
    let mut rates = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        let t = tangent(j);
        let second = sub(t, reflection(tangent(i), chord(i)));
        let landed = reflection(reflection(normal(i), chord(i)), second);
        let angle = dot(t, cross(landed, normal(j))).atan2(dot(landed, normal(j)));
        rates.push(angle / length(chord(i)));
    }
    assert!(rates[0].abs() > 1e-6);
    for rate in rates.iter().skip(1) {
        near(*rate, rates[0]);
    }
}

#[cfg(feature = "csg")]
#[test]
fn cutting_hollow_torus_preserves_barycentric_uvs_and_inner_wall_winding() {
    use baozi_model::csg::{BooleanOp, CsgControl, CsgEngineKind, ManifoldSolid};
    use baozi_model::math::{IDENTITY, cross, translate};
    use baozi_model::primitives::make_box;
    let path = arc(360.0, 16);
    let mesh = sweep(&hollow(), &path);
    let mut ledger = ledger();
    let ctl = CsgControl::default();
    let stock = ManifoldSolid::from_mesh(&mesh, &IDENTITY, None, &mut ledger, ctl).unwrap();
    let cutter = ManifoldSolid::from_mesh(
        &make_box([4.0, 12.0, 4.0]).unwrap(),
        &translate([-5.19, 0.0, 0.0]),
        None,
        &mut ledger,
        ctl,
    )
    .unwrap();
    let result = stock
        .boolean(
            &cutter,
            BooleanOp::Difference,
            CsgEngineKind::Exact,
            &mut ledger,
            ctl,
        )
        .unwrap()
        .reconstruct_surface(35.0)
        .unwrap();
    assert!(result.boolean_seam_edge_count > 0);
    let mut cut_inner = false;
    let mut seam = Vec::new();
    for t in result.triangles.iter().filter(|t| t.material == MAT) {
        let face = &mesh.faces[t.face_id.0 as usize];
        let points = t.vertices.map(|v| result.positions[v as usize]);
        let expected_normal = mesh.face_normal(t.face_id).unwrap();
        assert!(
            dot(
                cross(sub(points[1], points[0]), sub(points[2], points[0])),
                expected_normal
            ) > 0.0
        );
        for (i, &p) in points.iter().enumerate() {
            assert!(dot(t.normals[i].map(f64::from), expected_normal) > 0.0);
            if length(sub(p, mesh.positions[0])) < 1e-8 {
                seam.push(t.uv0[i]);
            }
            if (p[0] + 3.19).abs() < 1e-8 && face.meta.smoothing_group == 2 {
                cut_inner = true;
            }
            // Locate the source triangle and interpolate the UV on its own seam side.
            let matches = mesh.triangulate_face(t.face_id).unwrap().iter().any(|idx| {
                let cs = idx.map(|j| face.corners[j]);
                let [a, b, c] = cs.map(|c| mesh.positions[c.vertex.0 as usize]);
                let e = sub(b, a);
                let f = sub(c, a);
                let normal = cross(e, f);
                let d = sub(p, a);
                if dot(d, normal).abs() > 1e-8 * length(normal) {
                    return false;
                }
                let u = dot(cross(d, f), normal) / dot(normal, normal);
                let v = dot(cross(e, d), normal) / dot(normal, normal);
                let weights = [1.0 - u - v, u, v];
                weights.iter().all(|w| *w >= -1e-7)
                    && (0..2).all(|k| {
                        let reference: f64 =
                            (0..3).map(|j| weights[j] * f64::from(cs[j].uv0[k])).sum();
                        (reference - f64::from(t.uv0[i][k])).abs() < 2e-5
                    })
            });
            assert!(matches, "source UV mismatch on {:?}", t.face_id);
        }
    }
    assert!(cut_inner);
    let total = (0..16)
        .map(|i| length(sub(path.points[(i + 1) % 16], path.points[i])))
        .sum::<f64>() as f32;
    for expected in [[0.0, 0.0], [4.0, 0.0], [0.0, total], [4.0, total]] {
        assert!(
            seam.iter()
                .any(|uv| (uv[0] - expected[0]).abs() < 1e-5 && (uv[1] - expected[1]).abs() < 1e-5)
        );
    }
}

#[test]
fn nonadjacent_sweep_strips_intersect_despite_clear_local_miters() {
    let p = Path3D::polyline(
        vec![
            [-3.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [3.0, 3.0, 0.0],
            [0.0, 3.0, 0.0],
            [0.0, -2.0, 0.0],
        ],
        false,
    )
    .unwrap();
    let err = make_sweep(&rect(), &p, None, MAT, &mut ledger(), None).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::NonManifoldInput);
    assert!(err.message.contains("intersect"));
}

#[test]
fn rotated_tapered_multisection_duct_preserves_rail_lengths_and_cap_winding() {
    let mut secs = [
        section(rect(), 0.0),
        section(rect(), 1.0),
        section(rect(), 3.0),
    ];
    for (i, s) in secs.iter_mut().enumerate() {
        s.transform.rotate_deg[1] = i as f64 * 15.0;
        s.transform.scale = [1.0 - 0.2 * i as f64, 1.0, 1.0 - 0.1 * i as f64];
    }
    let mesh = make_loft(&secs, false, None, MAT, &mut ledger(), None).unwrap();
    let dist = length(sub(mesh.positions[4], mesh.positions[0]))
        + length(sub(mesh.positions[8], mesh.positions[4]));
    let perimeter = 2.0 * (0.6 + 0.8);
    let mut seam = Vec::new();
    for (i, face) in mesh.faces.iter().enumerate() {
        assert_eq!(face.meta.material, MAT);
        if let Some(basis) = face.meta.uv_basis {
            let start = face
                .meta
                .tags
                .contains(&mesh.tags.get("loft_cap_start").unwrap());
            near(
                mesh.face_normal(FaceId(i as u32)).unwrap()[1],
                if start { -1.0 } else { 1.0 },
            );
            for c in &face.corners {
                assert_eq!(c.uv0, basis.project(mesh.positions[c.vertex.0 as usize]));
            }
        } else {
            for c in &face.corners {
                if c.vertex.0 == 8 {
                    seam.push(c.uv0);
                }
            }
        }
    }
    assert!(seam.contains(&[0.0, dist as f32]));
    assert!(seam.contains(&[perimeter as f32, dist as f32]));
}
