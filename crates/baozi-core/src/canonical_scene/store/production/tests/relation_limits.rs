use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    finish_output, fixture_operation,
};
use std::convert::Infallible;

use crate::attribute::{AttributeDomain, AttributeSemantic};
use crate::canonical_scene::store::production::control::CanonicalAuthoringControl;
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AnimationChannelAuthoring, AnimationClipAuthoring,
    AnimationExtrapolation, AnimationInterpolation, AnimationTargetAuthoring, AnimationTimeDomain,
    AppearanceAuthoringBatch, AuthoringRange, CameraLocalId, DeformationAuthoringBatch,
    GeometryAttributeAuthoring, GeometryAuthoringBatch, GeometryLogicalMeshAuthoring,
    GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, ImageAuthoring, ImageLocalId,
    LightLocalId, NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId, Presence, SamplerAuthoring,
    SamplerLocalId, SkinAuthoring, SpatialAuthoringBatch, TextureAuthoring,
};
use crate::canonical_scene::store::production::{
    AnimationAuthoringFailure, AnimationAuthoringLimit, AnimationAuthoringSemanticError,
    GeometryAuthoringFailure, GeometryAuthoringLimit, GeometryAuthoringSemanticError,
};
use crate::canonical_scene::store::production::{
    AppearanceAuthoringFailure, AppearanceAuthoringLimit, AppearanceAuthoringSemanticError,
    AppearanceConstruction,
};
use crate::canonical_scene::store::production::{
    DeformationAuthoringFailure, DeformationAuthoringLimit, DeformationAuthoringSemanticError,
    DeformationConstruction,
};
use crate::canonical_scene::store::production::{
    NodeAuthoringFailure, NodeAuthoringLimit, NodeAuthoringSemanticError, NodeConstruction,
    SpatialConstruction, node_metrics, remaining_limits_after, spatial_metrics,
};
use crate::canonical_scene::store::production::{
    ProfileAuthoringFailure, ProfileAuthoringLimit, ProfileAuthoringSemanticError,
    ProfileOwnerCatalog, ProfileOwnerCounts, ProfileOwnerLayout,
};
use crate::canonical_scene::store::typed_storage::animation::build::AnimationConstruction;
use crate::canonical_scene::store::typed_storage::build::TypedStorageBuildControl;
use crate::canonical_scene::store::typed_storage::geometry::build::GeometryConstruction;
use crate::canonical_scene::store::typed_storage::profile::construction::ProfileConstruction;
use crate::deform::SkinMatrixSpaces;
use crate::entity::{
    AuthoredTransform, CameraProjection, LightDefinition, LightEmission, LightKind,
};
use crate::image::SamplerState;
use crate::math::{Color, Mat4};
use crate::scene_space::SceneSpace;
use crate::{LocalAxes, SceneValidationLimits, SceneValidationWork};

use super::{TestControl, compile, parent, profile_fixture, trs};

struct RelationControl;

impl TypedStorageBuildControl for RelationControl {
    type Error = Infallible;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        Ok(action())
    }

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        Ok(action())
    }
}

impl CanonicalAuthoringControl for RelationControl {
    type Error = Infallible;
    type Reservation = ();

