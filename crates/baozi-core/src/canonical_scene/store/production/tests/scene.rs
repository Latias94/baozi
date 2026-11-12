use crate::SceneValidationLimits;
use crate::appearance::{
    AlphaMode, ColorInterpretation, MaterialFactors, MaterialSemantics, ShadingModel,
    TextureBindingSemantics, TextureBlendOperation, TextureChannelSwizzle, TextureRole,
    TextureStrength, TextureTransform,
};
use crate::canonical_scene::store::typed_storage::animation::build::AnimationConstruction;
use crate::canonical_scene::store::typed_storage::geometry::build::GeometryConstruction;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    finish_output, fixture_operation,
};
use crate::canonical_scene::store::typed_storage::profile::construction::ProfileConstruction;

use super::super::{
    AnimationAuthoringBatch, AnimationChannelAuthoring, AnimationClipAuthoring,
    AnimationExtrapolation, AnimationInterpolation, AnimationTargetAuthoring,
    AppearanceAuthoringBatch, AppearanceConstruction, AuthoringRange, CameraLocalId,
    DeformationAuthoringBatch, DeformationConstruction, GeometryAuthoringBatch, ImageAuthoring,
    ImageLocalId, LightLocalId, MaterialAuthoring, MaterialBindingAuthoring, NodeAuthoringBatch,
    NodeAuthoringNode, NodeLocalId, Presence, ProfileAuthoringBatch, ProfileOwnerCatalog,
    ProfileOwnerCounts, ProfileOwnerLayout, SamplerAuthoring, SamplerLocalId,
    SceneAuthoringAggregateError, SceneAuthoringAggregateLimit, SceneAuthoringBatch,
    SceneInputEnvelopeError, SpatialAuthoringBatch, SpatialConstruction, TextureAuthoring,
    TextureLocalId, animation_metrics, appearance_metrics, deformation_metrics, geometry_metrics,
    node_metrics, profile_metrics, remaining_limits_after, spatial_metrics,
    validate_scene_input_envelope,
};
use super::{
    LineageAuthoringBatch, MetadataAuthoringBatch, TestControl, compile, profile_fixture, trs,
};
use crate::LocalAxes;
use crate::animation::AnimationTimeDomain;
use crate::entity::{AuthoredTransform, CameraProjection, LightDefinition, LightKind};
use crate::image::SamplerState;
use crate::math::Color;
use crate::scene_space::SceneSpace;

struct EmptySceneInput<'input> {
    nodes: NodeAuthoringBatch<'input>,
    profile: super::ProfileFixture,
}

impl EmptySceneInput<'_> {
    fn batch(&self) -> SceneAuthoringBatch<'_> {
        let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
        let appearance = AppearanceAuthoringBatch::empty();
        let geometry = GeometryAuthoringBatch::empty();
        let deformation = DeformationAuthoringBatch::empty();
        let animations = AnimationAuthoringBatch::empty();
        SceneAuthoringBatch::new(
            spatial,
            self.nodes,
            appearance,
            geometry,
            deformation,
            animations,
            self.profile.batch(),
        )
    }
}

fn empty_scene_input<'input>(
    roots: Presence<&'input [NodeLocalId]>,
    nodes: &'input [NodeAuthoringNode],
) -> EmptySceneInput<'input> {
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let nodes = NodeAuthoringBatch::new(roots, nodes);
    let appearance = AppearanceAuthoringBatch::empty();
    let geometry = GeometryAuthoringBatch::empty();
    let deformation = DeformationAuthoringBatch::empty();
    let animations = AnimationAuthoringBatch::empty();
    let profile = profile_fixture(
        spatial,
        nodes,
        appearance,
        geometry,
        deformation,
        animations,
    );
    EmptySceneInput { nodes, profile }
}

fn checked_total<const N: usize>(values: [u64; N]) -> u64 {
    values
        .into_iter()
        .try_fold(0_u64, u64::checked_add)
        .expect("test metric total is representable")
}

