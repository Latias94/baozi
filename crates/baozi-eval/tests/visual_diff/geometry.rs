use baozi_core::{
    AttributeDomain, AuthoredTransform, Axis, CancellationToken, ColorChannel, ColorInterpretation,
    FrontFaceWinding, Handedness, InfluenceRows, LogicalMesh, Mat4, Node, Primitive, Quat, Scene,
    SceneSpace, Skin, TopologyKind, TypedAttribute, UvOrigin,
};
use baozi_eval::EvalError;
use baozi_eval::preview::{
    PreviewView, SpaceResolutionReport, VisualBounds, VisualDiffFailure, VisualDiffMode,
    VisualDiffVerdict, VisualFraming, capture_scene_comparison,
};

use crate::{capture, compare, config, quad, unplaced};

const POINTS: [[f64; 3]; 4] = [[0.0; 3], [3.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 1.0]];
const FACES: [[usize; 3]; 4] = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
const AXIS_COLORS: [[f32; 4]; 4] = [
    [1.0, 1.0, 1.0, 1.0],
    [1.0, 0.0, 0.0, 1.0],
    [0.0, 1.0, 0.0, 1.0],
    [0.0, 0.0, 1.0, 1.0],
];

fn tetrahedron(points: [[f64; 3]; 4], clockwise: bool) -> Primitive {
    let mut primitive = Primitive::new(TopologyKind::Triangles, points.to_vec().into());
    primitive.indices = Some(
        FACES
            .into_iter()
            .flat_map(|[a, b, c]| if clockwise { [a, c, b] } else { [a, b, c] })
            .map(|index| index as u32)
            .collect(),
    );
    primitive.colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::LinearColor,
        AXIS_COLORS.to_vec(),
    ));
    primitive
}

fn tetra_scene(points: [[f64; 3]; 4], space: SceneSpace, clockwise: bool) -> Scene {
    let mut scene = unplaced(vec![tetrahedron(points, clockwise)]);
    scene.space = space;
    scene
}

fn mirror([x, y, z]: [f64; 3]) -> [f64; 3] {
    [-x, y, z]
}

fn negative_x_node() -> Node {
    let mut node = Node::new();
    node.transform = AuthoredTransform::Trs {
        translation: [0.0; 3].into(),
        rotation: Quat::IDENTITY,
        scale: [-1.0, 1.0, 1.0].into(),
    };
    node
}

#[test]
fn wide_parent_keeps_a_meter_of_child_or_instance_translation() {
    let origin = 2.0_f32.powi(36);
    let transform = |x| AuthoredTransform::Trs {
        translation: [x, 0.0, 0.0].into(),
        rotation: Quat::IDENTITY,
        scale: [1.0; 3].into(),
    };
    let scene = |child_x, instance_x| {
        let mut scene = unplaced(vec![quad(0.0)]);
        let mesh = scene.meshes_iter().next().unwrap().0;
        let mut parent = Node::new();
        parent.transform = transform(origin);
        let parent = scene.add_root_node(parent);
        let mut child = Node::new();
        child.transform = transform(child_x);
        let child = scene.add_child_node(parent, child).unwrap();
        let instance = scene.add_mesh_instance(child, mesh).unwrap();
        scene[instance].instance_transforms = Some(vec![transform(instance_x)]);
        scene
    };
    let left = scene(0.0, 0.0);
    for right in [scene(1.0, 0.0), scene(0.0, 1.0)] {
        let result = compare(&left, &right, &config(PreviewView::Front, 64));
        assert_eq!(result.verdict, VisualDiffVerdict::Different);
        let left_min = result.left_coverage.visible_bounds_m.unwrap().min[0];
        let right_min = result.right_coverage.visible_bounds_m.unwrap().min[0];
        assert_eq!(right_min - left_min, 1.0);
        assert!(result.panels[0].silhouette_iou < 0.5);
    }
}

#[test]
fn self_intersecting_pentagram_is_counted_as_a_skipped_polygon() {
    let positions: Vec<_> = (0..5)
        .map(|i| {
            let angle = std::f64::consts::TAU * f64::from(i) / 5.0;
            [angle.cos(), angle.sin(), 0.0]
        })
        .collect();
    let mut polygon = Primitive::new(TopologyKind::Polygons, positions.into());
    polygon.polygon_face_sizes = Some(vec![5]);
    polygon.indices = Some(vec![0, 1, 2, 3, 4]);
    let cfg = config(PreviewView::Front, 64);
    let convex = capture(&unplaced(vec![polygon.clone()]), &cfg);
    assert_eq!(convex.coverage.rendered_triangles, 3);

    polygon.indices = Some(vec![0, 2, 4, 1, 3]);
    let star = capture(&unplaced(vec![polygon]), &cfg);
    assert_eq!(star.coverage.skipped_polygon_faces, 1);
    assert_eq!(star.coverage.rendered_triangles, 0);
    assert!(star.surface.surface_mask.iter().all(|&mask| mask == 0));
}

