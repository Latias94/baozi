use std::collections::BTreeMap;

use baozi_core::{
    Image, ImageData, ImageId, LogicalMesh, Material, MaterialId, MetadataMap, MetadataValue,
    MorphTargetDeltas, MorphTargetInfo, Node, NodeId, Primitive, Scene, Texture, TextureBinding,
    TextureRole, TopologyKind, ValidationError,
    vrm::{
        VrmAimAxis, VrmAvatar, VrmCapsule, VrmCollider, VrmColliderGroup, VrmColliderShape,
        VrmConstraintKind, VrmData, VrmExpression, VrmExpressions, VrmFirstPerson, VrmHumanBone,
        VrmHumanoid, VrmLookAt, VrmLookAtRange, VrmMaterialColorBind, VrmMaterialColorKind,
        VrmMeshAnnotation, VrmMeshAnnotationKind, VrmMeta, VrmMorphTargetBind, VrmNodeConstraint,
        VrmNodeConstraintBinding, VrmSpecVersion, VrmSphere, VrmSpring, VrmSpringBone,
        VrmSpringJoint, VrmTextureTransformBind, VrmV1ProfileIssue,
    },
};

fn constraint(node: NodeId, source: NodeId, kind: VrmConstraintKind) -> VrmNodeConstraintBinding {
    VrmNodeConstraintBinding::new(node, VrmNodeConstraint::new(source, 0.75, kind))
}

fn avatar_scene(name: &str) -> Scene {
    let mut scene = Scene::new();
    let omitted = scene.add_root_node(Node::new());
    let hips = scene.add_root_node(Node::new());
    let head = scene.add_child_node(hips, Node::new()).unwrap();
    let tip = scene.add_child_node(head, Node::new()).unwrap();

    for node in [omitted, hips, head] {
        let image = scene.add_image(Image::new(ImageData::External {
            uri: format!("{node}.png"),
            media_type: None,
        }));
        let texture = scene.add_texture(Texture::new(image));
        let mut material = Material::default();
        material
            .bindings
            .push(TextureBinding::new(TextureRole::BaseColor, texture));
        let material = scene.add_material(material);
        let mut primitive = Primitive::new(TopologyKind::Points, vec![[0.0_f32; 3]].into());
        primitive.material = Some(material);
        primitive.morph_deltas.push(MorphTargetDeltas::default());
        let mut mesh = LogicalMesh::new(vec![primitive]);
        mesh.morph_targets.push(MorphTargetInfo::default());
        mesh.default_morph_weights.push(0.0);
        let mesh = scene.add_mesh(mesh);
        scene.add_mesh_instance(node, mesh).unwrap();
    }

    let mut meta = VrmMeta::default();
    meta.name = Some(name.into());
    meta.thumbnail_image = Some(ImageId(2));
    meta.metadata.insert("extras".into(), MetadataValue::Null);
    let mut expression = VrmExpression::default();
    expression.morph_target_binds = [omitted, hips, head]
        .map(|node| VrmMorphTargetBind::new(node, 0, 0.5))
        .into();
    expression.morph_target_binds[2].metadata.insert(
        "extras".into(),
        MetadataValue::Map(MetadataMap::from([(
            "author".into(),
            MetadataValue::Bool(true),
        )])),
    );
    expression.material_color_binds = [MaterialId(0), MaterialId(2)]
        .map(|material| VrmMaterialColorBind::new(material, VrmMaterialColorKind::Color, [0.5; 4]))
        .into();
    expression.texture_transform_binds = [MaterialId(0), MaterialId(2)]
        .map(|material| VrmTextureTransformBind::new(material, [1.0; 2], [0.5; 2]))
        .into();
    let mut expressions = VrmExpressions::default();
    expressions.preset.insert("happy".into(), expression);
    expressions
        .custom
        .insert("extras".into(), VrmExpression::default());

    let mut avatar = VrmAvatar::new("1.0");
    avatar.meta = Some(meta);
    avatar.humanoid = Some(VrmHumanoid::new(BTreeMap::from([
        ("leftThumbDistal".into(), VrmHumanBone::new(omitted)),
        ("hips".into(), VrmHumanBone::new(hips)),
        ("head".into(), VrmHumanBone::new(head)),
    ])));
    let mut head_annotation = VrmMeshAnnotation::new(head, VrmMeshAnnotationKind::ThirdPersonOnly);
    head_annotation
        .metadata
        .insert("extras".into(), MetadataValue::Null);
    avatar.first_person = Some(VrmFirstPerson::new(vec![
        VrmMeshAnnotation::new(omitted, VrmMeshAnnotationKind::Auto),
        head_annotation,
        VrmMeshAnnotation::new(hips, VrmMeshAnnotationKind::Both),
    ]));
    avatar.expressions = Some(expressions);

    let mut springs = VrmSpringBone::new("1.0");
    let sphere = VrmColliderShape::new(Some(VrmSphere::new([0.0; 3], 0.5)), None);
    let mut capsule = VrmCapsule::new([0.0; 3], 0.25, [0.0, 0.5, 0.0]);
    capsule
        .metadata
        .insert("unknown".into(), MetadataValue::Uint(123));
    springs.colliders = vec![
        VrmCollider::new(omitted, sphere.clone()),
        VrmCollider::new(head, VrmColliderShape::new(None, Some(capsule))),
        VrmCollider::new(tip, sphere),
    ];
    springs.collider_groups = vec![
        VrmColliderGroup::new(vec![0]),
        VrmColliderGroup::new(vec![0, 2, 1]),
        VrmColliderGroup::new(vec![1]),
    ];
    let mut hair = VrmSpring::new(vec![VrmSpringJoint::new(head), VrmSpringJoint::new(tip)]);
    hair.collider_groups = vec![0, 2, 1];
    hair.center = Some(hips);
    springs.springs = vec![VrmSpring::new(vec![VrmSpringJoint::new(omitted)]), hair];

    let mut retained_constraint = constraint(tip, head, VrmConstraintKind::Rotation);
    retained_constraint
        .metadata
        .insert("unknown".into(), MetadataValue::Bool(true));
    retained_constraint
        .choice_metadata
        .insert("extras".into(), MetadataValue::Null);
    retained_constraint
        .constraint
        .metadata
        .insert("extras".into(), MetadataValue::String("operation".into()));
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.avatar = Some(avatar);
    vrm.spring_bone = Some(springs);
    vrm.node_constraints = vec![
        constraint(head, omitted, VrmConstraintKind::Rotation),
        retained_constraint,
    ];
    scene.vrm = Some(Box::new(vrm));
    scene.validate().unwrap();
    scene
}

