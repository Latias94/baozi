use baozi_core::{
    AnimationInterpolation, AnimationTarget, AnimationValues, AuthoredTransform, EulerOrder, Mat4,
    Quat, Vec3,
};
use baozi_format_fbx::FbxImporter;
use baozi_import::{FormatRegistry, ImportMode, Importer};

const TICKS: i64 = 46_186_158_000;

fn importer(mode: ImportMode) -> Importer {
    let mut registry = FormatRegistry::new();
    registry.register(FbxImporter).unwrap();
    Importer::new(registry).with_mode(mode)
}

fn fixture(model: &str, objects: &str, connections: &str, takes: &str) -> String {
    format!(
        r#"; FBX 7.4.0 project file
FBXHeaderExtension: {{ FBXVersion: 7400 }}
Objects: {{
    Model: 1, "Model::Rig", "Null" {{
        Properties70: {{ {model} }}
    }}
    {objects}
}}
Connections: {{
    C: "OO", 1,0
    {connections}
}}
Takes: {{ {takes} }}
"#
    )
}

fn array<T: ToString>(items: &[T]) -> String {
    let values: Vec<_> = items.iter().map(ToString::to_string).collect();
    format!("*{} {{ a: {} }}", items.len(), values.join(","))
}

fn curve(
    id: i64,
    times: &[i64],
    values: &[f32],
    flags: &[u32],
    tangents: &[[f32; 4]],
    refs: &[u32],
) -> String {
    let attrs: Vec<_> = tangents
        .iter()
        .flatten()
        .map(|value| value.to_bits() as i32)
        .collect();
    format!(
        r#"AnimationCurve: {id}, "AnimCurve::", "" {{
        KeyTime: {}
        KeyValueFloat: {}
        KeyAttrFlags: {}
        KeyAttrDataFloat: {}
        KeyAttrRefCount: {}
    }}"#,
        array(times),
        array(values),
        array(flags),
        array(&attrs),
        array(refs),
    )
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-5, "{actual} != {expected}");
}

#[test]
fn clips_use_named_take_bounds_and_clamp_authored_lanes() {
    let x = curve(
        5,
        &[-2 * TICKS, 2 * TICKS],
        &[0.0, 8.0],
        &[4],
        &[[0.0; 4]],
        &[2],
    );
    let source = fixture(
        r#"P: "Lcl Translation", "Lcl Translation", "", "A", 14,5,9"#,
        &format!(
            r#"AnimationStack: 2, "AnimStack::Shifted", "" {{}}
            AnimationLayer: 3, "AnimLayer::Base", "" {{}}
            AnimationCurveNode: 4, "AnimCurveNode::T", "" {{}}
            {x}"#
        ),
        r#"C: "OO", 3,2
        C: "OO", 4,3
        C: "OP", 4,1,"Lcl Translation"
        C: "OP", 5,4,"d|X""#,
        &format!(
            r#"Take: "Shifted" {{ LocalTime: {},{} }}"#,
            -TICKS,
            3 * TICKS
        ),
    );
    let scene = importer(ImportMode::Strict)
        .read_bytes("take.fbx", source.as_bytes())
        .unwrap()
        .scene;
    scene.validate().unwrap();
    let clip = &scene.animations[0];
    assert_eq!(clip.name.as_deref(), Some("Shifted"));
    assert_eq!(clip.duration, 4.0);
    assert_eq!(clip.channels.len(), 1);
    let channel = &clip.channels[0];
    assert!(matches!(
        channel.target,
        AnimationTarget::NodeTranslation(_)
    ));
    assert_eq!(channel.interpolation, AnimationInterpolation::Linear);
    assert_eq!(channel.timestamps, [0.0, 3.0, 4.0]);
    assert_eq!(
        channel.values,
        AnimationValues::Vec3(vec![[2.0, 5.0, 9.0], [8.0, 5.0, 9.0], [8.0, 5.0, 9.0]])
    );
}

