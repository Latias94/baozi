use std::collections::BTreeMap;

use baozi_core::{
    AuthoredTransform, LogicalMesh, Material, Node, Primitive, Quat, Scene, SceneSpace,
    ShadingModel, ToonFactors, ToonOutlineWidthMode, TopologyKind, Vec3,
    vrm::{
        VrmAimAxis, VrmAvatar, VrmCapsule, VrmCollider, VrmColliderGroup, VrmColliderShape,
        VrmConstraintKind, VrmData, VrmExpression, VrmExpressions, VrmFirstPerson, VrmHumanBone,
        VrmHumanoid, VrmLookAt, VrmLookAtRange, VrmNodeConstraint, VrmNodeConstraintBinding,
        VrmRollAxis, VrmSpecVersion, VrmSphere, VrmSpring, VrmSpringBone, VrmSpringJoint,
        VrmTextureTransformBind,
    },
};
use baozi_postprocess::{ConvertSpace, FlipUVs, NormalizeVrm, PassContext, PostProcessPass};

fn named_node(name: &str, translation: Vec3) -> Node {
    let mut node = Node::new();
    node.name = Some(name.into());
    node.transform = AuthoredTransform::Trs {
        translation,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    node
}

fn sample_vrm_scene(version: VrmSpecVersion) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;

    let hips = scene.add_root_node(named_node("hips", Vec3::ZERO));
    let head = scene
        .add_child_node(hips, named_node("head", Vec3::new(0.0, 1.5, 0.0)))
        .unwrap();
    let hair_root = scene
        .add_child_node(head, named_node("hair_0", Vec3::new(0.1, 0.0, -0.1)))
        .unwrap();
    let hair_mid = scene
        .add_child_node(hair_root, named_node("hair_1", Vec3::new(0.0, -0.2, 0.0)))
        .unwrap();

    // Nose vertex facing -Z (VRM 0.x) or +Z (VRM 1.0)
    let nose_z = if version == VrmSpecVersion::V0 {
        -0.25
    } else {
        0.25
    };
    let mesh = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 1.5, nose_z], [0.1, 1.5, 0.0], [0.0, 1.6, 0.0]].into(),
    )]));
    scene.add_mesh_instance(hips, mesh).unwrap();

    let mut world_outline_mat = Material::default();
    world_outline_mat.shading_model = ShadingModel::Toon;
    let mut world_toon = ToonFactors::default();
    world_toon.outline_width_mode = ToonOutlineWidthMode::WorldCoordinates;
    world_toon.outline_width = 0.02;
    world_outline_mat.toon = Some(world_toon);
    let mat_world = scene.add_material(world_outline_mat);

    let mut screen_outline_mat = Material::default();
    screen_outline_mat.shading_model = ShadingModel::Toon;
    let mut screen_toon = ToonFactors::default();
    screen_toon.outline_width_mode = ToonOutlineWidthMode::ScreenCoordinates;
    screen_toon.outline_width = 0.05;
    screen_outline_mat.toon = Some(screen_toon);
    scene.add_material(screen_outline_mat);

    let ext_version = if version == VrmSpecVersion::V0 {
        "0.0"
    } else {
        "1.0"
    };
    let mut avatar = VrmAvatar::new(ext_version);
    avatar.humanoid = Some(VrmHumanoid::new(BTreeMap::from([
        ("hips".into(), VrmHumanBone::new(hips)),
        ("head".into(), VrmHumanBone::new(head)),
    ])));
    let mut look_at = VrmLookAt::default();
    look_at.offset_from_head_bone = Some([0.0, 0.06, 0.05]);
    let mut range = VrmLookAtRange::default();
    range.input_max_value = Some(90.0);
    range.output_scale = Some(10.0);
    look_at.range_map_horizontal_inner = Some(range);
    avatar.look_at = Some(look_at);
    let mut fp = VrmFirstPerson::new(Vec::new());
    fp.first_person_bone = (version == VrmSpecVersion::V0).then_some(head);
    avatar.first_person = Some(fp);

    let mut expr = VrmExpression::default();
    expr.texture_transform_binds
        .push(VrmTextureTransformBind::new(
            mat_world,
            [1.0, 0.5],
            [0.0, 0.25],
        ));
    let mut expressions = VrmExpressions::default();
    expressions.preset.insert("happy".into(), expr);
    avatar.expressions = Some(expressions);

    let mut spring_bone = VrmSpringBone::new(ext_version);
    spring_bone.colliders.push(VrmCollider::new(
        head,
        VrmColliderShape::new(Some(VrmSphere::new([0.1, 0.2, 0.3], 0.08)), None),
    ));
    spring_bone.colliders.push(VrmCollider::new(
        head,
        VrmColliderShape::new(
            None,
            Some(VrmCapsule::new([0.0, 0.1, 0.2], 0.05, [0.0, -0.1, 0.4])),
        ),
    ));
    spring_bone
        .collider_groups
        .push(VrmColliderGroup::new(vec![0, 1]));

    let mut j0 = VrmSpringJoint::new(hair_root);
    j0.hit_radius = 0.02;
    j0.stiffness = 1.5;
    j0.gravity_power = 0.5;
    j0.gravity_dir = [0.0, -1.0, 0.2];
    let mut j1 = VrmSpringJoint::new(hair_mid);
    j1.hit_radius = 0.02;
    j1.stiffness = 1.0;
    j1.gravity_power = 0.25;
    j1.gravity_dir = [0.0, -1.0, 0.2];
    let mut spring = VrmSpring::new(vec![j0, j1]);
    spring.collider_groups = vec![0];
    spring.center = Some(hips);
    spring_bone.springs.push(spring);

    let mut vrm = VrmData::new(version);
    vrm.avatar = Some(avatar);
    vrm.spring_bone = Some(spring_bone);
    vrm.node_constraints = vec![
        VrmNodeConstraintBinding::new(
            hair_root,
            VrmNodeConstraint::new(head, 0.5, VrmConstraintKind::Aim(VrmAimAxis::PositiveZ)),
        ),
        VrmNodeConstraintBinding::new(
            hair_mid,
            VrmNodeConstraint::new(head, 0.75, VrmConstraintKind::Roll(VrmRollAxis::X)),
        ),
    ];
    scene.vrm = Some(Box::new(vrm));
    scene.validate().unwrap();
    scene
}