    fn poll(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn run_unit<R>(
        &mut self,
        _work: SceneValidationWork,
        mut action: impl FnMut() -> R,
    ) -> Result<R, Self::Error> {
        Ok(action())
    }

    fn reserve_scratch(&mut self, _bytes: u64) -> Result<Self::Reservation, Self::Error> {
        Ok(())
    }

    fn validate_scratch(&mut self, _reservation: &Self::Reservation) -> Result<(), Self::Error> {
        Ok(())
    }

    fn resize_scratch(
        &mut self,
        _reservation: &mut Self::Reservation,
        _required_bytes: u64,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
}

fn expect_node_semantic(
    result: Result<NodeConstruction<'_, ()>, NodeAuthoringFailure<Infallible>>,
) -> NodeAuthoringSemanticError {
    match result {
        Err(NodeAuthoringFailure::Semantic(error)) => error,
        Err(NodeAuthoringFailure::Control(error)) => match error {},
        Ok(batch) => panic!("expected node semantic failure, got {batch:?}"),
    }
}

#[test]
fn node_relation_limits_reject_each_one_short() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent), trs(parent(0, 0))];
    let input = NodeAuthoringBatch::new(Presence::Present(&roots), &nodes);

    let mut edge_control = RelationControl;
    let edge_error = expect_node_semantic(NodeConstruction::compile(
        input,
        SceneValidationLimits::default().with_max_edges(1),
        &mut edge_control,
    ));
    assert!(matches!(
        edge_error,
        NodeAuthoringSemanticError::LimitExceeded {
            limit: NodeAuthoringLimit::Edges,
            actual: 2,
            maximum: 1,
        }
    ));
    let mut reference_control = RelationControl;
    let reference_error = expect_node_semantic(NodeConstruction::compile(
        input,
        SceneValidationLimits::default().with_max_references(1),
        &mut reference_control,
    ));
    assert!(matches!(
        reference_error,
        NodeAuthoringSemanticError::LimitExceeded {
            limit: NodeAuthoringLimit::References,
            actual: 2,
            maximum: 1,
        }
    ));
}

fn expect_appearance_semantic(
    result: Result<AppearanceConstruction<'_>, AppearanceAuthoringFailure<Infallible>>,
) -> AppearanceAuthoringSemanticError {
    match result {
        Err(AppearanceAuthoringFailure::Semantic(error)) => error,
        Err(AppearanceAuthoringFailure::Control(error)) => match error {},
        Ok(_) => panic!("expected appearance semantic failure"),
    }
}

#[test]
fn appearance_relation_limits_reject_each_one_short() {
    let image_bytes = [1_u8];
    let images = [ImageAuthoring::encoded(&image_bytes, Presence::Absent)];
    let samplers = [SamplerAuthoring::new(SamplerState::CANONICAL_DEFAULT)];
    let textures = [TextureAuthoring::new(
        ImageLocalId::new(0),
        SamplerLocalId::new(0),
    )];
    let input = AppearanceAuthoringBatch::new(&images, &samplers, &textures, &[], &[]);

    let mut edge_control = RelationControl;
    let edge_error = expect_appearance_semantic(AppearanceConstruction::measure(
        input,
        crate::canonical_scene::store::production::ResourceSnapshotAuthoringTable::empty(),
        SceneValidationLimits::default().with_max_edges(1),
        &mut edge_control,
    ));
    assert!(matches!(
        edge_error,
        AppearanceAuthoringSemanticError::LimitExceeded {
            limit: AppearanceAuthoringLimit::Edges,
            actual: 2,
            maximum: 1,
        }
    ));
    let mut reference_control = RelationControl;
    let reference_error = expect_appearance_semantic(AppearanceConstruction::measure(
        input,
        crate::canonical_scene::store::production::ResourceSnapshotAuthoringTable::empty(),
        SceneValidationLimits::default().with_max_references(1),
        &mut reference_control,
    ));
    assert!(matches!(
        reference_error,
        AppearanceAuthoringSemanticError::LimitExceeded {
            limit: AppearanceAuthoringLimit::References,
            actual: 2,
            maximum: 1,
        }
    ));
}

fn expect_geometry_semantic(
    result: Result<GeometryConstruction<'_>, GeometryAuthoringFailure<Infallible>>,
) -> GeometryAuthoringSemanticError {
    match result {
        Err(GeometryAuthoringFailure::Semantic(error)) => error,
        Err(GeometryAuthoringFailure::Control(error)) => match error {},
        Ok(_) => panic!("expected geometry semantic failure"),
    }
}

