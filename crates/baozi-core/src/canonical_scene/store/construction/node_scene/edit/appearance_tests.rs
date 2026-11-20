//! Actual retained ownership and source checks for appearance space conversion.

use super::*;
use crate::appearance::{
    AlphaMode, ClearcoatFactors, ColorInterpretation, MaterialFactors, MaterialSemantics,
    ShadingModel, SheenFactors, TextureBindingSemantics, TextureBlendOperation,
    TextureChannelSwizzle, TextureRole, TextureStrength, TextureTransform, ThicknessFactors,
    TransmissionFactors,
};
use crate::canonical_scene::store::production::{
    ImageAuthoring, ImageLocalId, MaterialAuthoring, MaterialBindingAuthoring, SamplerAuthoring,
    SamplerLocalId, TextureAuthoring, TextureLocalId,
};
use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;
use crate::space_conversion::{SpaceConversion, TargetSpace};
use crate::{SamplerState, Vec3};

fn source_appearance(nonzero: bool) -> NodeSceneSuccessParts {
    source_appearance_geometry(nonzero, false)
}

fn source_appearance_geometry(nonzero: bool, with_geometry: bool) -> NodeSceneSuccessParts {
    use crate::canonical_scene::store::production::{
        GeometryAttributeAuthoring, GeometryLogicalMeshAuthoring, GeometryMeshInstanceAuthoring,
        GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, LogicalMeshLocalId,
        LogicalMorphAuthoring, MeshInstanceDeformationAuthoring, PrimitiveDeformationAuthoring,
    };
    let mut attributes = [GeometryAttributeAuthoring::f32(
        crate::attribute::AttributeSemantic::Position,
        crate::attribute::AttributeDomain::Vertex,
        3,
        &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
    let primitive_deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[])];
    let instance_deformations = [MeshInstanceDeformationAuthoring::new(
        Presence::Absent,
        Presence::Absent,
    )];
    let geometry = if with_geometry {
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances)
    } else {
        GeometryAuthoringBatch::empty()
    };
    let deformation = if with_geometry {
        DeformationAuthoringBatch::new(
            &[],
            &[],
            &logical_morphs,
            &primitive_deformations,
            &instance_deformations,
        )
    } else {
        DeformationAuthoringBatch::empty()
    };
    let images = [ImageAuthoring::encoded(
        &[0xde, 0xad, 0xbe, 0xef],
        Presence::Absent,
    )];
    let samplers = [SamplerAuthoring::new(SamplerState::CANONICAL_DEFAULT)];
    let textures = [TextureAuthoring::new(
        ImageLocalId::new(0),
        SamplerLocalId::new(0),
    )];
    let bindings = [
        (TextureRole::Displacement, if nonzero { -2.0 } else { -0.0 }),
        (TextureRole::Normal, -0.0),
        (TextureRole::Displacement, 0.0),
    ]
    .map(|(role, strength)| {
        MaterialBindingAuthoring::try_from_semantics(
            TextureLocalId::new(0),
            TextureBindingSemantics::new(
                role,
                u16::MAX,
                if role == TextureRole::Normal {
                    TextureChannelSwizzle::RGB
                } else {
                    TextureChannelSwizzle::RED
                },
                ColorInterpretation::Data,
                TextureTransform::IDENTITY,
                TextureStrength::try_new(strength).unwrap(),
                TextureBlendOperation::Replace,
                None,
            ),
        )
        .unwrap()
    });
    let materials = std::array::from_fn::<_, 3, _>(|index| {
        let thickness = if index == 0 && nonzero { 4.0 } else { -0.0 };
        let factors = MaterialFactors::empty()
            .with_clearcoat(Some(ClearcoatFactors::try_new(0.0, 0.0).unwrap()))
            .with_transmission(Some(TransmissionFactors::try_new(0.0).unwrap()))
            .with_thickness(Some(ThicknessFactors::try_new(thickness).unwrap()))
            .with_sheen(Some(SheenFactors::try_new(Vec3::ZERO, 0.0).unwrap()));
        MaterialAuthoring::try_from_semantics(
            AuthoringRange::new(index as u32, 1),
            MaterialSemantics::new(ShadingModel::Unlit, AlphaMode::Opaque, false, factors),
        )
        .unwrap()
        .with_name(["length", "normal", "zero"][index])
    });
    let appearance =
        AppearanceAuthoringBatch::new(&images, &samplers, &textures, &bindings, &materials);
    let resource = ResourceIdentity::new("fixtures/appearance/lengths").unwrap();
    let format = FormatId::new("org.baozi.fixture").unwrap();
    let locator = SourceObjectLocator::indexed(SourceObjectKind::Document, 0);
    let resources = [ObservedResourceAuthoring::session_opaque(
        &resource,
        SessionOpaqueReason::CallerLabel,
    )];
    let sources = [SourceIdentityAuthoring::new(
        ResourceIdentityLocalId::new(0),
        &format,
        &locator,
    )];
    let input = SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::STANDARD_TARGET, &[], &[]),
        single_trs_batch(),
        appearance,
        geometry,
        deformation,
        AnimationAuthoringBatch::empty(),
        ProfileAuthoringBatch::new(&resources, &sources, MetadataAuthoringBatch::empty()),
    );
    successful_parts(
        NodeSceneTestTransaction::try_new(test_limits(), input, SceneValidationLimits::default())
            .unwrap()
            .finish_draft()
            .unwrap()
            .complete_for_test()
            .unwrap(),
    )
}