fn happy_expression(vrm: &VrmData) -> &VrmExpression {
    &vrm.avatar
        .as_ref()
        .unwrap()
        .expressions
        .as_ref()
        .unwrap()
        .preset["happy"]
}

fn happy_expression_mut(vrm: &mut VrmData) -> &mut VrmExpression {
    vrm.avatar
        .as_mut()
        .unwrap()
        .expressions
        .as_mut()
        .unwrap()
        .preset
        .get_mut("happy")
        .unwrap()
}

#[test]
fn vrm_with_all_sections_absent_is_empty() {
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    assert!(vrm.is_empty());
    vrm.node_constraints.push(constraint(
        NodeId(0),
        NodeId(1),
        VrmConstraintKind::Rotation,
    ));
    assert!(!vrm.is_empty());
    vrm.node_constraints.clear();
    assert!(vrm.is_empty());
    vrm.spring_bone = Some(VrmSpringBone::new("1.0"));
    assert!(!vrm.is_empty());
    vrm.spring_bone = None;
    vrm.avatar = Some(VrmAvatar::new("1.0"));
    assert!(!vrm.is_empty());
}

#[test]
fn append_rebases_typed_references_and_spring_links() {
    let source = avatar_scene("Incoming");
    let mut destination = avatar_scene("Existing");
    let original_destination = destination.clone();
    let original_source = source.clone();
    let map = destination.append_cloned(&source).unwrap();
    assert_eq!(source, original_source);
    let mut by_move = original_destination.clone();
    assert_eq!(by_move.append(source.clone()).unwrap(), map);
    assert_eq!(by_move, destination);
    destination.validate().unwrap();

    let vrm = destination.vrm.as_deref().unwrap();
    assert_eq!(vrm.human_bone("head"), Some(NodeId(2)));
    assert_eq!(
        vrm.avatar,
        original_destination.vrm.as_ref().unwrap().avatar
    );
    let spring = vrm.spring_bone.as_ref().unwrap();
    assert_eq!(spring.colliders[4].node, map[NodeId(2)]);
    assert_eq!(spring.collider_groups[4].colliders, [3, 5, 4]);
    assert_eq!(spring.springs[3].joints[1].node, map[NodeId(3)]);
    assert_eq!(spring.springs[3].center, Some(map[NodeId(1)]));
    assert_eq!(spring.springs[3].collider_groups, [3, 5, 4]);
    let binding = &vrm.node_constraints[3];
    assert_eq!(binding.node, map[NodeId(3)]);
    assert_eq!(binding.constraint.source, map[NodeId(2)]);
    assert_eq!(binding.choice_metadata["extras"], MetadataValue::Null);

    let mut destination = original_destination;
    destination.vrm.as_mut().unwrap().avatar = None;
    let map = destination.append(source).unwrap();
    destination.validate().unwrap();
    let vrm = destination.vrm.as_deref().unwrap();
    let avatar = vrm.avatar.as_ref().unwrap();
    let meta = avatar.meta.as_ref().unwrap();
    assert_eq!(meta.name.as_deref(), Some("Incoming"));
    assert_eq!(meta.thumbnail_image, Some(map[ImageId(2)]));
    assert_eq!(vrm.human_bone("head"), Some(map[NodeId(2)]));
    assert_eq!(
        avatar.first_person.as_ref().unwrap().mesh_annotations[1].node,
        map[NodeId(2)]
    );
    let happy = happy_expression(vrm);
    assert_eq!(happy.morph_target_binds[1].node, map[NodeId(1)]);
    assert_eq!(happy.material_color_binds[1].material, map[MaterialId(2)]);
    assert_eq!(
        happy.texture_transform_binds[0].material,
        map[MaterialId(0)]
    );
}