#[test]
fn scene_envelope_accepts_empty_and_populated_inputs() {
    let empty_roots = [];
    let empty_nodes = [];
    let empty_input = empty_scene_input(Presence::Present(&empty_roots), &empty_nodes);
    validate_scene_input_envelope(empty_input.batch(), SceneValidationLimits::default())
        .expect("the empty Scene shape is representable");

    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let populated_input = empty_scene_input(Presence::Present(&roots), &nodes);
    validate_scene_input_envelope(populated_input.batch(), SceneValidationLimits::default())
        .expect("the populated node shape is representable");
}

#[test]
fn scene_envelope_rejects_top_level_input_limit_overflow() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let node_limit_input = empty_scene_input(Presence::Present(&roots), &nodes);

    assert!(matches!(
        validate_scene_input_envelope(
            node_limit_input.batch(),
            SceneValidationLimits::default().with_max_nodes(1),
        ),
        Err(SceneInputEnvelopeError::LimitExceeded {
            limit: "nodes",
            actual: 2,
            maximum: 1,
        })
    ));
    let entity_limit_input = empty_scene_input(Presence::Present(&roots), &nodes);
    assert!(matches!(
        validate_scene_input_envelope(
            entity_limit_input.batch(),
            SceneValidationLimits::default().with_max_entities(1),
        ),
        Err(SceneInputEnvelopeError::LimitExceeded {
            limit: "entity lower bound",
            actual: 5,
            maximum: 1,
        })
    ));
}

#[test]
fn scene_envelope_does_not_inspect_invalid_nested_animation() {
    let channels = [AnimationChannelAuthoring::new(
        0,
        AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(99)),
        AnimationInterpolation::CubicSpline,
        AnimationExtrapolation::SourceDefault,
        AnimationExtrapolation::SourceDefault,
        &[],
        &[],
        Presence::Absent,
        Presence::Absent,
    )];
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let nodes = NodeAuthoringBatch::new(Presence::Absent, &[]);
    let appearance = AppearanceAuthoringBatch::empty();
    let geometry = GeometryAuthoringBatch::empty();
    let deformation = DeformationAuthoringBatch::empty();
    let animations = AnimationAuthoringBatch::new(&[], &channels);
    let profile = profile_fixture(
        spatial,
        nodes,
        appearance,
        geometry,
        deformation,
        animations,
    );
    let input = SceneAuthoringBatch::new(
        spatial,
        nodes,
        appearance,
        geometry,
        deformation,
        animations,
        profile.batch(),
    );
    let limits = SceneValidationLimits::default()
        .with_max_nodes(1)
        .with_max_entities(5)
        .with_max_payload_cells(0)
        .with_max_work(0)
        .with_max_scratch_bytes(0);

    validate_scene_input_envelope(input, limits)
        .expect("the envelope must not inspect invalid nested animation semantics");
}

#[test]
fn scene_envelope_does_not_inspect_invalid_nested_appearance() {
    let role = TextureRole::BaseColor;
    let channel_mapping = TextureChannelSwizzle::RGBA;
    let color_interpretation = ColorInterpretation::SrgbColor;
    let blend = TextureBlendOperation::Replace;
    let binding_semantics = TextureBindingSemantics::new(
        role,
        0,
        channel_mapping,
        color_interpretation,
        TextureTransform::IDENTITY,
        TextureStrength::ONE,
        blend,
        None,
    );
    let shading = ShadingModel::Unlit;
    let alpha = AlphaMode::Opaque;
    let material_semantics =
        MaterialSemantics::new(shading, alpha, false, MaterialFactors::empty());
    let bindings = [MaterialBindingAuthoring::new(
        TextureLocalId::new(0),
        binding_semantics,
    )];
    let materials = [MaterialAuthoring::new(
        AuthoringRange::new(0, 1),
        material_semantics,
    )];
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let nodes = NodeAuthoringBatch::new(Presence::Absent, &[]);
    let appearance = AppearanceAuthoringBatch::new(&[], &[], &[], &bindings, &materials);
    let geometry = GeometryAuthoringBatch::empty();
    let deformation = DeformationAuthoringBatch::empty();
    let animations = AnimationAuthoringBatch::empty();
    let profile = profile_fixture(
        spatial,
        nodes,
        appearance,
        geometry,
        deformation,
        animations,
    );
    let input = SceneAuthoringBatch::new(
        spatial,
        nodes,
        appearance,
        geometry,
        deformation,
        animations,
        profile.batch(),
    );

    let limits = SceneValidationLimits::default()
        .with_max_payload_cells(0)
        .with_max_work(0)
        .with_max_canonical_bytes(0)
        .with_max_scratch_bytes(0);
    // The binding targets an absent texture. Controlled semantic validation owns that error;
    // the input envelope reads only top-level collection lengths.
    validate_scene_input_envelope(input, limits)
        .expect("appearance envelope should be representable without deep validation");
}