#[test]
fn convert_space_transforms_vrm_vectors_radii_constraints_and_world_outline() {
    let mut scene = sample_vrm_scene(VrmSpecVersion::V1);
    let mut target = SceneSpace::WGPU;
    target.unit_scale_to_meters = Some(0.01); // meters -> cm (100x)
    ConvertSpace::new(target)
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    scene.validate().unwrap();

    // GLTF (+Z front) -> WGPU (-Z front) rotates 180 deg around Y (x -> -x, y -> y, z -> -z) and scales 100x.
    let vrm = scene.vrm.as_deref().unwrap();
    let look_at_offset = vrm
        .avatar
        .as_ref()
        .unwrap()
        .look_at
        .as_ref()
        .unwrap()
        .offset_from_head_bone
        .unwrap();
    assert!((look_at_offset[0] - 0.0).abs() < 1e-4);
    assert!((look_at_offset[1] - 6.0).abs() < 1e-4);
    assert!((look_at_offset[2] - -5.0).abs() < 1e-4);

    let sb = vrm.spring_bone.as_ref().unwrap();
    let sphere = sb.colliders[0].shape.sphere.as_ref().unwrap();
    assert!((sphere.offset[0] - -10.0).abs() < 1e-4);
    assert!((sphere.offset[1] - 20.0).abs() < 1e-4);
    assert!((sphere.offset[2] - -30.0).abs() < 1e-4);
    assert!((sphere.radius - 8.0).abs() < 1e-4);

    let capsule = sb.colliders[1].shape.capsule.as_ref().unwrap();
    assert!((capsule.tail[2] - -40.0).abs() < 1e-4);
    assert!((capsule.radius - 5.0).abs() < 1e-4);

    let joint = &sb.springs[0].joints[0];
    assert!((joint.gravity_dir[1] - -1.0).abs() < 1e-5);
    assert!((joint.gravity_dir[2] - -0.2).abs() < 1e-5);
    assert!((joint.hit_radius - 2.0).abs() < 1e-4);
    assert!((joint.stiffness - 150.0).abs() < 1e-3);
    assert!((joint.gravity_power - 50.0).abs() < 1e-3);

    assert_eq!(
        vrm.node_constraints[0].constraint.kind,
        VrmConstraintKind::Aim(VrmAimAxis::NegativeZ)
    );
    assert_eq!(
        vrm.node_constraints[1].constraint.kind,
        VrmConstraintKind::Roll(VrmRollAxis::X)
    );

    // WorldCoordinates outline scales by 100x; ScreenCoordinates stays untouched.
    assert!((scene.materials[0].toon.unwrap().outline_width - 2.0).abs() < 1e-4);
    assert!((scene.materials[1].toon.unwrap().outline_width - 0.05).abs() < 1e-6);

    // FlipUVs updates VRM expression texture transform binds.
    FlipUVs.run(&mut scene, &mut PassContext::new()).unwrap();
    let bind = &scene
        .vrm
        .as_deref()
        .unwrap()
        .avatar
        .as_ref()
        .unwrap()
        .expressions
        .as_ref()
        .unwrap()
        .preset["happy"]
        .texture_transform_binds[0];
    assert_eq!(bind.scale, [1.0, 0.5]);
    assert!((bind.offset[1] - 0.25).abs() < 1e-6); // 1.0 - 0.5 - 0.25 = 0.25
}