#[test]
fn incompatible_vrm_versions_leave_the_destination_intact() {
    let mut target = avatar_scene("Existing");
    let mut source = avatar_scene("Incoming");
    source.vrm.as_mut().unwrap().spec_version = VrmSpecVersion::V0;
    source.validate().unwrap();
    let before = target.clone();
    assert!(matches!(
        target.append(source),
        Err(ValidationError::InvalidVrm(_))
    ));
    assert_eq!(target, before);
}

#[test]
fn subtree_projects_optional_entries_and_preserves_opaque_metadata_on_survivors() {
    let mut scene = avatar_scene("Avatar");
    let vrm = scene.vrm.as_mut().unwrap();
    let spring_bone = vrm.spring_bone.as_mut().unwrap();
    let retained_spring = &mut spring_bone.springs[1];
    retained_spring.center = Some(NodeId(1));
    retained_spring
        .metadata
        .insert("extras".into(), MetadataValue::Null);

    let legacy_shaped = MetadataValue::Map(MetadataMap::from([(
        "projection".into(),
        MetadataValue::Uint(65),
    )]));
    scene.metadata.insert("vrm".into(), legacy_shaped.clone());
    let mut appended = Scene::new();
    appended.add_root_node(Node::new());
    appended.append_cloned(&scene).unwrap();
    assert_eq!(appended.metadata["vrm"], legacy_shaped);

    let projected = scene.extract_subtree(NodeId(2)).unwrap();
    assert_eq!(scene.clone().into_subtree(NodeId(2)).unwrap(), projected);
    projected.validate().unwrap();
    assert_eq!(projected.metadata["vrm"], legacy_shaped);
    assert!(projected[NodeId(0)].mesh_instances.is_empty());
    let vrm = projected.vrm.as_deref().unwrap();
    assert_eq!(vrm.human_bone("hips"), Some(NodeId(0)));
    assert_eq!(vrm.human_bone("head"), Some(NodeId(1)));
    assert_eq!(vrm.human_bone("leftThumbDistal"), None);
    let avatar = vrm.avatar.as_ref().unwrap();
    let meta = avatar.meta.as_ref().unwrap();
    assert_eq!(meta.thumbnail_image, Some(ImageId(0)));
    assert_eq!(meta.metadata["extras"], MetadataValue::Null);
    let annotations = &avatar.first_person.as_ref().unwrap().mesh_annotations;
    assert_eq!(annotations.len(), 1);
    assert_eq!(annotations[0].node, NodeId(1));
    assert_eq!(annotations[0].metadata["extras"], MetadataValue::Null);
    let happy = happy_expression(vrm);
    assert_eq!(happy.morph_target_binds.len(), 1);
    assert_eq!(happy.morph_target_binds[0].node, NodeId(1));
    assert_eq!(
        happy.morph_target_binds[0].metadata,
        happy_expression(scene.vrm.as_ref().unwrap()).morph_target_binds[2].metadata
    );
    assert_eq!(happy.material_color_binds.len(), 1);
    assert_eq!(happy.material_color_binds[0].material, MaterialId(0));
    assert_eq!(happy.texture_transform_binds.len(), 1);
    assert_eq!(happy.texture_transform_binds[0].material, MaterialId(0));
    assert!(
        avatar
            .expressions
            .as_ref()
            .unwrap()
            .custom
            .contains_key("extras")
    );

    let spring = vrm.spring_bone.as_ref().unwrap();
    assert_eq!(spring.colliders.len(), 2);
    assert_eq!(spring.colliders[0].node, NodeId(1));
    assert_eq!(
        spring.colliders[0].shape.capsule.as_ref().unwrap().metadata["unknown"],
        MetadataValue::Uint(123)
    );
    assert_eq!(spring.collider_groups.len(), 2);
    assert_eq!(spring.collider_groups[0].colliders, [1, 0]);
    assert_eq!(spring.collider_groups[1].colliders, [0]);
    assert_eq!(spring.springs.len(), 1);
    assert_eq!(spring.springs[0].collider_groups, [1, 0]);
    assert_eq!(spring.springs[0].center, Some(NodeId(0)));
    assert_eq!(spring.springs[0].joints[1].node, NodeId(2));
    assert_eq!(spring.springs[0].metadata["extras"], MetadataValue::Null);
    assert_eq!(vrm.node_constraints.len(), 1);
    let binding = &vrm.node_constraints[0];
    assert_eq!(
        (binding.node, binding.constraint.source),
        (NodeId(2), NodeId(1))
    );
    assert_eq!(
        binding.constraint.metadata["extras"],
        MetadataValue::String("operation".into())
    );
}