#[test]
fn combines_affine_layers_on_the_union_of_linear_and_cubic_keys() {
    let base = curve(5, &[0, 2 * TICKS], &[2.0, 6.0], &[4], &[[0.0; 4]], &[2]);
    let add = curve(
        8,
        &[0, TICKS, 2 * TICKS],
        &[0.0, 8.0, 0.0],
        &[1032],
        &[[0.0; 4]],
        &[3],
    );
    let source = fixture(
        "",
        &format!(
            r#"AnimationStack: 2, "AnimStack::Mix", "" {{}}
            AnimationLayer: 3, "AnimLayer::Base", "" {{}}
            AnimationLayer: 6, "AnimLayer::Add", "" {{
                Properties70: {{ P: "Weight", "Number", "", "A", 50 }}
            }}
            AnimationCurveNode: 4, "AnimCurveNode::T", "" {{}}
            AnimationCurveNode: 7, "AnimCurveNode::T", "" {{}}
            {base} {add}"#
        ),
        r#"C: "OO", 3,2
        C: "OO", 6,2
        C: "OO", 4,3
        C: "OO", 7,6
        C: "OP", 4,1,"Lcl Translation"
        C: "OP", 7,1,"Lcl Translation"
        C: "OP", 5,4,"d|X"
        C: "OP", 8,7,"d|X""#,
        "",
    );
    let scene = importer(ImportMode::Strict)
        .read_bytes("layers.fbx", source.as_bytes())
        .unwrap()
        .scene;
    scene.validate().unwrap();
    let clip = &scene.animations[0];
    assert_eq!(clip.duration, 2.0);
    let track = &clip.channels[0];
    assert_eq!(track.timestamps, [0.0, 1.0, 2.0]);
    assert_eq!(track.interpolation, AnimationInterpolation::CubicSpline);
    let AnimationValues::Vec3(rows) = &track.values else {
        panic!("expected translation rows")
    };
    let expected = [
        ([2.0, 8.0, 2.0, 2.0], 0.25, 3.125),
        ([8.0, 6.0, 2.0, 2.0], 0.75, 6.125),
    ];
    for (index, ([start, end, out_slope, in_slope], fraction, position)) in
        expected.into_iter().enumerate()
    {
        let [a, b, c, d] = [index * 3 + 1, index * 3 + 4, index * 3 + 2, index * 3 + 3]
            .map(|i| f64::from(rows[i][0]));
        assert_eq!([a, b, c, d], [start, end, out_slope, in_slope]);
        let u = 1.0 - fraction;
        let value = u * u * (1.0 + 2.0 * fraction) * a
            + (1.0 + 2.0 * u) * fraction * fraction * b
            + u * u * fraction * c
            - u * fraction * fraction * d;
        near(value, position);
    }
}