fn double_lengths() -> SpaceConversion {
    let target = TargetSpace::try_new(
        crate::Handedness::Right,
        crate::Axis::PositiveY,
        crate::Axis::NegativeZ,
        0.5,
        crate::FrontFaceWinding::CounterClockwise,
    )
    .unwrap();
    SpaceConversion::try_new(&SceneSpace::STANDARD_TARGET, target, None).unwrap()
}

fn assert_appearance_bindings(scene: &ValidatedScene) {
    assert_eq!(scene.material_count(), 3);
    assert_eq!(scene.material_binding_count(), 3);
    let texture = scene.textures().next().unwrap();
    assert_eq!(texture.image().id(), scene.images().next().unwrap().id());
    assert_eq!(
        texture.sampler().id(),
        scene.samplers().next().unwrap().id()
    );
    for (material, (name, role)) in scene.materials().zip([
        ("length", TextureRole::Displacement),
        ("normal", TextureRole::Normal),
        ("zero", TextureRole::Displacement),
    ]) {
        assert_eq!(material.name(), Some(name));
        assert_eq!(material.binding_count(), 1);
        let binding = material.bindings().next().unwrap();
        assert_eq!(binding.role(), role);
        assert_eq!(binding.texture().id(), texture.id());
    }
}

#[test]
fn changed_lengths_replace_rows_and_preserve_exact_payload_backing_and_relations() {
    let source = source_appearance(true);
    let mut input = ValidatedScene::from_node_scene(source.scene);
    let space = SceneSpacePlan::try_new(
        scene_tables(&input),
        double_lengths(),
        &mut Control::default(),
    )
    .unwrap();
    assert!(space.appearance().changes_storage());
    assert_eq!(space.appearance().name_bytes(), 0);
    let sources = scene_tables(&input).profile.sources.sources.as_ptr();
    let rows = scene_tables(&input).appearance.rows.materials.as_ptr();
    let payload = scene_tables(&input)
        .appearance
        .payloads
        .image_bytes
        .as_ptr();
    let text = scene_tables(&input).appearance.payloads.text.as_ptr();
    let report = publish_space_edit(&mut input, double_lengths().target(), None);
    let appearance = &scene_tables(&input).appearance;
    assert_ne!(appearance.rows.materials.as_ptr(), rows);
    assert_eq!(appearance.payloads.image_bytes.as_ptr(), payload);
    assert_eq!(appearance.payloads.text.as_ptr(), text);
    assert_eq!(
        appearance.rows.materials[0]
            .factors
            .thickness()
            .unwrap()
            .thickness(),
        8.0
    );
    assert_eq!(appearance.rows.bindings[0].strength.get(), -4.0);
    assert_appearance_bindings(&input);
    assert_eq!(
        scene_tables(&input).profile.sources.sources.as_ptr(),
        sources
    );
    assert_eq!(
        scene_tables(&input).appearance.payloads.image_bytes,
        [0xde, 0xad, 0xbe, 0xef]
    );
    drop(input);
    assert_eq!(report.evidence.target(), double_lengths().target());
}

#[test]
fn unchanged_lengths_preserve_rows_and_payload_backing_with_exact_signed_zero() {
    let source = source_appearance(false);
    let sibling = source_appearance(false);
    let mut input = ValidatedScene::from_node_scene(source.scene);
    let space = SceneSpacePlan::try_new(
        scene_tables(&input),
        double_lengths(),
        &mut Control::default(),
    )
    .unwrap();
    assert!(!space.appearance().changes_storage());
    let before = &scene_tables(&input).appearance;
    assert_ne!(
        before.payloads.image_bytes.as_ptr(),
        sibling
            .scene
            .tables
            .appearance
            .payloads
            .image_bytes
            .as_ptr()
    );
    assert_eq!(
        before.payloads.image_bytes,
        sibling.scene.tables.appearance.payloads.image_bytes
    );
    let rows = before.rows.materials.as_ptr();
    let payload = before.payloads.image_bytes.as_ptr();
    let text = before.payloads.text.as_ptr();
    let strengths: Vec<_> = before
        .rows
        .bindings
        .iter()
        .map(|binding| binding.strength.get().to_bits())
        .collect();
    publish_space_edit(&mut input, double_lengths().target(), None);
    let appearance = &scene_tables(&input).appearance;
    assert_eq!(appearance.rows.materials.as_ptr(), rows);
    assert_eq!(appearance.payloads.image_bytes.as_ptr(), payload);
    assert_eq!(appearance.payloads.text.as_ptr(), text);
    assert_eq!(
        appearance
            .rows
            .bindings
            .iter()
            .map(|binding| binding.strength.get().to_bits())
            .collect::<Vec<_>>(),
        strengths
    );
    assert_appearance_bindings(&input);
    drop(sibling);
    assert_eq!(
        scene_tables(&input).appearance.payloads.image_bytes,
        [0xde, 0xad, 0xbe, 0xef]
    );
}