#[test]
fn subtree_retains_a_standalone_thumbnail_when_the_avatar_survives() {
    let mut scene = avatar_scene("Avatar");
    let thumbnail = Image::new(ImageData::External {
        uri: "thumbnail.png".into(),
        media_type: None,
    });
    let thumbnail_id = scene.add_image(thumbnail.clone());
    scene
        .vrm
        .as_mut()
        .unwrap()
        .avatar
        .as_mut()
        .unwrap()
        .meta
        .as_mut()
        .unwrap()
        .thumbnail_image = Some(thumbnail_id);

    let projected = scene.extract_subtree(NodeId(2)).unwrap();
    assert_eq!(projected.images.len(), 2);
    assert_eq!(projected[ImageId(1)], thumbnail);
    assert_eq!(
        projected.vrm.as_ref().unwrap().referenced_images().next(),
        Some(ImageId(1))
    );

    let without_avatar = scene.extract_subtree(NodeId(0)).unwrap();
    assert!(!without_avatar.images.contains(&thumbnail));
    assert_eq!(scene.into_subtree(NodeId(2)).unwrap(), projected);
}

#[test]
fn subtree_prunes_empty_vrm_sections_and_preserves_spring_bone_metadata() {
    let mut scene = Scene::new();
    let excluded = scene.add_root_node(Node::new());
    let root = scene.add_root_node(Node::new());
    let mut spring_bone = VrmSpringBone::new("1.0");
    spring_bone
        .springs
        .push(VrmSpring::new(vec![VrmSpringJoint::new(excluded)]));
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.spring_bone = Some(spring_bone);
    scene.vrm = Some(Box::new(vrm));

    assert!(scene.extract_subtree(root).unwrap().vrm.is_none());

    scene.vrm.as_mut().unwrap().avatar = Some(VrmAvatar::new("1.0"));
    let projected = scene.extract_subtree(root).unwrap();
    assert!(projected.vrm.unwrap().spring_bone.is_none());

    let spring_bone = scene.vrm.as_mut().unwrap().spring_bone.as_mut().unwrap();
    spring_bone
        .metadata
        .insert("extras".into(), MetadataValue::Null);
    let projected = scene.into_subtree(root).unwrap();
    let spring_bone = projected.vrm.unwrap().spring_bone.unwrap();
    assert!(spring_bone.springs.is_empty());
    assert_eq!(spring_bone.metadata["extras"], MetadataValue::Null);
}

#[test]
fn subtree_drops_the_avatar_if_it_excludes_an_authored_required_bone() {
    let scene = avatar_scene("Avatar");
    let projected = scene.extract_subtree(NodeId(0)).unwrap();
    assert!(projected.vrm.as_ref().unwrap().avatar.is_none());
    projected.validate().unwrap();
}

#[test]
fn animation_extraction_preserves_vrm_rig_and_morph_stubs() {
    let scene = avatar_scene("Avatar");
    let source = scene.vrm.as_deref().unwrap();
    let extracted = scene.extract_animations().unwrap();
    assert_eq!(scene.clone().into_animations().unwrap(), extracted);
    extracted.validate().unwrap();
    assert_eq!(extracted.animations.len(), 0);
    assert_eq!(extracted.meshes.len(), 3);
    assert!(
        extracted
            .meshes
            .iter()
            .all(|mesh| mesh.primitives.is_empty())
    );
    let vrm = extracted.vrm.as_deref().unwrap();
    assert_eq!(
        vrm.referenced_nodes().collect::<Vec<_>>(),
        source.referenced_nodes().collect::<Vec<_>>()
    );
    assert_eq!(vrm.spring_bone, source.spring_bone);
    assert_eq!(vrm.node_constraints, source.node_constraints);
    assert_eq!(vrm.referenced_materials().count(), 0);
    assert_eq!(vrm.referenced_images().count(), 0);
    assert_eq!(
        happy_expression(vrm).morph_target_binds,
        happy_expression(source).morph_target_binds
    );
}

