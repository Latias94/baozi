#![forbid(unsafe_code)]
#![cfg(all(
    feature = "model-csg",
    feature = "export-gltf",
    feature = "format-gltf",
    feature = "eval"
))]

use std::collections::BTreeMap;
use std::f32::consts::FRAC_1_SQRT_2;

use baozi::eval::audit::{AuditConfig, audit_scene};
use baozi::eval::preview::{
    CoverageReport, PreviewConfig, PreviewMode, PreviewView, render_pose_preview,
    render_scene_preview,
};
use baozi::eval::{SceneEvaluator, ScenePose};
use baozi::model::csg::{BooleanOp, CsgControl};
use baozi::model::external::NoopAssetResolver;
use baozi::model::material::MaterialDef;
use baozi::model::math::{Vec3D, cross, dot, normalize, sub};
use baozi::model::profile::Profile2D;
use baozi::model::recipe::{
    AnimationTrackDef, InstanceNode, NodeDef, TrackInterpolation, TrackValues, TransformDef,
};
use baozi::model::selector::FaceSelector;
use baozi::model::{CompileOptions, ModelBudget, Recipe, RecipeBuilder, compile_recipe};
use baozi::scene::{AnimationClipId, AttributeDomain, NodeId, TexcoordValues, TopologyKind};
use baozi::{Scene, Vec3};

const POSITION_TOLERANCE: f64 = 1e-5;
const PAINTED_STEEL: &str = "painted_steel";
const DARK_METAL: &str = "dark_metal";
const ACCENT_ORANGE: &str = "accent_orange";

fn glb_roundtrip(name: &str, recipe: &Recipe) -> Scene {
    let model = compile_recipe(
        recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .expect("compile Recipe v1");
    let (bytes, _) = baozi::export_bytes(name, &model.scene).expect("export GLB");
    let scene = baozi::load_bytes(name, &bytes).expect("load GLB").scene;
    scene.validate().expect("validate re-imported GLB");
    scene
}

#[cfg(feature = "format-obj")]
#[test]
fn external_obj_uvs_match_direct_glb_conversion() {
    use baozi::model::external::MemoryAssetResolver;
    use baozi::scene::UvOrigin;

    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\n\
                vt 0.25 0.125\n\
                f 1/1 3/1 2/1\nf 1/1 2/1 4/1\nf 1/1 4/1 3/1\nf 2/1 3/1 4/1\n";
    let source = baozi::load_bytes("tetrahedron.obj", obj).unwrap().scene;
    assert_eq!(source.space.uv_origin, Some(UvOrigin::BottomLeft));

    let coordinates = |scene: &Scene| {
        let (bytes, _) = baozi::export_bytes("tetrahedron.glb", scene).unwrap();
        let scene = baozi::load_bytes("tetrahedron.glb", &bytes).unwrap().scene;
        assert_eq!(scene.space.uv_origin, Some(UvOrigin::TopLeft));
        let mut uvs = Vec::new();
        for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
            let TexcoordValues::Vec2(rows) = &primitive.texcoord(0).unwrap().values else {
                panic!("expected two-component GLB UVs");
            };
            uvs.extend(rows.iter().copied());
        }
        assert!(!uvs.is_empty());
        assert!(uvs.iter().all(|&uv| uv == [0.25, 0.875]));
    };
    coordinates(&source);
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("tetrahedron.obj", source);
    for node in [
        NodeDef::ExternalPart {
            logical_ref: "tetrahedron.obj".into(),
        },
        NodeDef::ExternalSolid {
            logical_ref: "tetrahedron.obj".into(),
            node_filter: None,
            material: None,
        },
    ] {
        let recipe = RecipeBuilder::new()
            .define("tetrahedron", node)
            .root(InstanceNode::new("tetrahedron"))
            .build()
            .unwrap();
        let model = compile_recipe(
            &recipe,
            &ModelBudget::default(),
            &CompileOptions::default(),
            &mut resolver,
            CsgControl::default(),
        )
        .unwrap();
        coordinates(&model.scene);
    }
}