#[test]
fn partial_space_infers_orthogonal_axes_and_reports_every_default() {
    let cfg = config(PreviewView::Iso, 64);
    let canonical = tetra_scene(POINTS, SceneSpace::GLTF, false);
    let cases = [
        (
            SceneSpace::UNKNOWN,
            POINTS,
            SpaceResolutionReport::default(),
        ),
        (
            SceneSpace {
                up_axis: Some(Axis::PosZ),
                ..SceneSpace::UNKNOWN
            },
            POINTS.map(|[x, y, z]| [-x, z, y]),
            resolved_axes(Axis::PosZ, Axis::PosY, false, true),
        ),
        (
            SceneSpace {
                up_axis: Some(Axis::NegZ),
                ..SceneSpace::UNKNOWN
            },
            POINTS.map(|[x, y, z]| [x, z, -y]),
            resolved_axes(Axis::NegZ, Axis::PosY, false, true),
        ),
        (
            SceneSpace {
                front_axis: Some(Axis::NegY),
                ..SceneSpace::UNKNOWN
            },
            POINTS.map(|[x, y, z]| [x, -z, y]),
            resolved_axes(Axis::PosZ, Axis::NegY, true, false),
        ),
    ];
    for (space, points, expected) in cases {
        let result = compare(&canonical, &tetra_scene(points, space, false), &cfg);
        assert!(result.verdict.is_match(), "{:?}", result.failure_reasons);
        let left = result.left_coverage.space;
        assert_eq!(left.up_axis, Axis::PosY);
        assert_eq!(left.front_axis, Axis::PosZ);
        assert_eq!(left.handedness, Handedness::RightHanded);
        assert_eq!(left.front_face_winding, FrontFaceWinding::CounterClockwise);
        assert_eq!(left.uv_origin, UvOrigin::TopLeft);
        assert_eq!(left.unit_scale_to_meters, 1.0);
        assert!(!left.up_axis_inferred && !left.front_axis_inferred && !left.handedness_inferred);
        assert!(
            !left.front_face_winding_inferred
                && !left.uv_origin_inferred
                && !left.unit_scale_inferred
        );
        assert_eq!(result.right_coverage.space, expected);
        assert_eq!(result.panels[0].depth_delta_max_m, Some(0.0));
        assert_eq!(result.panels[0].delta_e_max, Some(0.0));
    }
}

fn resolved_axes(
    up: Axis,
    front: Axis,
    infer_up: bool,
    infer_front: bool,
) -> SpaceResolutionReport {
    let mut report = SpaceResolutionReport::default();
    report.up_axis = up;
    report.front_axis = front;
    report.up_axis_inferred = infer_up;
    report.front_axis_inferred = infer_front;
    report
}

#[test]
fn canonical_basis_counts_handedness_and_declared_winding_once() {
    let cfg = config(PreviewView::Iso, 64);
    let canonical = tetra_scene(POINTS, SceneSpace::GLTF, false);
    for handedness in [Handedness::RightHanded, Handedness::LeftHanded] {
        for winding in [
            FrontFaceWinding::CounterClockwise,
            FrontFaceWinding::Clockwise,
        ] {
            let space = SceneSpace {
                handedness: Some(handedness),
                front_face_winding: Some(winding),
                ..SceneSpace::GLTF
            };
            let points = if handedness == Handedness::LeftHanded {
                POINTS.map(mirror)
            } else {
                POINTS
            };
            let source = tetra_scene(points, space, winding == FrontFaceWinding::Clockwise);
            let result = compare(&canonical, &source, &cfg);
            assert!(
                result.equal,
                "{handedness:?} {winding:?}: {:?}",
                result.failure_reasons
            );
            assert_eq!(result.panels[0].backface_xor_pixels, 0);
            assert_eq!(result.panels[0].right_backface_pixels, 0);
            assert_eq!(result.right_coverage.reflected_faces, 0);
        }
    }
}