#[test]
fn geometry_measurement_accepts_exact_relation_limits_and_rejects_each_one_short() {
    let positions = [0.0_f32, 0.0, 0.0];
    let attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &positions,
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let logical_meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];

    let input = GeometryAuthoringBatch::new(&logical_meshes, &primitives, &attributes, &[]);
    let exact = SceneValidationLimits::default()
        .with_max_edges(2)
        .with_max_references(2);
    let mut control = RelationControl;
    let measured = GeometryConstruction::measure(input, exact, &mut control)
        .expect("exact geometry relation limits must accept the input");
    assert_eq!(measured.edge_count(), 2);
    assert_eq!(measured.reference_count(), 2);
    let mut operation = fixture_operation();
    let geometry = operation
        .with_output_execution(|execution| measured.retain(execution, &[]))
        .expect("geometry admitted at exact relation limits must build");
    let _geometry = finish_output(operation, geometry);

    for (limit, one_short) in [
        (GeometryAuthoringLimit::Edges, exact.with_max_edges(1)),
        (
            GeometryAuthoringLimit::References,
            exact.with_max_references(1),
        ),
    ] {
        let error = expect_geometry_semantic(GeometryConstruction::measure(
            input,
            one_short,
            &mut control,
        ));
        assert!(matches!(
            error,
            GeometryAuthoringSemanticError::LimitExceeded {
                limit: actual_limit,
                actual: 2,
                maximum: 1,
            } if actual_limit == limit
        ));
    }
}

fn expect_animation_semantic(
    result: Result<AnimationConstruction<'_>, AnimationAuthoringFailure<Infallible>>,
) -> AnimationAuthoringSemanticError {
    match result {
        Err(AnimationAuthoringFailure::Semantic(error)) => error,
        Err(AnimationAuthoringFailure::Control(error)) => match error {},
        Ok(_) => panic!("expected animation semantic failure"),
    }
}

#[test]
fn animation_measurement_accepts_exact_limits_and_rejects_each_one_short() {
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
    let input = AnimationAuthoringBatch::new(&clips, &channels);

    let mut control = RelationControl;
    let measured =
        AnimationConstruction::measure(input, SceneValidationLimits::default(), &mut control)
            .expect("animation construction metrics are representable");
    assert_eq!(measured.entity_count(), 2);
    assert_eq!(measured.edge_count(), 2);
    assert_eq!(measured.reference_count(), 2);
    assert_eq!(measured.semantic_cell_count(), 8);
    let work = measured.construction_work();
    let canonical_bytes = measured.canonical_bytes();
    let exact = SceneValidationLimits::default()
        .with_max_entities(2)
        .with_max_edges(2)
        .with_max_references(2)
        .with_max_payload_cells(8)
        .with_max_work(work)
        .with_max_canonical_bytes(canonical_bytes)
        .with_max_scratch_bytes(0);
    AnimationConstruction::measure(input, exact, &mut control)
        .expect("exact animation construction limits must accept the input");

    for (limit, actual, one_short) in [
        (
            AnimationAuthoringLimit::Entities,
            2,
            exact.with_max_entities(1),
        ),
        (AnimationAuthoringLimit::Edges, 2, exact.with_max_edges(1)),
        (
            AnimationAuthoringLimit::References,
            2,
            exact.with_max_references(1),
        ),
        (
            AnimationAuthoringLimit::SemanticCells,
            8,
            exact.with_max_payload_cells(7),
        ),
        (
            AnimationAuthoringLimit::Work,
            work,
            exact.with_max_work(work - 1),
        ),
        (
            AnimationAuthoringLimit::CanonicalBytes,
            canonical_bytes,
            exact.with_max_canonical_bytes(canonical_bytes - 1),
        ),
    ] {
        let error = expect_animation_semantic(AnimationConstruction::measure(
            input,
            one_short,
            &mut control,
        ));
        assert!(matches!(
            error,
            AnimationAuthoringSemanticError::LimitExceeded {
                limit: actual_limit,
                actual: actual_count,
                maximum,
            } if actual_limit == limit && actual_count == actual && maximum == actual - 1
        ));
    }
}