#[test]
fn normalize_vrm_upgrades_v0_orientation_and_materializes_7cm_tail() {
    let mut v0 = sample_vrm_scene(VrmSpecVersion::V0);
    let original_nodes = v0.nodes.len();
    let stats = NormalizeVrm::default()
        .run_with_stats(&mut v0, &mut PassContext::new())
        .unwrap();
    v0.validate().unwrap();

    assert!(stats.upgraded_from_v0);
    assert!(stats.rotated_180);
    assert_eq!(stats.tail_nodes_added, 1);
    assert_eq!(v0.nodes.len(), original_nodes + 1);
    assert_eq!(v0.space, SceneSpace::GLTF);

    let vrm = v0.vrm.as_deref().unwrap();
    assert_eq!(vrm.spec_version, VrmSpecVersion::V1);
    assert_eq!(vrm.avatar.as_ref().unwrap().spec_version, "1.0");
    assert!(
        vrm.avatar
            .as_ref()
            .unwrap()
            .first_person
            .as_ref()
            .unwrap()
            .first_person_bone
            .is_none()
    );

    // Nose vertex rotated from -0.25 to +0.25 (+Z front, matching VRM 1.0!).
    let nose = v0.meshes[0].primitives[0].positions.get_f64(0);
    assert!((nose[2] - 0.25).abs() < 1e-6);

    // Explicit 7 cm tail appended along the incoming hair direction (downward -Y).
    let sb = vrm.spring_bone.as_ref().unwrap();
    assert_eq!(sb.spec_version, "1.0");
    assert_eq!(sb.springs[0].joints.len(), 3);
    let tail_id = sb.springs[0].joints[2].node;
    let AuthoredTransform::Trs { translation, .. } = v0[tail_id].transform else {
        panic!("expected TRS tail node");
    };
    assert!((translation.length() - 0.07).abs() < 1e-5);
    assert!(translation.y < -0.069);

    // Running NormalizeVrm again is a no-op.
    let again = NormalizeVrm::default()
        .run_with_stats(&mut v0, &mut PassContext::new())
        .unwrap();
    assert!(!again.upgraded_from_v0);
    assert_eq!(again.tail_nodes_added, 0);

    // Converting both normalized V0 and native V1 to WGPU produces identical nose facing (-Z)!
    let mut v1 = sample_vrm_scene(VrmSpecVersion::V1);
    ConvertSpace::wgpu()
        .run(&mut v0, &mut PassContext::new())
        .unwrap();
    ConvertSpace::wgpu()
        .run(&mut v1, &mut PassContext::new())
        .unwrap();
    assert!((v0.meshes[0].primitives[0].positions.get_f64(0)[2] - -0.25).abs() < 1e-6);
    assert!((v1.meshes[0].primitives[0].positions.get_f64(0)[2] - -0.25).abs() < 1e-6);
}