fn paint(source: &str, material: &str, selector: FaceSelector) -> NodeDef {
    NodeDef::PaintMaterial {
        source: source.into(),
        selector,
        material: material.into(),
        assertion: Default::default(),
    }
}

fn placed(source: &str, translate: Vec3D) -> NodeDef {
    NodeDef::Transform {
        source: source.into(),
        transform: TransformDef {
            translate,
            ..Default::default()
        },
    }
}

fn difference(left: &str, right: &str) -> NodeDef {
    NodeDef::Boolean {
        op: BooleanOp::Difference,
        left: left.into(),
        right: right.into(),
        engine: None,
    }
}

struct Triangle<'a> {
    material: Option<&'a str>,
    points: [Vec3D; 3],
    normals: [Vec3D; 3],
    uv: [[f32; 2]; 3],
}

impl Triangle<'_> {
    fn center(&self) -> Vec3D {
        let [a, b, c] = self.points;
        std::array::from_fn(|axis| (a[axis] + b[axis] + c[axis]) / 3.0)
    }

    fn face_normal(&self) -> Vec3D {
        let [a, b, c] = self.points;
        normalize(cross(sub(b, a), sub(c, a))).expect("nondegenerate GLB triangle")
    }
}

fn triangles(scene: &Scene) -> impl Iterator<Item = Triangle<'_>> {
    let [mesh] = scene.meshes.as_slice() else {
        panic!(
            "expected one Boolean result mesh, got {}",
            scene.meshes.len()
        );
    };
    mesh.primitives.iter().flat_map(move |primitive| {
        assert_eq!(primitive.topology, TopologyKind::Triangles);
        let normals = primitive.normals.as_ref().expect("GLB normals");
        assert_eq!(normals.domain, AttributeDomain::Vertex);
        let uv = primitive.texcoord(0).expect("GLB TEXCOORD_0");
        assert_eq!(uv.domain, AttributeDomain::Vertex);
        let TexcoordValues::Vec2(uv) = &uv.values else {
            panic!("expected two-dimensional GLB texture coordinates");
        };
        let material = primitive.material.and_then(|id| scene[id].name.as_deref());
        (0..primitive.face_count()).map(move |face| {
            let vertices = primitive
                .triangle_corners(face)
                .unwrap()
                .map(|corner| primitive.vertex_index(corner));
            Triangle {
                material,
                points: vertices.map(|index| primitive.positions.get_f64(index)),
                normals: vertices.map(|index| normals.values[index].map(f64::from)),
                uv: vertices.map(|index| uv[index]),
            }
        })
    })
}

fn assert_closed_outward_surface(triangles: &[Triangle<'_>]) -> f64 {
    let mut edges = BTreeMap::new();
    let mut signed_volume = 0.0;
    for triangle in triangles {
        let [a, b, c] = triangle.points;
        signed_volume += dot(a, cross(b, c)) / 6.0;
        // Material and UV seams split GLB indices. Weld by meter coordinates instead.
        let [a, b, c] = triangle
            .points
            .map(|point| point.map(|value| (value / POSITION_TOLERANCE).round() as i64));
        for (from, to) in [(a, b), (b, c), (c, a)] {
            assert_ne!(from, to, "collapsed edge at {from:?}");
            let incidences = edges.entry((from.min(to), from.max(to))).or_insert([0; 2]);
            incidences[usize::from(from > to)] += 1;
        }
    }
    for (edge, incidences) in edges {
        assert_eq!(incidences, [1, 1], "unpaired oriented edge {edge:?}");
    }
    assert!(signed_volume > 0.0, "signed volume {signed_volume}");
    signed_volume
}

fn assert_flat_normals(triangle: &Triangle<'_>, face: Vec3D) {
    for normal in triangle.normals {
        assert!(
            dot(face, normal) > 0.9999,
            "normal {normal:?} disagrees with face {face:?} at {:?}",
            triangle.center()
        );
    }
}

fn assert_preview_coverage(coverage: &CoverageReport) {
    assert!(coverage.rendered_triangles > 0, "{coverage:?}");
    assert!(coverage.covered_pixel_count > 0, "{coverage:?}");
    assert_eq!(coverage.skipped_degenerate_triangles, 0, "{coverage:?}");
    assert_eq!(coverage.skipped_polygon_faces, 0, "{coverage:?}");
    assert_eq!(coverage.unrendered_point_primitives, 0, "{coverage:?}");
    assert_eq!(coverage.unrendered_line_primitives, 0, "{coverage:?}");
}

fn preview_config(mode: PreviewMode) -> PreviewConfig {
    PreviewConfig::single(PreviewView::Iso)
        .with_width(128)
        .with_height(128)
        .with_mode(mode)
}

fn rectangle([x0, z0]: [f64; 2], [x1, z1]: [f64; 2]) -> Vec<[f64; 2]> {
    vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]]
}