#[test]
fn reference_remap_uses_original_ids_even_when_shorter_tables_overlap_them() {
    let scene = avatar_scene("Avatar");
    let mut vrm = scene.vrm.unwrap();
    let map = [None, Some(NodeId(0)), Some(NodeId(1)), Some(NodeId(2))];
    vrm.remap_references(|id| map[id.index()], Some, Some)
        .unwrap();
    assert_eq!(vrm.human_bone("hips"), Some(NodeId(0)));
    assert_eq!(vrm.human_bone("head"), Some(NodeId(1)));
    assert_eq!(
        vrm.referenced_materials().collect::<Vec<_>>(),
        [MaterialId(0), MaterialId(2), MaterialId(0), MaterialId(2)]
    );
    assert_eq!(vrm.referenced_images().collect::<Vec<_>>(), [ImageId(2)]);
    assert_eq!(vrm.node_constraints.len(), 1);
    assert_eq!(
        vrm.node_constraints[0]
            .referenced_nodes()
            .collect::<Vec<_>>(),
        [NodeId(2), NodeId(1)]
    );
}

#[test]
fn vrm_validation_rejects_bad_references_and_morph_target_indices() {
    let scene = avatar_scene("Avatar");
    let mut invalid = scene.clone();
    invalid
        .vrm
        .as_mut()
        .unwrap()
        .spring_bone
        .as_mut()
        .unwrap()
        .springs[1]
        .center = Some(NodeId(4));
    assert_eq!(
        invalid.validate(),
        Err(ValidationError::InvalidId {
            arena: "VRM node",
            id: 4
        })
    );

    let mut invalid = scene.clone();
    invalid
        .vrm
        .as_mut()
        .unwrap()
        .avatar
        .as_mut()
        .unwrap()
        .meta
        .as_mut()
        .unwrap()
        .thumbnail_image = Some(ImageId(3));
    assert_eq!(
        invalid.validate(),
        Err(ValidationError::InvalidId {
            arena: "VRM image",
            id: 3
        })
    );

    let mut invalid = scene.clone();
    happy_expression_mut(invalid.vrm.as_mut().unwrap()).material_color_binds[0].material =
        MaterialId(3);
    assert_eq!(
        invalid.validate(),
        Err(ValidationError::InvalidId {
            arena: "VRM material",
            id: 3
        })
    );

    let mut invalid = scene.clone();
    happy_expression_mut(invalid.vrm.as_mut().unwrap()).morph_target_binds[0].index = 1;
    assert!(matches!(
        invalid.validate(),
        Err(ValidationError::InvalidVrm(_))
    ));

    let mut invalid = scene;
    happy_expression_mut(invalid.vrm.as_mut().unwrap()).morph_target_binds[0].node = NodeId(3);
    assert!(matches!(
        invalid.validate(),
        Err(ValidationError::InvalidVrm(_))
    ));
}

#[test]
fn vrm0_first_person_bone_is_validated_remapped_and_filtered() {
    let mut source = Scene::new();
    let omitted = source.add_root_node(Node::new());
    let bone = source.add_root_node(Node::new());
    let mut first_person = VrmFirstPerson::new(Vec::new());
    first_person.first_person_bone = Some(bone);
    let mut look_at = VrmLookAt::default();
    let offset = Some([0.0, 0.125, 0.25]);
    look_at.offset_from_head_bone = offset;
    let mut avatar = VrmAvatar::new("0.0");
    avatar.first_person = Some(first_person);
    avatar.look_at = Some(look_at);
    let mut vrm = VrmData::new(VrmSpecVersion::V0);
    vrm.avatar = Some(avatar);
    source.vrm = Some(Box::new(vrm));

    fn settings(scene: &Scene) -> (Option<NodeId>, Option<[f32; 3]>) {
        let avatar = scene.vrm.as_ref().unwrap().avatar.as_ref().unwrap();
        (
            avatar.first_person.as_ref().unwrap().first_person_bone,
            avatar.look_at.as_ref().unwrap().offset_from_head_bone,
        )
    }
    source.validate().unwrap();
    assert_eq!(
        source
            .vrm
            .as_ref()
            .unwrap()
            .referenced_nodes()
            .collect::<Vec<_>>(),
        [bone]
    );
    let mut invalid = source.clone();
    invalid
        .vrm
        .as_mut()
        .unwrap()
        .avatar
        .as_mut()
        .unwrap()
        .first_person
        .as_mut()
        .unwrap()
        .first_person_bone = Some(NodeId(9));
    assert_eq!(
        invalid.validate(),
        Err(ValidationError::InvalidId {
            arena: "VRM node",
            id: 9
        })
    );

    let mut combined = Scene::new();
    combined.add_root_node(Node::new());
    let map = combined.append_cloned(&source).unwrap();
    assert_eq!(settings(&combined), (Some(map[bone]), offset));
    assert_eq!(
        settings(&source.extract_subtree(bone).unwrap()),
        (Some(NodeId(0)), offset)
    );
    assert_eq!(
        settings(&source.into_subtree(omitted).unwrap()),
        (None, None)
    );
}