#[test]
fn tetrahedron_reflection_under_negative_parent_is_counted_once() {
    let cfg = config(PreviewView::Iso, 64);
    let canonical = tetra_scene(POINTS, SceneSpace::GLTF, false);
    // Source LH axes mirror X. The parent mirrors it again. Reverse source
    // corners so the placement correction restores canonical winding.
    let mut source = tetra_scene(
        POINTS,
        SceneSpace {
            handedness: Some(Handedness::LeftHanded),
            ..SceneSpace::GLTF
        },
        true,
    );
    let mesh = source.meshes_iter().next().unwrap().0;
    let parent = source.add_root_node(negative_x_node());
    let owner = source.add_child_node(parent, Node::new()).unwrap();
    source.add_mesh_instance(owner, mesh).unwrap();

    let result = compare(&canonical, &source, &cfg);
    assert!(result.equal, "{:?}", result.failure_reasons);
    assert_eq!(result.right_coverage.reflected_faces, 4);
    assert_eq!(result.panels[0].right_backface_pixels, 0);
    assert_eq!(result.panels[0].delta_e_max, Some(0.0));
}

#[test]
fn tetrahedron_skin_reflection_preserves_facing_on_reflected_and_unskinned_faces() {
    let cfg = config(PreviewView::Front, 64);
    let canonical = tetra_scene(POINTS, SceneSpace::GLTF, false);
    let mut positions = Vec::new();
    let mut colors = Vec::new();
    for (face, mut corners) in FACES.into_iter().enumerate() {
        let reflected = face == 3;
        if reflected {
            corners.swap(1, 2);
        }
        for vertex in corners {
            let point = POINTS[vertex];
            positions.push(if reflected { mirror(point) } else { point });
            colors.push(AXIS_COLORS[vertex]);
        }
    }
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    primitive.colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::LinearColor,
        colors,
    ));
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));
    let mut source = Scene::new();
    let joint = source.add_root_node(negative_x_node());
    let skin = source.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    let mesh = source.add_mesh(LogicalMesh::new(vec![primitive]));
    let owner = source.add_root_node(Node::new());
    let instance = source.add_mesh_instance(owner, mesh).unwrap();
    source[instance].skin = Some(skin);

    let result = compare(&canonical, &source, &cfg);
    assert!(result.equal, "{:?}", result.failure_reasons);
    assert_eq!(result.right_coverage.reflected_faces, 1);
    assert_eq!(result.panels[0].right_backface_pixels, 0);
    assert_eq!(result.panels[0].delta_e_max, Some(0.0));
}

#[test]
fn framing_excludes_unused_vertices_and_filtered_faces() {
    let original = tetra_scene(POINTS, SceneSpace::GLTF, false);
    let mut extra = original.clone();
    let tetrahedron = &mut extra.meshes[0].primitives[0];
    tetrahedron.positions = POINTS
        .into_iter()
        .chain([[90_000.0; 3]])
        .collect::<Vec<_>>()
        .into();
    tetrahedron.colors[0].values.push([1.0; 4]);
    let mut concave = Primitive::new(
        TopologyKind::Polygons,
        vec![
            [100.0, 100.0, 0.0],
            [103.0, 100.0, 0.0],
            [101.5, 101.0, 0.0],
            [103.0, 103.0, 0.0],
            [100.0, 103.0, 0.0],
        ]
        .into(),
    );
    concave.polygon_face_sizes = Some(vec![5]);
    let degenerate = Primitive::new(
        TopologyKind::Triangles,
        vec![[-100.0; 3], [-50.0; 3], [0.0; 3]].into(),
    );
    extra.meshes[0].primitives.extend([concave, degenerate]);

    let cfg = config(PreviewView::Iso, 64);
    let result = compare(&original, &extra, &cfg);
    assert!(result.equal, "{:?}", result.failure_reasons);
    assert_eq!(
        result.panels[0].left_frustum,
        capture(&original, &cfg).frustum
    );
    assert_eq!(
        result.panels[0].right_frustum,
        result.panels[0].left_frustum
    );
    assert_eq!(
        result.left_coverage.visible_bounds_m,
        result.right_coverage.visible_bounds_m
    );
    assert_eq!(
        result.right_coverage.full_bounds_m,
        Some(VisualBounds {
            min: [-100.0; 3],
            max: [90_000.0; 3]
        })
    );
    assert_eq!(result.right_coverage.rendered_faces, 4);
    assert_eq!(result.right_coverage.skipped_polygon_faces, 1);
    assert_eq!(result.right_coverage.skipped_degenerate_triangles, 1);
}