#[test]
fn chamfered_crate_preserves_five_recesses_and_materials_through_glb() {
    let colors = [
        (PAINTED_STEEL, [0.2, 0.35, 0.5, 1.0]),
        (DARK_METAL, [0.08, 0.08, 0.1, 1.0]),
        (ACCENT_ORANGE, [0.9, 0.35, 0.05, 1.0]),
    ];
    let mut builder = RecipeBuilder::new().named("Sci-fi cargo crate");
    for (name, base_color) in colors {
        builder = builder.material(name, {
            let mut material = MaterialDef::default();
            material.base_color = base_color;
            material
        });
    }
    builder = builder
        .define(
            "body",
            NodeDef::ChamferedBox {
                size: [8.0, 6.0, 8.0],
                chamfer: 0.5,
            },
        )
        .define(
            "steel_body",
            paint("body", PAINTED_STEEL, FaceSelector::All),
        );

    let recesses = [
        (
            "right_handle",
            [1.5, 1.25, 2.0],
            [4.25, 0.75, -1.25],
            DARK_METAL,
        ),
        (
            "left_handle",
            [1.75, 1.5, 2.25],
            [-4.375, -0.75, 1.375],
            DARK_METAL,
        ),
        (
            "front_socket",
            [1.75, 1.25, 1.75],
            [1.25, -1.0, 4.125],
            ACCENT_ORANGE,
        ),
        (
            "rear_socket",
            [2.0, 1.5, 1.5],
            [-1.5, 1.0, -4.25],
            DARK_METAL,
        ),
    ];
    let mut stock = "steel_body".to_owned();
    for (name, size, center, material) in recesses {
        let painted = format!("{name}_material");
        let cutter = format!("{name}_placement");
        let result = format!("after_{name}");
        builder = builder
            .box_part(name, size)
            .define(&painted, paint(name, material, FaceSelector::All))
            .define(&cutter, placed(&painted, center))
            .define(&result, difference(&stock, &cutter));
        stock = result;
    }

    // Subtract an annular extrusion from the top so the profile hole leaves a steel island.
    let outer_min = [-1.625, -1.125];
    let outer_max = [1.25, 0.875];
    let hole_min = [-0.875, -0.375];
    let hole_max = [0.5, 0.375];
    let mut hole = rectangle(hole_min, hole_max);
    hole.reverse();
    let recipe = builder
        .define(
            "ring",
            NodeDef::Extrude {
                profile: Profile2D {
                    outer: rectangle(outer_min, outer_max),
                    holes: vec![hole],
                },
                height: 1.5,
                top_chamfer: None,
                bottom_chamfer: None,
                top_fillet_m: None,
                bottom_fillet_m: None,
                fillet_segments: None,
            },
        )
        .define(
            "orange_ring",
            paint("ring", ACCENT_ORANGE, FaceSelector::All),
        )
        .define("top_ring", placed("orange_ring", [0.0, 3.375, 0.0]))
        .define("crate", difference(&stock, "top_ring"))
        .root(InstanceNode {
            ground: true,
            ..InstanceNode::new("crate")
        })
        .build()
        .unwrap();
    let scene = glb_roundtrip("cargo_crate.glb", &recipe);

    for (name, base_color) in colors {
        let material = scene
            .materials
            .iter()
            .find(|material| material.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("missing material {name}"));
        assert_eq!(
            material.pbr_metallic_roughness.unwrap().base_color,
            base_color,
            "{name}"
        );
    }
    let triangles: Vec<_> = triangles(&scene).collect();
    assert_closed_outward_surface(&triangles);
    let mut recess_counts = [0; 4];
    let mut ring_floor = false;
    let mut ring_inner_wall = false;
    let mut steel_island = false;
    let mut chamfer = false;
    for triangle in &triangles {
        let center = triangle.center();
        let [x, y, z] = center;
        let normal = triangle.face_normal();
        assert_flat_normals(triangle, normal);
        let hole_interior = (0..2).all(|axis| {
            let coordinate = [x, z][axis];
            coordinate > hole_min[axis] + POSITION_TOLERANCE
                && coordinate < hole_max[axis] - POSITION_TOLERANCE
        });
        let in_ring = y >= 2.625 - POSITION_TOLERANCE
            && (0..2).all(|axis| {
                let coordinate = [x, z][axis];
                (outer_min[axis] - POSITION_TOLERANCE..=outer_max[axis] + POSITION_TOLERANCE)
                    .contains(&coordinate)
            })
            && !hole_interior;
        let recess = recesses.iter().position(|(_, size, placement, _)| {
            (0..3).all(|axis| {
                (center[axis] - placement[axis]).abs() <= size[axis] * 0.5 + POSITION_TOLERANCE
            })
        });
        let expected = if let Some(index) = recess {
            recess_counts[index] += 1;
            recesses[index].3
        } else if in_ring {
            ring_floor |= (y - 2.625).abs() < POSITION_TOLERANCE;
            ring_inner_wall |= (0..2).any(|axis| {
                let point = [x, z];
                let other = 1 - axis;
                [hole_min[axis], hole_max[axis]]
                    .into_iter()
                    .any(|bound| (point[axis] - bound).abs() < POSITION_TOLERANCE)
                    && (hole_min[other]..=hole_max[other]).contains(&point[other])
            }) && y < 3.0 - POSITION_TOLERANCE;
            ACCENT_ORANGE
        } else {
            steel_island |= hole_interior && (y - 3.0).abs() < POSITION_TOLERANCE;
            chamfer |= normal.into_iter().filter(|value| value.abs() > 0.1).count() == 2;
            PAINTED_STEEL
        };
        assert_eq!(triangle.material, Some(expected), "triangle at {center:?}");
    }
    assert!(
        recess_counts.into_iter().all(|count| count > 0),
        "{recess_counts:?}"
    );
    assert!(
        ring_floor && ring_inner_wall && steel_island,
        "incomplete annular recess"
    );
    assert!(chamfer, "missing the body's beveled faces");

    let audit = audit_scene(&scene, &AuditConfig::default(), None, None).unwrap();
    assert_eq!(
        (audit.error_count(), audit.warning_count()),
        (0, 0),
        "{:?}",
        audit.findings
    );
    for mode in [
        PreviewMode::Clay,
        PreviewMode::Normals,
        PreviewMode::Wireframe,
    ] {
        let rendered = render_scene_preview(&scene, &preview_config(mode), None)
            .unwrap_or_else(|error| panic!("{mode:?} preview failed: {error}"));
        assert_preview_coverage(&rendered.report.coverage);
    }
}