#[test]
fn vrm1_checks_duplicate_humanoid_bones_and_avatar_ranges() {
    let scene = avatar_scene("Avatar");
    let mut duplicate = scene.clone();
    let vrm = duplicate.vrm.as_mut().unwrap();
    let bones = &mut vrm
        .avatar
        .as_mut()
        .unwrap()
        .humanoid
        .as_mut()
        .unwrap()
        .human_bones;
    bones.insert("leftEye".into(), bones["head"].clone());
    assert!(matches!(
        duplicate.validate(),
        Err(ValidationError::InvalidVrm(_))
    ));
    duplicate.vrm.as_mut().unwrap().spec_version = VrmSpecVersion::V0;
    duplicate.validate().unwrap();

    for (weight, valid) in [
        (-0.01, false),
        (1.01, false),
        (f32::NAN, false),
        (0.0, true),
        (1.0, true),
    ] {
        let mut weighted = scene.clone();
        happy_expression_mut(weighted.vrm.as_mut().unwrap()).morph_target_binds[0].weight = weight;
        assert_eq!(weighted.validate().is_ok(), valid, "weight {weight}");
    }
    for (input_max, valid) in [
        (-0.01, false),
        (180.01, false),
        (f32::INFINITY, false),
        (0.0, true),
        (180.0, true),
    ] {
        let mut directed = scene.clone();
        let mut look_at = VrmLookAt::default();
        look_at.range_map_vertical_up = Some(VrmLookAtRange::new(Some(input_max), None));
        directed
            .vrm
            .as_mut()
            .unwrap()
            .avatar
            .as_mut()
            .unwrap()
            .look_at = Some(look_at);
        assert_eq!(
            directed.validate().is_ok(),
            valid,
            "LookAt input range {input_max}"
        );
    }

    let mut legacy = duplicate;
    happy_expression_mut(legacy.vrm.as_mut().unwrap()).morph_target_binds[0].weight = 1.25;
    let mut look_at = VrmLookAt::default();
    look_at.range_map_vertical_down = Some(VrmLookAtRange::new(Some(200.0), None));
    legacy
        .vrm
        .as_mut()
        .unwrap()
        .avatar
        .as_mut()
        .unwrap()
        .look_at = Some(look_at);
    legacy.validate().unwrap();
}

#[test]
fn spring_joints_must_descend_in_strict_order() {
    let scene = avatar_scene("Avatar");
    for (nodes, valid) in [
        ([1, 3], true), // A chain may skip intervening nodes.
        ([3, 2], false),
        ([2, 2], false),
        ([0, 3], false),
    ] {
        let mut candidate = scene.clone();
        candidate
            .vrm
            .as_mut()
            .unwrap()
            .spring_bone
            .as_mut()
            .unwrap()
            .springs[1]
            .joints = nodes.map(|id| VrmSpringJoint::new(NodeId(id))).into();
        assert_eq!(candidate.validate().is_ok(), valid, "chain {nodes:?}");
    }
}

#[test]
fn spring_chains_cannot_share_a_joint_or_a_skipped_bone() {
    let mut scene = avatar_scene("Avatar");
    let springs = &mut scene
        .vrm
        .as_mut()
        .unwrap()
        .spring_bone
        .as_mut()
        .unwrap()
        .springs;
    springs[1].joints = [NodeId(1), NodeId(3)].map(VrmSpringJoint::new).into();
    scene.validate().unwrap();

    for shared in [NodeId(1), NodeId(2), NodeId(3)] {
        let mut invalid = scene.clone();
        let springs = &mut invalid
            .vrm
            .as_mut()
            .unwrap()
            .spring_bone
            .as_mut()
            .unwrap()
            .springs;
        springs[0].joints[0].node = shared;
        assert_eq!(
            invalid.validate(),
            Err(ValidationError::InvalidVrm(
                "spring chains must not share joints or intermediate bones"
            )),
            "shared bone {shared:?}"
        );
    }
}