fn expect_deformation_semantic(
    result: Result<DeformationConstruction<'_, '_>, DeformationAuthoringFailure<Infallible>>,
) -> DeformationAuthoringSemanticError {
    match result {
        Err(DeformationAuthoringFailure::Semantic(error)) => error,
        Err(DeformationAuthoringFailure::Control(error)) => match error {},
        Ok(batch) => panic!("expected deformation semantic failure, got {batch:?}"),
    }
}

#[test]
fn deformation_relation_limits_reject_each_one_short() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent), trs(parent(0, 0))];
    let mut setup_control = TestControl::default();
    let compiled_nodes = compile(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut setup_control,
    )
    .expect("the two skin-joint nodes must compile");
    let construction = GeometryConstruction::measure(
        GeometryAuthoringBatch::empty(),
        SceneValidationLimits::default(),
        &mut setup_control,
    )
    .expect("empty geometry measurement must succeed for the skin fixture");
    let mut operation = fixture_operation();
    let geometry = operation
        .with_output_execution(|execution| {
            construction.retain(execution, compiled_nodes.canonical_index_by_local())
        })
        .expect("empty geometry storage must build for the skin fixture");
    let geometry_owner = finish_output(operation, geometry);
    let geometry = &geometry_owner;
    let joints = [NodeLocalId::new(0), NodeLocalId::new(1)];
    let inverse_bind_matrices = [Mat4::IDENTITY, Mat4::IDENTITY];
    let skins = [SkinAuthoring::new(
        Presence::Absent,
        &joints,
        &inverse_bind_matrices,
        Presence::Absent,
        SkinMatrixSpaces::canonical(),
    )];
    let input = DeformationAuthoringBatch::new(&skins, &[], &[], &[], &[]);

    let mut edge_control = RelationControl;
    let edge_error = expect_deformation_semantic(DeformationConstruction::measure(
        input,
        geometry,
        compiled_nodes.canonical_index_by_local(),
        SceneValidationLimits::default().with_max_edges(1),
        &mut edge_control,
    ));
    assert!(matches!(
        edge_error,
        DeformationAuthoringSemanticError::LimitExceeded {
            limit: DeformationAuthoringLimit::Edges,
            actual: 2,
            maximum: 1,
        }
    ));
    let mut reference_control = RelationControl;
    let reference_error = expect_deformation_semantic(DeformationConstruction::measure(
        input,
        geometry,
        compiled_nodes.canonical_index_by_local(),
        SceneValidationLimits::default().with_max_references(1),
        &mut reference_control,
    ));
    assert!(matches!(
        reference_error,
        DeformationAuthoringSemanticError::LimitExceeded {
            limit: DeformationAuthoringLimit::References,
            actual: 2,
            maximum: 1,
        }
    ));
}

#[test]
fn node_attachments_consume_scene_relation_limits_before_spatial_definitions() {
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
    .expect("the test camera projection must be valid")];
    let lights = [LightDefinition::new(
        LightKind::directional(),
        LocalAxes::STANDARD,
        LightEmission::try_from_scaled_linear_srgb(Color::WHITE, 10.0)
            .expect("the test light emission must be valid"),
    )];
    let spatial_input = SpatialAuthoringBatch::new(&SceneSpace::STANDARD_TARGET, &cameras, &lights);
    let node_input = NodeAuthoringBatch::new(Presence::Present(&roots), &nodes);
    let exact = SceneValidationLimits::default()
        .with_max_edges(3)
        .with_max_references(3);
    let mut control = RelationControl;
    let construction = NodeConstruction::compile(node_input, exact, &mut control)
        .expect("one synthetic-root edge and both attachment edges fit exact limits");
    assert_eq!(construction.edge_count(), 1 + 2);
    assert_eq!(construction.reference_count(), 1 + 2);
    let spatial_limits = remaining_limits_after(node_metrics(&construction), exact)
        .expect("node relations consume the same Scene remainder");
    assert_eq!(spatial_limits.max_edges(), 0);
    assert_eq!(spatial_limits.max_references(), 0);
    let spatial = SpatialConstruction::measure(spatial_input, spatial_limits, &mut control)
        .expect("spatial definitions do not consume attachment relations a second time");
    assert_eq!(spatial.edge_count(), 0);
    assert_eq!(spatial.reference_count(), 0);
    let remaining = remaining_limits_after(spatial_metrics(&spatial), spatial_limits)
        .expect("definitions still fit after all Scene relation allowance was consumed");
    assert_eq!(remaining.max_edges(), 0);
    assert_eq!(remaining.max_references(), 0);
    let spatial = spatial
        .build(&mut control)
        .expect("actual definitions must build")
        .0;
    let actual = construction
        .build(&spatial, &mut control)
        .expect("node attachments bind the actual spatial tables")
        .0;
    assert_eq!(actual.nodes[1].camera, Some(0));
    assert_eq!(actual.nodes[1].light, Some(0));

    for (expected_limit, limits) in [
        (NodeAuthoringLimit::Edges, exact.with_max_edges(2)),
        (NodeAuthoringLimit::References, exact.with_max_references(2)),
    ] {
        assert!(matches!(
            expect_node_semantic(NodeConstruction::compile(node_input, limits, &mut control)),
            NodeAuthoringSemanticError::LimitExceeded { limit, actual: 3, maximum: 2 }
                if limit == expected_limit
        ));
    }
}