#[test]
fn large_typed_tables_validate_envelope_without_traversal_or_allocation() {
    const ROWS: usize = 4_096;
    let nodes = vec![trs(Presence::Absent); ROWS];
    let images = vec![ImageAuthoring::encoded(&[], Presence::Absent); ROWS];
    let samplers = vec![SamplerAuthoring::new(SamplerState::CANONICAL_DEFAULT); ROWS];
    let textures =
        vec![
            TextureAuthoring::new(ImageLocalId::new(u32::MAX), SamplerLocalId::new(u32::MAX));
            ROWS
        ];
    let bindings = vec![
        MaterialBindingAuthoring::new(
            TextureLocalId::new(u32::MAX),
            TextureBindingSemantics::new(
                TextureRole::BaseColor,
                u16::MAX,
                TextureChannelSwizzle::RGBA,
                ColorInterpretation::SrgbColor,
                TextureTransform::IDENTITY,
                TextureStrength::ONE,
                TextureBlendOperation::Replace,
                None,
            ),
        );
        ROWS
    ];
    let materials = vec![
        MaterialAuthoring::new(
            AuthoringRange::new(u32::MAX, u32::MAX),
            MaterialSemantics::new(
                ShadingModel::Unlit,
                AlphaMode::Opaque,
                false,
                MaterialFactors::empty()
            ),
        );
        ROWS
    ];
    let times = [f64::NAN];
    let values = [f32::NAN];
    let channels = vec![
        AnimationChannelAuthoring::new(
            u32::MAX,
            AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(u32::MAX)),
            AnimationInterpolation::CubicSpline,
            AnimationExtrapolation::SourceDefault,
            AnimationExtrapolation::SourceDefault,
            &times,
            &values,
            Presence::Absent,
            Presence::Absent,
        );
        ROWS
    ];
    let clips = vec![
        AnimationClipAuthoring::new(
            u32::MAX,
            f64::NAN,
            AnimationTimeDomain::Seconds,
            AuthoringRange::new(u32::MAX, u32::MAX),
        );
        ROWS
    ];
    // No complete profile or valid nested payload is supplied: this seam may inspect only lengths.
    let input = SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        NodeAuthoringBatch::new(Presence::Absent, &nodes),
        AppearanceAuthoringBatch::new(&images, &samplers, &textures, &bindings, &materials),
        GeometryAuthoringBatch::empty(),
        DeformationAuthoringBatch::empty(),
        AnimationAuthoringBatch::new(&clips, &channels),
        ProfileAuthoringBatch::new(
            LineageAuthoringBatch::new(&[], &[], &[], &[]),
            MetadataAuthoringBatch::empty(),
        ),
    );
    let entities = (8 * ROWS + 1) as u64;
    let limits = SceneValidationLimits::default()
        .with_max_nodes(ROWS as u64 + 1)
        .with_max_entities(entities)
        .with_max_payload_cells(0)
        .with_max_work(0)
        .with_max_canonical_bytes(0)
        .with_max_scratch_bytes(0);
    let allocations = allocation_counter::measure(|| {
        validate_scene_input_envelope(input, limits).unwrap();
        assert!(matches!(
            validate_scene_input_envelope(input, limits.with_max_entities(entities - 1)),
            Err(SceneInputEnvelopeError::LimitExceeded { limit: "entity lower bound", actual, maximum })
                if actual == entities && maximum == entities - 1
        ));
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
}

#[test]
fn scene_remainder_accepts_exact_limits_and_rejects_each_one_short() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Present(CameraLocalId::new(0)),
        Presence::Present(LightLocalId::new(0)),
    )];
    let cameras = [CameraProjection::perspective(
        LocalAxes::STANDARD,
        1.0,
        Some(16.0 / 9.0),
        0.1,
        Some(100.0),
    )
    .expect("test camera projection")];
    let lights = [LightDefinition::try_from_scaled_linear_srgb(
        LightKind::directional(),
        LocalAxes::STANDARD,
        Color::WHITE,
        1.0,
    )
    .expect("test directional light")];
    let mut control = TestControl::default();
    let defaults = SceneValidationLimits::default();
    let spatial_input = SpatialAuthoringBatch::new(&SceneSpace::STANDARD_TARGET, &cameras, &lights);
    let node_input = NodeAuthoringBatch::new(Presence::Present(&roots), &nodes);
    let appearance_input = AppearanceAuthoringBatch::empty();
    let geometry_input = GeometryAuthoringBatch::empty();
    let deformation_input = DeformationAuthoringBatch::empty();
    let times = [0.0_f64, 1.0];
    let values = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0];
    let channels = [AnimationChannelAuthoring::new(
        0,
        AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
        AnimationInterpolation::Linear,
        AnimationExtrapolation::SourceDefault,
        AnimationExtrapolation::SourceDefault,
        &times,
        &values,
        Presence::Absent,
        Presence::Absent,
    )];
    let clips = [AnimationClipAuthoring::new(
        0,
        1.0,
        AnimationTimeDomain::Seconds,
        AuthoringRange::new(0, 1),
    )];
    let animation_input = AnimationAuthoringBatch::new(&clips, &channels);
    let profile = profile_fixture(
        spatial_input,
        node_input,
        appearance_input,
        geometry_input,
        deformation_input,
        animation_input,
    );

    let spatial_batch = SpatialConstruction::measure(spatial_input, defaults, &mut control)
        .expect("spatial definitions are measurable without node placement input");
    let node_batch = compile(Presence::Present(&roots), &nodes, defaults, &mut control)
        .expect("node descriptors and forest compile independently");
    assert_eq!(spatial_batch.edge_count(), 0);
    assert_eq!(spatial_batch.reference_count(), 0);
    assert_eq!(spatial_batch.semantic_cell_count(), 8 + 9 + 9);
    assert_eq!(node_batch.edge_count(), 1 + 2);
    assert_eq!(node_batch.reference_count(), 1 + 2);
    assert_eq!(node_batch.semantic_cell_count(), 10 + 2 + 2);
    let appearance_batch = AppearanceConstruction::measure(
        appearance_input,
        super::super::ResourceSnapshotAuthoringTable::empty(),
        defaults,
        &mut control,
    )
    .expect("empty appearance domain validates independently");
    let geometry_construction =
        GeometryConstruction::measure(geometry_input, defaults, &mut control)
            .expect("empty geometry construction metrics are representable");
    let geometry_metrics = geometry_metrics(&geometry_construction);
    let geometry_entities = geometry_construction.entity_count();
    let geometry_edges = geometry_construction.edge_count();
    let geometry_references = geometry_construction.reference_count();
    let geometry_semantic_cells = geometry_construction.semantic_cell_count();
    let geometry_work = geometry_construction.construction_work();
    let geometry_canonical_bytes = geometry_construction.canonical_bytes();
    let geometry_scratch_bytes = geometry_construction.scratch_bytes();
    let mut geometry_operation = fixture_operation();
    let geometry = geometry_operation
        .with_output_execution(|execution| {
            geometry_construction.retain(execution, node_batch.canonical_index_by_local())
        })
        .expect("empty geometry storage builds independently");
    let (geometry_owner, _) = finish_output(geometry_operation, geometry);
    let geometry = geometry_owner.as_ref();
    let deformation_batch = DeformationConstruction::measure(
        deformation_input,
        geometry,
        node_batch.canonical_index_by_local(),
        defaults,
        &mut control,
    )
    .expect("deformation measurement binds actual geometry and the actual node map");
    let deformation_metrics = deformation_metrics(&deformation_batch);
    let deformation_entities = deformation_batch.entity_count();
    let deformation_edges = deformation_batch.edge_count();
    let deformation_references = deformation_batch.reference_count();
    let deformation_semantic_cells = deformation_batch.semantic_cell_count();
    let deformation_work = deformation_batch.construction_work();
    let deformation_canonical_bytes = deformation_batch.canonical_bytes();
    let deformation_scratch_bytes = deformation_batch.scratch_bytes();
    let deformation = deformation_batch
        .build(&mut control)
        .expect("omitted deformation writes its final defaults directly")
        .0;
    let animation_batch = AnimationConstruction::measure(animation_input, defaults, &mut control)
        .expect("animation construction metrics are representable");
    let profile_layout = ProfileOwnerLayout::try_new(ProfileOwnerCounts {
        nodes: u32::try_from(node_batch.canonical_index_by_local().len()).unwrap(),
        cameras: spatial_batch.camera_count(),
        lights: spatial_batch.light_count(),
        images: appearance_input.images().len() as u32,
        samplers: appearance_input.samplers().len() as u32,
        textures: appearance_input.textures().len() as u32,
        texture_bindings: appearance_input.bindings().len() as u32,
        materials: appearance_input.materials().len() as u32,
        logical_meshes: u32::try_from(geometry.logical_meshes.len()).unwrap(),
        primitives: u32::try_from(geometry.primitives.len()).unwrap(),
        attributes: u32::try_from(geometry.attributes.len()).unwrap(),
        mesh_instances: u32::try_from(geometry.mesh_instances.len()).unwrap(),
        skins: u32::try_from(deformation.skins.len()).unwrap(),
        morph_definitions: u32::try_from(deformation.morph_definitions.len()).unwrap(),
        morph_deltas: u32::try_from(deformation.morph_deltas.len()).unwrap(),
        animation_clips: animation_batch.row_counts()[0] as u32,
        animation_channels: animation_batch.row_counts()[1] as u32,
    })
    .expect("profile owner layout is representable");
    let profile_owners =
        ProfileOwnerCatalog::new(node_batch.canonical_index_by_local(), profile_layout);
    let profile_batch =
        ProfileConstruction::measure(profile.batch(), profile_owners, defaults, &mut control)
            .expect("profile descriptors are measurable independently");
    let metrics = [
        spatial_metrics(&spatial_batch),
        node_metrics(&node_batch),
        appearance_metrics(&appearance_batch),
        geometry_metrics,
        deformation_metrics,
        animation_metrics(&animation_batch),
        profile_metrics(&profile_batch),
    ];

    let entities = checked_total([
        spatial_batch.entity_count(),
        node_batch.canonical_node_count(),
        appearance_batch.entity_count(),
        geometry_entities,
        deformation_entities,
        animation_batch.entity_count(),
        profile_batch.entity_count(),
    ]);
    let edges = checked_total([
        spatial_batch.edge_count(),
        node_batch.reference_count(),
        appearance_batch.edge_count(),
        geometry_edges,
        deformation_edges,
        animation_batch.edge_count(),
        profile_batch.edge_count(),
    ]);
    let references = checked_total([
        spatial_batch.reference_count(),
        node_batch.reference_count(),
        appearance_batch.reference_count(),
        geometry_references,
        deformation_references,
        animation_batch.reference_count(),
        profile_batch.reference_count(),
    ]);
    let semantic_cells = checked_total([
        spatial_batch.semantic_cell_count(),
        node_batch.semantic_cell_count(),
        appearance_batch.semantic_cell_count(),
        geometry_semantic_cells,
        deformation_semantic_cells,
        animation_batch.semantic_cell_count(),
        profile_batch.payload_cell_count(),
    ]);
    let work = checked_total([
        spatial_batch.construction_work(),
        node_batch.construction_work(),
        appearance_batch.construction_work(),
        geometry_work,
        deformation_work,
        animation_batch.construction_work(),
        profile_batch.construction_work(),
    ]);
    let canonical_bytes = checked_total([
        spatial_batch.canonical_bytes(),
        node_batch.canonical_bytes(),
        appearance_batch.canonical_bytes(),
        geometry_canonical_bytes,
        deformation_canonical_bytes,
        animation_batch.canonical_bytes(),
        profile_batch.canonical_bytes(),
    ]);
    let scratch_bytes = checked_total([
        spatial_batch.scratch_bytes(),
        node_batch.scratch_bytes(),
        appearance_batch.scratch_bytes(),
        geometry_scratch_bytes,
        deformation_scratch_bytes,
        animation_batch.scratch_bytes(),
        profile_batch.scratch_bytes(),
    ]);
    let exact = defaults
        .with_max_entities(entities)
        .with_max_edges(edges)
        .with_max_references(references)
        .with_max_payload_cells(semantic_cells)
        .with_max_work(work)
        .with_max_canonical_bytes(canonical_bytes)
        .with_max_scratch_bytes(scratch_bytes);

    let profile_limits = metrics[..6]
        .iter()
        .copied()
        .try_fold(exact, |remaining, domain| {
            remaining_limits_after(domain, remaining)
        })
        .expect("each preceding domain must consume the same Scene remainder");
    assert_eq!(profile_limits.max_entities(), profile_batch.entity_count());
    assert_eq!(profile_limits.max_edges(), profile_batch.edge_count());
    assert_eq!(
        profile_limits.max_references(),
        profile_batch.reference_count()
    );
    assert_eq!(
        profile_limits.max_payload_cells(),
        profile_batch.payload_cell_count()
    );
    assert_eq!(profile_limits.max_work(), profile_batch.construction_work());
    assert_eq!(
        profile_limits.max_canonical_bytes(),
        profile_batch.canonical_bytes()
    );
    assert_eq!(
        profile_limits.max_scratch_bytes(),
        profile_batch.scratch_bytes()
    );

    let exhausted = metrics
        .into_iter()
        .try_fold(exact, |remaining, domain| {
            remaining_limits_after(domain, remaining)
        })
        .expect("all domains must fit their exact cumulative Scene limits");
    assert_eq!(exhausted.max_entities(), 0);
    assert_eq!(exhausted.max_edges(), 0);
    assert_eq!(exhausted.max_references(), 0);
    assert_eq!(exhausted.max_payload_cells(), 0);
    assert_eq!(exhausted.max_work(), 0);
    assert_eq!(exhausted.max_canonical_bytes(), 0);
    assert_eq!(exhausted.max_scratch_bytes(), 0);

    for (limit, actual, one_short) in [
        (
            SceneAuthoringAggregateLimit::Entities,
            entities,
            exact.with_max_entities(entities - 1),
        ),
        (
            SceneAuthoringAggregateLimit::Edges,
            edges,
            exact.with_max_edges(edges - 1),
        ),
        (
            SceneAuthoringAggregateLimit::References,
            references,
            exact.with_max_references(references - 1),
        ),
        (
            SceneAuthoringAggregateLimit::SemanticCells,
            semantic_cells,
            exact.with_max_payload_cells(semantic_cells - 1),
        ),
        (
            SceneAuthoringAggregateLimit::Work,
            work,
            exact.with_max_work(work - 1),
        ),
        (
            SceneAuthoringAggregateLimit::CanonicalBytes,
            canonical_bytes,
            exact.with_max_canonical_bytes(canonical_bytes - 1),
        ),
        (
            SceneAuthoringAggregateLimit::ScratchBytes,
            scratch_bytes,
            exact.with_max_scratch_bytes(scratch_bytes - 1),
        ),
    ] {
        let result = metrics
            .into_iter()
            .try_fold(one_short, |remaining, domain| {
                remaining_limits_after(domain, remaining)
            });
        assert!(matches!(
            result,
            Err(SceneAuthoringAggregateError::LimitExceeded {
                limit: actual_limit,
                actual: actual_count,
                maximum,
            }) if actual_limit == limit && actual_count <= actual
                && actual_count.checked_sub(maximum) == Some(1)
        ));
    }

    drop(deformation);
    drop(geometry_owner);
    drop(node_batch);
    assert_eq!(control.live.get(), 0);
    assert_eq!(control.current_bytes.get(), 0);
}