#[test]
fn shared_meters_catch_a_thousandfold_unit_error() {
    let meter = tetra_scene(POINTS, SceneSpace::GLTF, false);
    let mut millimeter = tetra_scene(
        POINTS.map(|point| point.map(|value| value * 1000.0)),
        SceneSpace {
            unit_scale_to_meters: Some(0.001),
            ..SceneSpace::GLTF
        },
        false,
    );
    let mut cfg = config(PreviewView::Front, 96);
    assert!(compare(&meter, &millimeter, &cfg).equal);

    millimeter.space.unit_scale_to_meters = Some(1.0);
    let shared = compare(&meter, &millimeter, &cfg);
    assert_eq!(shared.verdict, VisualDiffVerdict::Different);
    assert!(shared.panels[0].silhouette_iou < 0.01);
    let extent = shared.right_coverage.visible_bounds_m.unwrap().max;
    assert_eq!(extent, [3000.0, 2000.0, 1000.0]);

    cfg.framing = VisualFraming::PerSceneFit;
    let independent = compare(&meter, &millimeter, &cfg);
    assert!(independent.equal && independent.independent_framing);
    let panel = &independent.panels[0];
    assert_eq!(panel.silhouette_iou, 1.0);
    assert_eq!(
        [
            panel.depth_delta_p95_m,
            panel.depth_delta_p99_m,
            panel.depth_delta_max_m,
            panel.depth_delta_p99_fraction
        ],
        [None; 4]
    );
}

#[test]
fn invalid_unit_scales_and_overflowing_canonical_positions_are_rejected() {
    let mut scene = tetra_scene(POINTS, SceneSpace::GLTF, false);
    let cfg = config(PreviewView::Front, 16);
    let cancel = CancellationToken::new();
    for unit_scale in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        scene.space.unit_scale_to_meters = Some(unit_scale);
        assert!(matches!(
            capture_scene_comparison(&scene, &cfg, &cancel),
            Err(EvalError::InvalidData(_))
        ));
    }
    scene.space.unit_scale_to_meters = Some(f64::MAX);
    assert!(matches!(
        capture_scene_comparison(&scene, &cfg, &cancel),
        Err(EvalError::NonFinite(_))
    ));
}

#[test]
fn metric_depth_survives_recentering_a_large_world_offset() {
    let plane = |z| {
        let mut primitive = quad(z);
        primitive.positions = (0..4)
            .map(|index| {
                let [x, y, z] = primitive.positions.get_f64(index);
                [1e12 + x, -1e12 + y, 1e12 + z]
            })
            .collect::<Vec<_>>()
            .into();
        unplaced(vec![primitive])
    };
    let (left, right) = (plane(0.0), plane(0.25));
    let cfg = config(PreviewView::Front, 64);
    let result = compare(&left, &right, &cfg);
    let panel = &result.panels[0];
    assert_eq!(panel.left_frustum.origin_m, [1e12, -1e12, 1e12 + 0.125]);
    assert_eq!(panel.silhouette_iou, 1.0);
    assert_eq!(panel.depth_delta_p95_m, Some(0.25));
    assert_eq!(panel.depth_delta_p99_m, Some(0.25));
    assert_eq!(panel.depth_delta_max_m, Some(0.25));
    assert_eq!(
        result.failure_reasons,
        [VisualDiffFailure::DepthDeltaP99Fraction(PreviewView::Front)]
    );
}

#[test]
fn flipped_authored_normals_and_flipped_winding_fail_different_metrics() {
    let mut square = quad(0.0);
    square.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 4],
    ));
    let original = unplaced(vec![square.clone()]);
    let mut normals = square.clone();
    normals
        .normals
        .as_mut()
        .unwrap()
        .values
        .fill([0.0, 0.0, -1.0]);
    for corners in square.indices.as_mut().unwrap().as_chunks_mut::<3>().0 {
        corners.swap(1, 2);
    }
    let mut cfg = config(PreviewView::Front, 64);
    cfg.mode = VisualDiffMode::Normals;

    let flipped_normal = compare(&original, &unplaced(vec![normals]), &cfg);
    assert_eq!(flipped_normal.verdict, VisualDiffVerdict::Different);
    assert!(flipped_normal.panels[0].delta_e_p99.unwrap() > 20.0);
    assert_eq!(flipped_normal.panels[0].backface_xor_pixels, 0);
    assert!(
        flipped_normal
            .failure_reasons
            .contains(&VisualDiffFailure::DeltaEP99(PreviewView::Front))
    );

    let flipped_winding = compare(&original, &unplaced(vec![square]), &cfg);
    assert_eq!(flipped_winding.verdict, VisualDiffVerdict::Different);
    assert_eq!(flipped_winding.panels[0].delta_e_max, Some(0.0));
    assert_eq!(flipped_winding.panels[0].backface_xor_ratio, 1.0);
    assert_eq!(
        flipped_winding.failure_reasons,
        [VisualDiffFailure::BackfaceXorRatio(PreviewView::Front)]
    );
}