#[test]
fn samples_shared_fixture_at_pivoted_world_coordinates() {
    let bytes = include_bytes!("fixtures/animation_linear.fbx");
    let scene = importer(ImportMode::Strict)
        .read_bytes("linear.fbx", bytes)
        .unwrap()
        .scene;
    scene.validate().unwrap();
    let clip = &scene.animations[0];
    assert_eq!(clip.duration, 2.0);
    assert_eq!(clip.channels.len(), 2);
    let t = &clip.channels[0];
    let r = &clip.channels[1];
    let (AnimationTarget::NodeTranslation(translation), AnimationTarget::NodeRotation(rotation)) =
        (&t.target, &r.target)
    else {
        panic!("expected translation and quaternion targets")
    };
    assert_eq!(t.interpolation, AnimationInterpolation::Linear);
    assert_eq!(r.interpolation, AnimationInterpolation::Slerp);
    assert_eq!(t.timestamps, [0.0, 2.0]);
    assert_eq!(r.timestamps, [0.0, 2.0]);
    let AnimationValues::Vec3(positions) = &t.values else {
        panic!("expected translations")
    };
    let AnimationValues::Quat(rotations) = &r.values else {
        panic!("expected rotations")
    };
    let mesh_host = scene.mesh_instances[0].node;
    assert_ne!(*translation, *rotation);
    assert_ne!(*rotation, mesh_host);

    // Minimum XY coordinates from the pinned ufbx oracle at these take fractions.
    for (fraction, expected) in [
        (0.37, [-0.1715248441, 0.0837682063]),
        (0.73, [0.5034874523, 0.0973053074]),
    ] {
        let mut locals: Vec<_> = scene.nodes_iter().map(|(_, node)| node.transform).collect();
        if let AuthoredTransform::Trs {
            translation: value, ..
        } = &mut locals[translation.index()]
        {
            *value = Vec3::from_array(std::array::from_fn(|axis| {
                positions[0][axis] * (1.0 - fraction) + positions[1][axis] * fraction
            }));
        }
        if let AuthoredTransform::Trs {
            rotation: value, ..
        } = &mut locals[rotation.index()]
        {
            *value = Quat::from_array(rotations[0]).slerp(Quat::from_array(rotations[1]), fraction);
        }
        let world = scene.compute_world_transforms_with(&locals)[mesh_host];
        let points = [
            Vec3::ZERO,
            Vec3::new(1.75, 0.0, 0.0),
            Vec3::new(0.0, 1.3, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ];
        let points = points.map(|point| world.transform_point3(point));
        near(
            f64::from(points.iter().map(|p| p.x).fold(f32::INFINITY, f32::min)),
            expected[0],
        );
        near(
            f64::from(points.iter().map(|p| p.y).fold(f32::INFINITY, f32::min)),
            expected[1],
        );
    }
}

#[test]
fn keeps_rotation_order_and_winding_through_quaternion_sampling() {
    let x = curve(5, &[0, TICKS], &[0.0, 720.0], &[4], &[[0.0; 4]], &[2]);
    let y = curve(6, &[0, TICKS], &[0.0, 90.0], &[4], &[[0.0; 4]], &[2]);
    let source = fixture(
        r#"P: "Lcl Rotation", "Lcl Rotation", "", "A", 0,0,30
        P: "RotationActive", "bool", "", "", 1
        P: "RotationOrder", "enum", "", "", 1"#,
        &format!(
            r#"AnimationStack: 2, "AnimStack::Rotation", "" {{}}
        AnimationLayer: 3, "AnimLayer::Base", "" {{}}
        AnimationCurveNode: 4, "AnimCurveNode::R", "" {{}}
        {x} {y}"#
        ),
        r#"C: "OO", 3,2
        C: "OO", 4,3
        C: "OP", 4,1,"Lcl Rotation"
        C: "OP", 5,4,"d|X"
        C: "OP", 6,4,"d|Y""#,
        "",
    );
    let scene = importer(ImportMode::Strict)
        .read_bytes("spin.fbx", source.as_bytes())
        .unwrap()
        .scene;
    let channel = &scene.animations[0].channels[0];
    assert_eq!(channel.interpolation, AnimationInterpolation::Slerp);
    let AnimationValues::Quat(rows) = &channel.values else {
        panic!("expected rotation samples")
    };
    for time in [0.07, 0.136, 0.371, 0.732, 0.96] {
        let next = channel.timestamps.partition_point(|&tick| tick <= time);
        let previous = next - 1;
        let [start, end] = [channel.timestamps[previous], channel.timestamps[next]];
        let fraction = ((time - start) / (end - start)) as f32;
        let actual = Quat::from_array(rows[previous]).slerp(Quat::from_array(rows[next]), fraction);
        // FBX XZY applies X, then Z, then Y to a point.
        let expected = EulerOrder::Yzx
            .to_quat([(720.0 * time) as f32, (90.0 * time) as f32, 30.0].map(f32::to_radians));
        let matrix = |rotation| Mat4::from_trs(Vec3::ZERO, rotation, Vec3::ONE);
        let direction = Vec3::new(0.2, 0.3, -0.5);
        assert!(
            (matrix(actual).transform_point3(direction)
                - matrix(expected).transform_point3(direction))
            .length()
                < 3e-5
        );
    }
}

#[test]
fn recovers_discontinuous_mixed_track_without_losing_independent_steps() {
    let translation = curve(
        7,
        &[0, TICKS, 2 * TICKS],
        &[10.0, 20.0, 30.0],
        &[2, 4],
        &[[0.0; 4]; 2],
        &[1, 2],
    );
    let scale = curve(
        8,
        &[0, TICKS, 2 * TICKS],
        &[1.0, 2.0, 3.0],
        &[2],
        &[[0.0; 4]],
        &[3],
    );
    let source = fixture(
        "",
        &format!(
            r#"AnimationStack: 2, "AnimStack::Mixed", "" {{}}
        AnimationLayer: 3, "AnimLayer::Base", "" {{}}
        AnimationCurveNode: 4, "AnimCurveNode::T", "" {{}}
        AnimationCurveNode: 5, "AnimCurveNode::S", "" {{}}
        {translation} {scale}"#
        ),
        r#"C: "OO", 3,2
        C: "OO", 4,3
        C: "OO", 5,3
        C: "OP", 4,1,"Lcl Translation"
        C: "OP", 5,1,"Lcl Scaling"
        C: "OP", 7,4,"d|X"
        C: "OP", 8,5,"d|X""#,
        "",
    );
    let error = importer(ImportMode::Strict)
        .read_bytes("mixed.fbx", source.as_bytes())
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("mixed jumps and continuous segments"),
        "{error}"
    );
    let report = importer(ImportMode::Lenient)
        .read_bytes("mixed.fbx", source.as_bytes())
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "fbx.animation_channel")
    );
    report.scene.validate().unwrap();
    let clip = &report.scene.animations[0];
    assert_eq!(clip.duration, 2.0);
    assert_eq!(clip.channels.len(), 1);
    let track = &clip.channels[0];
    assert!(matches!(track.target, AnimationTarget::NodeScale(_)));
    assert_eq!(track.interpolation, AnimationInterpolation::Step);
    assert_eq!(track.timestamps, [0.0, 1.0, 2.0]);
    assert_eq!(
        track.values,
        AnimationValues::Vec3(vec![[1.0; 3], [2.0, 1.0, 1.0], [3.0, 1.0, 1.0]])
    );
}