#[test]
fn profile_measurement_accepts_exact_relation_limits_and_rejects_each_one_short() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let nodes = NodeAuthoringBatch::new(Presence::Present(&roots), &nodes);
    let profile = profile_fixture(
        spatial,
        nodes,
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::empty(),
        DeformationAuthoringBatch::empty(),
        AnimationAuthoringBatch::empty(),
    );
    let layout = ProfileOwnerLayout::try_new(ProfileOwnerCounts {
        nodes: 1,
        cameras: 0,
        lights: 0,
        images: 0,
        samplers: 0,
        textures: 0,
        texture_bindings: 0,
        materials: 0,
        logical_meshes: 0,
        primitives: 0,

        mesh_instances: 0,
        skins: 0,
        morph_definitions: 0,
        morph_deltas: 0,
        animation_clips: 0,
        animation_channels: 0,
    })
    .expect("the actual fixture owner layout is representable");
    let map = [1];
    let geometry =
        crate::canonical_scene::store::typed_storage::geometry::fixtures::GeometryFixtures::new()
            .finish(
            crate::canonical_scene::store::typed_storage::geometry::fixtures::GeometryFixtureData {
                logical_meshes: Vec::new(),
                primitives: Vec::new().into(),
                attributes: Vec::new(),
                mesh_instances: Vec::new(),
                names: Vec::new(),
            },
        );
    let owners = ProfileOwnerCatalog::new(&map, &geometry, layout);
    let baseline = ProfileConstruction::measure(
        profile.batch(),
        owners,
        SceneValidationLimits::default(),
        &mut RelationControl,
    )
    .expect("the profile descriptors must be measurable");
    let edges = baseline.edge_count();
    let references = baseline.reference_count();
    assert!(edges > 0);
    assert!(references > 0);
    let exact = SceneValidationLimits::default()
        .with_max_edges(edges)
        .with_max_references(references);
    ProfileConstruction::measure(profile.batch(), owners, exact, &mut RelationControl)
        .expect("both exact relation limits must be inclusive");
    for (limits, expected_limit, expected_actual) in [
        (
            exact.with_max_edges(edges - 1),
            ProfileAuthoringLimit::Edges,
            edges,
        ),
        (
            exact.with_max_references(references - 1),
            ProfileAuthoringLimit::References,
            references,
        ),
    ] {
        assert!(matches!(
            ProfileConstruction::measure(profile.batch(), owners, limits, &mut RelationControl),
            Err(ProfileAuthoringFailure::Semantic(
                ProfileAuthoringSemanticError::LimitExceeded { limit, actual, maximum }
            )) if limit == expected_limit && actual == expected_actual && maximum == expected_actual - 1
        ));
    }
}