#[test]
fn spring_center_rules_follow_the_spring_extension_version() {
    let mut scene = Scene::new();
    let root = scene.add_root_node(Node::new());
    let head = scene.add_child_node(root, Node::new()).unwrap();
    let tip = scene.add_child_node(head, Node::new()).unwrap();
    let other_head = scene.add_child_node(root, Node::new()).unwrap();
    let other_descendant = scene.add_child_node(other_head, Node::new()).unwrap();
    let nested_head = scene.add_child_node(other_descendant, Node::new()).unwrap();
    let unrelated = scene.add_root_node(Node::new());
    for (head, center, valid_in_v1) in [
        (head, root, true),
        (head, head, true),
        (head, tip, false),
        (head, other_head, false),
        (head, unrelated, false),
        (nested_head, other_head, false),
        (nested_head, other_descendant, false),
        (nested_head, nested_head, false),
        (nested_head, root, true),
    ] {
        for (version, valid) in [("1.0", valid_in_v1), ("0.0", true)] {
            let mut spring = VrmSpring::new(vec![VrmSpringJoint::new(head)]);
            spring.center = Some(center);
            let mut spring_bone = VrmSpringBone::new(version);
            spring_bone.springs = vec![
                VrmSpring::new(vec![VrmSpringJoint::new(other_head)]),
                spring,
            ];
            let mut vrm = VrmData::new(VrmSpecVersion::V0);
            vrm.spring_bone = Some(spring_bone);
            scene.vrm = Some(Box::new(vrm));
            let result = scene.validate();
            assert_eq!(
                result.is_ok(),
                valid,
                "SpringBone {version}, head {head:?}, center {center:?}: {result:?}"
            );
        }
    }
}

#[test]
fn vrm_validation_rejects_bad_spring_links_and_numeric_parameters() {
    let scene = avatar_scene("Avatar");
    let mut invalid = scene.clone();
    let vrm = invalid.vrm.as_mut().unwrap();
    vrm.spring_bone.as_mut().unwrap().collider_groups[0].colliders[0] = 3;
    let before = vrm.clone();
    let error = ValidationError::InvalidId {
        arena: "VRM collider",
        id: 3,
    };
    assert_eq!(vrm.remap_references(Some, Some, Some), Err(error.clone()));
    assert_eq!(*vrm, before);
    assert_eq!(invalid.validate(), Err(error));

    let mut invalid = scene.clone();
    invalid
        .vrm
        .as_mut()
        .unwrap()
        .spring_bone
        .as_mut()
        .unwrap()
        .springs[0]
        .joints[0]
        .gravity_dir[0] = f32::NAN;
    assert!(matches!(
        invalid.validate(),
        Err(ValidationError::NonFiniteValue(_))
    ));

    let mut invalid = scene.clone();
    invalid
        .vrm
        .as_mut()
        .unwrap()
        .spring_bone
        .as_mut()
        .unwrap()
        .colliders[0]
        .shape
        .sphere
        .as_mut()
        .unwrap()
        .radius = f32::INFINITY;
    assert!(matches!(
        invalid.validate(),
        Err(ValidationError::NonFiniteValue(_))
    ));

    let mut invalid = scene;
    invalid.vrm.as_mut().unwrap().node_constraints[0]
        .constraint
        .weight = f32::NAN;
    assert!(matches!(
        invalid.validate(),
        Err(ValidationError::NonFiniteValue(_))
    ));
}

#[test]
fn vrm_validation_rejects_constraint_duplicates_and_dependency_cycles() {
    let mut scene = Scene::new();
    let first = scene.add_root_node(Node::new());
    let second = scene.add_child_node(first, Node::new()).unwrap();
    let third = scene.add_root_node(Node::new());
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    let rotation = VrmConstraintKind::Rotation;
    let aim = VrmConstraintKind::Aim(VrmAimAxis::PositiveZ);
    let a = constraint(first, second, rotation);
    let b = constraint(second, third, rotation);
    vrm.node_constraints = vec![a.clone(), b.clone()];
    scene.vrm = Some(Box::new(vrm));
    scene.validate().unwrap();

    for (bindings, expected) in [
        (
            vec![a.clone(), constraint(first, third, rotation)],
            ValidationError::DuplicateVrmConstraint(first),
        ),
        (
            vec![constraint(first, first, rotation)],
            ValidationError::VrmConstraintDependencyCycle(first),
        ),
        (
            vec![a, b, constraint(third, first, rotation)],
            ValidationError::VrmConstraintDependencyCycle(first),
        ),
        (
            vec![constraint(first, second, aim)],
            ValidationError::VrmConstraintDependencyCycle(first),
        ),
    ] {
        scene.vrm.as_mut().unwrap().node_constraints = bindings;
        assert_eq!(scene.validate(), Err(expected));
    }
}