#[test]
fn selected_edit_preserves_actual_appearance_owners_and_their_relations() {
    let source = source_appearance_geometry(true, true);
    let mut input = ValidatedScene::from_node_scene(source.scene);
    let target = input
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let rows = scene_tables(&input).appearance.rows.materials.as_ptr();
    let payload = scene_tables(&input)
        .appearance
        .payloads
        .image_bytes
        .as_ptr();
    let text = scene_tables(&input).appearance.payloads.text.as_ptr();
    let normals = [[0.0, 0.0, 1.0]; 3];
    let mut replacement = SceneGeometryReplacement::new(target);
    replacement.normals = Some(VectorValues::F32(&normals));
    replacement.normal_domain = crate::attribute::AttributeDomain::Vertex;
    let report = publish_selected_edit(&mut input, &[replacement]);
    let appearance = &scene_tables(&input).appearance;
    assert_eq!(appearance.rows.materials.as_ptr(), rows);
    assert_eq!(appearance.payloads.image_bytes.as_ptr(), payload);
    assert_eq!(appearance.payloads.text.as_ptr(), text);
    assert_eq!(appearance.payloads.image_bytes, [0xde, 0xad, 0xbe, 0xef]);
    assert_eq!(appearance.rows.bindings[0].strength.get(), -2.0);
    assert_appearance_bindings(&input);
    drop(report);
    assert_eq!(
        scene_tables(&input).appearance.rows.bindings[0]
            .strength
            .get(),
        -2.0
    );
}

#[test]
fn interrupted_appearance_retention_releases_new_rows_and_preserves_both_source_owners() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    struct Stop {
        armed: Arc<AtomicBool>,
        polls: Arc<AtomicUsize>,
        at: usize,
    }
    impl baozi_operation::CancellationSignal for Stop {
        fn is_cancelled(&self) -> bool {
            self.armed.load(Ordering::Relaxed)
                && self.polls.fetch_add(1, Ordering::Relaxed) >= self.at
        }
    }
    let run = |at| {
        let source = source_appearance(true);
        let mut input = ValidatedScene::from_node_scene(source.scene);
        let generation = input.generation();
        let source_space = scene_tables(&input).spatial.space.clone();
        let rows = scene_tables(&input).appearance.rows.materials.as_ptr();
        let payload = scene_tables(&input)
            .appearance
            .payloads
            .image_bytes
            .as_ptr();
        let text = scene_tables(&input).appearance.payloads.text.as_ptr();
        let polls = Arc::new(AtomicUsize::new(0));
        let armed = Arc::new(AtomicBool::new(false));
        let result = retain_controlled_space(
            &mut input,
            double_lengths(),
            OperationControl::default().with_cancellation(Stop {
                armed: Arc::clone(&armed),
                polls: Arc::clone(&polls),
                at,
            }),
            || armed.store(true, Ordering::Relaxed),
        );
        let appearance = &scene_tables(&input).appearance;
        assert_eq!(appearance.payloads.image_bytes.as_ptr(), payload);
        assert_eq!(appearance.payloads.text.as_ptr(), text);
        assert_eq!(appearance.payloads.image_bytes, [0xde, 0xad, 0xbe, 0xef]);
        if at == usize::MAX {
            assert!(result.completed.evidence.is_some());
            assert_ne!(appearance.rows.materials.as_ptr(), rows);
            assert_ne!(input.generation(), generation);
            assert_eq!(appearance.rows.bindings[0].strength.get(), -4.0);
        } else {
            assert_cancelled_edit(&result);
            assert_eq!(input.generation(), generation);
            assert_eq!(scene_tables(&input).spatial.space, source_space);
            assert_eq!(appearance.rows.materials.as_ptr(), rows);
            assert_eq!(appearance.rows.bindings[0].strength.get(), -2.0);
            assert_eq!(
                appearance.rows.materials[0]
                    .factors
                    .thickness()
                    .unwrap()
                    .thickness(),
                4.0
            );
        }
        assert_appearance_bindings(&input);
        polls.load(Ordering::Relaxed)
    };
    let polls = run(usize::MAX);
    assert!(polls > 0, "expected cancellable retained-row work");
    for at in 0..polls {
        run(at);
    }
}