#[test]
fn cylinder_cut_across_wrap_keeps_uv_branches_through_glb() {
    let recipe = RecipeBuilder::new()
        .material("curved_side", MaterialDef::default())
        .material("cut_wall", MaterialDef::default())
        .define(
            "cylinder",
            NodeDef::Cylinder {
                radius_bottom: 1.0,
                radius_top: 1.0,
                height: 3.0,
                segments: 24,
                circumscribed: false,
            },
        )
        .define(
            "marked_cylinder",
            paint("cylinder", "curved_side", FaceSelector::Tag("side".into())),
        )
        .box_part("cutter", [0.85, 1.4, 0.34])
        .define(
            "painted_cutter",
            paint("cutter", "cut_wall", FaceSelector::All),
        )
        .define("seam_cutter", placed("painted_cutter", [1.15, 0.0, 0.0]))
        .define("result", difference("marked_cylinder", "seam_cutter"))
        .root(InstanceNode::new("result"))
        .build()
        .unwrap();
    let scene = glb_roundtrip("seam_cut.glb", &recipe);

    // The caps and cutter use metric planar UVs. The wrap belongs to the curved side.
    let mut low_at_cut = false;
    let mut high_at_cut = false;
    for triangle in triangles(&scene).filter(|triangle| triangle.material == Some("curved_side")) {
        let us = triangle.uv.map(|[u, _]| u);
        assert!(
            us.into_iter().all(|u| (-1e-6..=1.0 + 1e-6).contains(&u)),
            "{us:?}"
        );
        let min = us.into_iter().fold(f32::INFINITY, f32::min);
        let max = us.into_iter().fold(f32::NEG_INFINITY, f32::max);
        assert!(max - min <= 0.5, "triangle crosses the wrap: {us:?}");
        for ([x, y, z], u) in triangle.points.into_iter().zip(us) {
            if (x - 1.0).abs() < POSITION_TOLERANCE
                && z.abs() < POSITION_TOLERANCE
                && (y.abs() - 0.7).abs() < POSITION_TOLERANCE
            {
                low_at_cut |= u < 0.01;
                high_at_cut |= u > 0.99;
            }
        }
    }
    assert!(
        low_at_cut && high_at_cut,
        "missing a UV branch at the cut's +X seam"
    );
}