#[test]
fn groups_morph_weights_with_authored_defaults_for_all_mesh_instances() {
    let weight = curve(8, &[0, 2 * TICKS], &[20.0, 80.0], &[4], &[[0.0; 4]], &[2]);
    let source = fixture(
        "",
        &format!(
            r#"AnimationStack: 2, "AnimStack::Shape", "" {{}}
        AnimationLayer: 3, "AnimLayer::Base", "" {{}}
        AnimationCurveNode: 4, "AnimCurveNode::DeformPercent", "" {{}}
        Geometry: 10, "Geometry::Mesh", "Mesh" {{
            Vertices: *9 {{ a: 0,0,0,1,0,0,0,1,0 }}
            PolygonVertexIndex: *3 {{ a: 0,1,-3 }}
        }}
        Model: 11, "Model::Second", "Mesh" {{}}
        Deformer: 12, "Deformer::Blend", "BlendShape" {{}}
        Deformer: 13, "SubDeformer::Bend", "BlendShapeChannel" {{
            DeformPercent: 20
            FullWeights: *1 {{ a: 100 }}
        }}
        Deformer: 14, "SubDeformer::Lift", "BlendShapeChannel" {{
            DeformPercent: 30
            FullWeights: *1 {{ a: 100 }}
        }}
        Geometry: 15, "Geometry::Bend", "Shape" {{
            Indexes: *1 {{ a: 0 }}
            Vertices: *3 {{ a: 1,0,0 }}
        }}
        Geometry: 16, "Geometry::Lift", "Shape" {{
            Indexes: *1 {{ a: 1 }}
            Vertices: *3 {{ a: 0,1,0 }}
        }}
        {weight}"#
        ),
        r#"C: "OO", 11,0
        C: "OO", 10,1
        C: "OO", 10,11
        C: "OO", 12,10
        C: "OO", 13,12
        C: "OO", 14,12
        C: "OO", 15,13
        C: "OO", 16,14
        C: "OO", 3,2
        C: "OO", 4,3
        C: "OP", 4,13,"DeformPercent"
        C: "OP", 8,4,"d|DeformPercent""#,
        "",
    );
    let scene = importer(ImportMode::Strict)
        .read_bytes("shape.fbx", source.as_bytes())
        .unwrap()
        .scene;
    scene.validate().unwrap();
    let clip = &scene.animations[0];
    assert_eq!(clip.channels.len(), 2);
    assert_eq!(scene.mesh_instances.len(), 2);
    for ((id, _), channel) in scene.mesh_instances_iter().zip(&clip.channels) {
        assert_eq!(
            channel.target,
            AnimationTarget::MeshInstanceMorphWeights(id)
        );
        assert_eq!(channel.interpolation, AnimationInterpolation::Linear);
        assert_eq!(channel.timestamps, [0.0, 2.0]);
        assert_eq!(
            channel.values,
            AnimationValues::MorphWeights {
                target_count: 2,
                values: vec![0.2, 0.3, 0.8, 0.3]
            }
        );
    }
}