#[cfg(feature = "serde")]
#[test]
fn scene_serde_round_trips_vrm_and_defaults_a_missing_field() {
    let scene = avatar_scene("Avatar");
    let encoded = serde_json::to_value(&scene).unwrap();
    let decoded: Scene = serde_json::from_value(encoded.clone()).unwrap();
    assert_eq!(decoded, scene);
    decoded.validate().unwrap();

    let mut older = encoded;
    older.as_object_mut().unwrap().remove("vrm");
    let decoded: Scene = serde_json::from_value(older).unwrap();
    assert!(decoded.vrm.is_none());
}

#[cfg(feature = "serde")]
#[test]
fn first_person_serde_preserves_the_bone_slot_in_positional_data() {
    let mut first_person = VrmFirstPerson::new(vec![VrmMeshAnnotation::new(
        NodeId(3),
        VrmMeshAnnotationKind::Both,
    )]);
    first_person
        .metadata
        .insert("label".into(), MetadataValue::String("camera".into()));

    for bone in [None, Some(NodeId(2))] {
        first_person.first_person_bone = bone;
        let mut encoded = serde_json::to_value(&first_person).unwrap();
        let fields = encoded.as_object_mut().unwrap();
        let slots = ["first_person_bone", "mesh_annotations", "metadata"]
            .map(|key| fields.remove(key).unwrap());
        let decoded: VrmFirstPerson =
            serde_json::from_value(serde_json::Value::Array(slots.into())).unwrap();
        assert_eq!(decoded, first_person);
    }

    let older: VrmFirstPerson =
        serde_json::from_value(serde_json::json!({"mesh_annotations": []})).unwrap();
    assert_eq!(older.first_person_bone, None);
}

#[test]
fn vrm1_profile_validator_checks_meta_enums_and_all_15_required_bones() {
    let mut meta = VrmMeta::default();
    meta.name = Some("Baozi".into());
    meta.authors.push("Author".into());
    meta.license_url = Some(VrmMeta::LICENSE_URL_V1.into());
    meta.avatar_permission = Some("everyone".into());
    meta.commercial_usage = Some("personalNonProfit".into());
    meta.credit_notation = Some("required".into());
    meta.modification = Some("prohibited".into());

    let bones = VrmHumanoid::REQUIRED_V1_BONES
        .iter()
        .enumerate()
        .map(|(i, &name)| (name.to_owned(), VrmHumanBone::new(NodeId(i as u32))))
        .collect();
    let mut avatar = VrmAvatar::new("1.0");
    avatar.meta = Some(meta);
    avatar.humanoid = Some(VrmHumanoid::new(bones));
    assert!(avatar.is_complete_v1_profile());
    assert!(avatar.v1_profile_issues().is_empty());

    let mut broken = VrmAvatar::new("2.0");
    assert_eq!(
        broken.v1_profile_issues(),
        vec![
            VrmV1ProfileIssue::UnsupportedSpecVersion("2.0".into()),
            VrmV1ProfileIssue::MissingMeta,
            VrmV1ProfileIssue::MissingHumanoid,
        ]
    );

    broken.spec_version = "1.0".into();
    let mut bad_meta = VrmMeta::default();
    bad_meta.name = Some(String::new());
    bad_meta.authors = vec!["Alice".into(), String::new()];
    bad_meta.license_url = Some("https://example.invalid/".into());
    bad_meta.avatar_permission = Some("anyone".into());
    bad_meta.commercial_usage = Some("free".into());
    bad_meta.credit_notation = Some("optional".into());
    bad_meta.modification = Some("anything".into());
    broken.meta = Some(bad_meta);

    let mut partial_bones = avatar.humanoid.clone().unwrap();
    partial_bones.human_bones.remove("leftHand");
    partial_bones
        .human_bones
        .insert("chest".into(), VrmHumanBone::new(NodeId(0)));
    broken.humanoid = Some(partial_bones);

    assert!(!broken.is_complete_v1_profile());
    assert_eq!(
        broken.v1_profile_issues(),
        vec![
            VrmV1ProfileIssue::MissingMetaName,
            VrmV1ProfileIssue::InvalidMetaAuthors,
            VrmV1ProfileIssue::UnsupportedMetaLicenseUrl("https://example.invalid/".into()),
            VrmV1ProfileIssue::InvalidMetaAvatarPermission("anyone".into()),
            VrmV1ProfileIssue::InvalidMetaCommercialUsage("free".into()),
            VrmV1ProfileIssue::InvalidMetaCreditNotation("optional".into()),
            VrmV1ProfileIssue::InvalidMetaModification("anything".into()),
            VrmV1ProfileIssue::MissingRequiredHumanoidBones(vec!["leftHand"]),
            VrmV1ProfileIssue::DuplicateHumanoidBoneNode(NodeId(0)),
        ]
    );
}