#[test]
fn mirrored_nonuniform_cutter_preserves_orientation_and_planar_uvs_through_glb() {
    let placement = TransformDef {
        translate: [1.8, 0.23, -0.1],
        scale: [-0.55, 0.4, 0.65],
        ..Default::default()
    };
    let recipe = RecipeBuilder::new()
        .material("cut_metal", MaterialDef::default())
        .box_part("planar_box", [4.0; 3])
        .define(
            "cut_box",
            paint("planar_box", "cut_metal", FaceSelector::All),
        )
        .define(
            "mirrored_cutter",
            NodeDef::Transform {
                source: "cut_box".into(),
                transform: placement,
            },
        )
        .define("result", difference("planar_box", "mirrored_cutter"))
        .root(InstanceNode::new("result"))
        .build()
        .unwrap();
    let scene = glb_roundtrip("mirrored_cut.glb", &recipe);
    let triangles: Vec<_> = triangles(&scene).collect();
    let volume = assert_closed_outward_surface(&triangles);
    let expected_volume = 64.0 - 1.3 * 1.6 * 2.6;
    assert!(
        (volume - expected_volume).abs() < 1e-4,
        "volume {volume}, expected {expected_volume}"
    );

    let mut cut_planes = [false; 6];
    for triangle in &triangles {
        let face = triangle.face_normal();
        assert_flat_normals(triangle, face);
        if triangle.material != Some("cut_metal") {
            continue;
        }
        let local = triangle.points.map(|point| {
            std::array::from_fn::<_, 3, _>(|axis| {
                (point[axis] - placement.translate[axis]) / placement.scale[axis]
            })
        });
        let (plane, (axis, sign)) = (0..3)
            .flat_map(|axis| [-1.0, 1.0].map(|sign| (axis, sign)))
            .enumerate()
            .find(|&(_, (axis, sign))| {
                local
                    .iter()
                    .all(|point| (point[axis] - sign * 2.0).abs() < POSITION_TOLERANCE)
            })
            .unwrap_or_else(|| panic!("cavity triangle does not lie on a cutter plane: {local:?}"));
        cut_planes[plane] = true;
        let expected_normal = -sign * placement.scale[axis].signum();
        assert!(
            (face[axis] - expected_normal).abs() < POSITION_TOLERANCE,
            "inverted cavity winding on plane {plane}: {face:?}"
        );
        // The stock box uses one texel per meter in its face frame. Invert the placement
        // before checking that the cutter UVs still follow that original local frame.
        for (point, [u, v]) in local.into_iter().zip(triangle.uv) {
            let expected_u = 2.0 + point[(axis + 1) % 3];
            let expected_v = 2.0 + sign * point[(axis + 2) % 3];
            assert!(
                (f64::from(u) - expected_u).abs() < POSITION_TOLERANCE
                    && (f64::from(v) - expected_v).abs() < POSITION_TOLERANCE,
                "cavity UV ({u}, {v}), expected ({expected_u}, {expected_v}) at {point:?}"
            );
        }
    }
    assert_eq!(cut_planes, [false, true, true, true, true, true]);
}

#[test]
fn hinged_lid_rotates_about_its_edge_after_glb_readback() {
    let recipe = RecipeBuilder::new()
        .box_part("base_box", [4.0, 2.0, 3.0])
        .box_part("lid_slab", [4.0, 0.25, 3.0])
        .define("lid_at_hinge", placed("lid_slab", [0.0, 0.125, 1.5]))
        .root(
            InstanceNode::new("base_box").named("base").with_child(
                InstanceNode::new("lid_at_hinge")
                    .named("lid")
                    .transformed(TransformDef {
                        translate: [0.0, 1.0, -1.5],
                        ..Default::default()
                    }),
            ),
        )
        .animation(AnimationTrackDef {
            clip: Some("open".into()),
            target: "lid".into(),
            timestamps: vec![0.0, 1.0],
            interpolation: TrackInterpolation::Slerp,
            values: TrackValues::Rotation(vec![
                [0.0, 0.0, 0.0, 1.0],
                [-FRAC_1_SQRT_2, 0.0, 0.0, FRAC_1_SQRT_2],
            ]),
        })
        .build()
        .unwrap();
    let scene = glb_roundtrip("hinged_lid.glb", &recipe);
    let lid = NodeId(
        scene
            .nodes
            .iter()
            .position(|node| node.name.as_deref() == Some("lid"))
            .unwrap() as u32,
    );
    let [lid_instance] = scene[lid].mesh_instances.as_slice() else {
        panic!("expected a single mesh instance on the lid");
    };
    let lid_mesh = &scene[scene[*lid_instance].mesh];
    let positions = &lid_mesh.primitives[0].positions;
    let front_corner = (0..positions.len())
        .map(|index| Vec3::from(positions.get_f32(index)))
        .find(|point| (*point - Vec3::new(2.0, 0.0, 3.0)).length() < 1e-5)
        .expect("lid mesh has a front corner offset from the hinge axis");
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    let half_open_offset = 3.0 * FRAC_1_SQRT_2;
    for (time, expected) in [
        (0.0, Vec3::new(2.0, 1.0, 1.5)),
        (
            0.5,
            Vec3::new(2.0, 1.0 + half_open_offset, -1.5 + half_open_offset),
        ),
    ] {
        evaluator
            .evaluate_clip(&scene, AnimationClipId(0), time, &mut pose)
            .unwrap();
        let lid_world = pose.worlds()[lid];
        let pivot = lid_world.transform_point3(Vec3::ZERO);
        let corner = lid_world.transform_point3(front_corner);
        assert!(
            (pivot - Vec3::new(0.0, 1.0, -1.5)).length() < 1e-5,
            "pivot drift at {time}s: {pivot:?}"
        );
        assert!(
            (corner - expected).length() < 1e-5,
            "lid corner at {time}s: {corner:?}, expected {expected:?}"
        );
        let rendered = render_pose_preview(&scene, &pose, &preview_config(PreviewMode::Clay), None)
            .unwrap_or_else(|error| panic!("lid preview at {time}s: {error}"));
        assert_eq!(rendered.report.coverage.rendered_instances, 2);
        assert_preview_coverage(&rendered.report.coverage);
    }
}
