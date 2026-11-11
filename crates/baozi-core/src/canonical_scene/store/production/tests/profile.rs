use crate::canonical_scene::store::production::CanonicalMetadataOwner;
use std::cell::Cell;
use std::convert::Infallible;
use std::rc::Rc;
use std::sync::OnceLock;

use crate::canonical_scene::store::profile_provenance::issued_profile_segment_nonce_count_for_test;
use crate::canonical_scene::store::typed_storage::GeometryStorage;
use crate::canonical_scene::store::typed_storage::build::TypedStorageBuildControl;
use crate::canonical_scene::store::typed_storage::geometry::build::GeometryConstruction;
use crate::extension::{ExtensionArrayRef, ExtensionValueRef};
use crate::math::Vec3;
use crate::namespaced::NamespacedName;
use crate::provenance::{
    ContentDigest, OperationKind, OptionsDigest, ResourceIdentity, SourceDisplayName,
    SourceObjectKind, SourceObjectLocator,
};
use crate::scene_space::SceneSpace;
use crate::{FormatId, SceneValidationLimits, SceneValidationWork};

use super::super::plan::appearance::validate_appearance_batch_with_control;
use super::super::plan::deformation::validate_deformation_batch_with_control;
use super::super::plan::spatial::validate_spatial_batch_with_control;
use super::super::{
    AppearanceAuthoringBatch, CanonicalProfileOwner, DeformationAuthoringBatch,
    GeometryAuthoringBatch, LineageAuthoringBatch, MetadataAuthoringBatch, MetadataAuthoringEntry,
    NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId, ObservedResourceAuthoring,
    OwnerProvenanceAuthoring, Presence, ProfileAuthoringBatch, ProfileAuthoringFailure,
    ProfileAuthoringLimit, ProfileAuthoringSemanticError, ProfileOwner, ProfileOwnerCatalog,
    ProvenanceLocalId, ProvenanceNodeAuthoring, ProvenanceOperationAuthoring,
    ResourceIdentityLocalId, ResourceIdentityStability, SessionOpaqueReason,
    SourceIdentityAuthoring, SourceIdentityLocalId, SpatialAuthoringBatch,
    StableResourceIdentityFixture, ValidatedAppearanceBatch, ValidatedDeformationBatch,
    ValidatedNodeBatch, ValidatedProfileBatch, ValidatedSpatialBatch,
    classify_stable_resource_identity_fixture,
};
use super::{TestControl, TestControlError, TestReservation, trs, validate};

const RESOURCE_ID: ResourceIdentityLocalId = ResourceIdentityLocalId::new(0);
const SOURCE_ID: SourceIdentityLocalId = SourceIdentityLocalId::new(0);
const SOURCE_PROVENANCE: ProvenanceLocalId = ProvenanceLocalId::new(0);
const GENERATED_PROVENANCE: ProvenanceLocalId = ProvenanceLocalId::new(1);

struct FixtureVocabulary {
    resource: ResourceIdentity,
    format: FormatId,
    locator: SourceObjectLocator,
    display_name: SourceDisplayName,
    operation_kind: OperationKind,
    metadata_key: NamespacedName,
}

fn vocabulary() -> &'static FixtureVocabulary {
    static VOCABULARY: OnceLock<FixtureVocabulary> = OnceLock::new();
    VOCABULARY.get_or_init(|| FixtureVocabulary {
        resource: ResourceIdentity::new("fixtures/profile/model.glb")
            .expect("test resource identity must be valid"),
        format: FormatId::new("org.baozi.gltf").expect("test format id must be valid"),
        locator: SourceObjectLocator::indexed(SourceObjectKind::Document, 0),
        display_name: SourceDisplayName::new("profile fixture")
            .expect("test display name must be valid"),
        operation_kind: OperationKind::Generated,
        metadata_key: NamespacedName::new("gltf:generator_version")
            .expect("test metadata key must be valid"),
    })
}

fn resource_rows() -> [ObservedResourceAuthoring<'static>; 1] {
    let vocabulary = vocabulary();
    [ObservedResourceAuthoring::session_opaque(
        &vocabulary.resource,
        SessionOpaqueReason::CallerLabel,
    )]
}

fn source_row(resource: ResourceIdentityLocalId) -> SourceIdentityAuthoring<'static> {
    let vocabulary = vocabulary();
    SourceIdentityAuthoring::new(resource, &vocabulary.format, &vocabulary.locator)
        .with_display_name(&vocabulary.display_name)
        .with_content_digest(ContentDigest::sha256([7; 32]))
}

fn mandatory_owner_rows<'input>(
    scene: &'input [ProvenanceLocalId],
    synthetic_root: &'input [ProvenanceLocalId],
    node: &'input [ProvenanceLocalId],
) -> [OwnerProvenanceAuthoring<'input>; 3] {
    [
        OwnerProvenanceAuthoring::new(ProfileOwner::Scene, scene),
        OwnerProvenanceAuthoring::new(ProfileOwner::SyntheticRoot, synthetic_root),
        OwnerProvenanceAuthoring::new(ProfileOwner::Node(NodeLocalId::new(0)), node),
    ]
}

struct GeometryBuildControl;

impl TypedStorageBuildControl for GeometryBuildControl {
    type Error = Infallible;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        Ok(action())
    }

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        Ok(action())
    }
}

struct ValidatedDomains<'input> {
    spatial: ValidatedSpatialBatch<'input, TestReservation>,
    nodes: ValidatedNodeBatch<'input, TestReservation>,
    appearance: ValidatedAppearanceBatch<'input, TestReservation>,
    geometry: GeometryStorage,
    deformation: ValidatedDeformationBatch<'input, TestReservation>,
}

impl ValidatedDomains<'_> {
    fn owners(&self) -> ProfileOwnerCatalog<'_> {
        ProfileOwnerCatalog::from_validated(
            &self.spatial,
            &self.nodes,
            &self.appearance,
            &self.geometry,
            &self.deformation,
            [0, 0],
        )
        .expect("the validated fixture domains must form one owner catalog")
    }
}

fn validate_profile_batch_with_control<'input>(
    lineage: LineageAuthoringBatch<'input>,
    metadata: MetadataAuthoringBatch<'input>,
    owners: ProfileOwnerCatalog<'_>,
    limits: SceneValidationLimits,
    control: &mut TestControl,
) -> Result<ValidatedProfileBatch<'input, TestReservation>, ProfileAuthoringFailure<TestControlError>>
{
    super::super::plan::profile::validate_profile_batch_with_control(
        ProfileAuthoringBatch::new(lineage, metadata),
        owners,
        limits,
        control,
    )
}

fn validated_domains<'input>(
    roots: &'input [NodeLocalId],
    nodes: &'input [NodeAuthoringNode],
    control: &mut TestControl,
) -> ValidatedDomains<'input> {
    let limits = SceneValidationLimits::default();
    let node_input = NodeAuthoringBatch::new(Presence::Present(roots), nodes);
    let spatial = validate_spatial_batch_with_control(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        node_input,
        limits,
        control,
    )
    .expect("the fixture spatial domain must validate");
    let nodes = validate(Presence::Present(roots), nodes, limits, control)
        .expect("the fixture node domain must validate");
    let appearance = validate_appearance_batch_with_control(
        AppearanceAuthoringBatch::empty(),
        super::super::ResourceSnapshotAuthoringTable::empty(),
        limits,
        control,
    )
    .expect("the fixture appearance domain must validate");
    let geometry = GeometryConstruction::measure(GeometryAuthoringBatch::empty(), limits, control)
        .expect("the fixture geometry measurement must succeed")
        .build(nodes.canonical_index_by_local(), GeometryBuildControl)
        .expect("the fixture geometry storage must build")
        .0;
    let deformation = validate_deformation_batch_with_control(
        DeformationAuthoringBatch::empty(),
        &nodes,
        &geometry,
        limits,
        control,
    )
    .expect("the fixture deformation domain must validate");
    ValidatedDomains {
        spatial,
        nodes,
        appearance,
        geometry,
        deformation,
    }
}

fn validate_minimal_profile<'input>(
    lineage: LineageAuthoringBatch<'input>,
    metadata: MetadataAuthoringBatch<'input>,
    control: &mut TestControl,
) -> ValidatedProfileBatch<'input, TestReservation> {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut setup_control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut setup_control);

    validate_profile_batch_with_control(
        lineage,
        metadata,
        domains.owners(),
        SceneValidationLimits::default(),
        control,
    )
    .expect("the minimal profile fixture must validate")
}

#[test]
fn compiled_profile_facts_do_not_borrow_authored_storage() {
    let mut control = TestControl::default();
    let compiled = {
        let resources = Vec::from(resource_rows());
        let sources = vec![source_row(RESOURCE_ID)];
        let provenance = vec![ProvenanceNodeAuthoring::source(SOURCE_ID)];
        let scene_provenance = vec![SOURCE_PROVENANCE];
        let synthetic_root_provenance = vec![SOURCE_PROVENANCE];
        let node_provenance = vec![SOURCE_PROVENANCE];
        let owners = mandatory_owner_rows(
            &scene_provenance,
            &synthetic_root_provenance,
            &node_provenance,
        );
        let metadata = vec![MetadataAuthoringEntry::new(
            ProfileOwner::Node(NodeLocalId::new(0)),
            &vocabulary().metadata_key,
            ExtensionValueRef::F64(2.0),
        )];

        validate_minimal_profile(
            LineageAuthoringBatch::new(&resources, &sources, &provenance, &owners),
            MetadataAuthoringBatch::new(&metadata),
            &mut control,
        )
        .into_compiled_facts_for_test()
    };

    assert_eq!(compiled.0, [1, 1, 1, 3, 1]);
    assert_eq!(compiled.1, [1, 3, 1]);

    drop(compiled);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn compiled_profile_storage_drops_before_its_reservation() {
    let resources = resource_rows();
    let sources = [source_row(RESOURCE_ID)];
    let provenance = [ProvenanceNodeAuthoring::source(SOURCE_ID)];
    let scene_provenance = [SOURCE_PROVENANCE];
    let synthetic_root_provenance = [SOURCE_PROVENANCE];
    let node_provenance = [SOURCE_PROVENANCE];
    let owners = mandatory_owner_rows(
        &scene_provenance,
        &synthetic_root_provenance,
        &node_provenance,
    );
    let metadata = [MetadataAuthoringEntry::new(
        ProfileOwner::Node(NodeLocalId::new(0)),
        &vocabulary().metadata_key,
        ExtensionValueRef::F64(2.0),
    )];
    let stage = Rc::new(Cell::new(0));
    let mut control = TestControl {
        reservation_drop_stage: Some(Rc::clone(&stage)),
        ..TestControl::default()
    };
    let mut validated = validate_minimal_profile(
        LineageAuthoringBatch::new(&resources, &sources, &provenance, &owners),
        MetadataAuthoringBatch::new(&metadata),
        &mut control,
    );

    validated.install_storage_drop_probe(Rc::clone(&stage));
    drop(validated);

    assert_eq!(stage.get(), 2);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn stable_resource_identity_requires_fixture_authority_and_binds_exact_identity() {
    let fixture = StableResourceIdentityFixture::ProfileModelV1;
    let evidence = classify_stable_resource_identity_fixture(fixture);
    let observed = ObservedResourceAuthoring::stable(evidence);

    assert_eq!(
        observed.identity().as_str(),
        "fixtures/profile/stable-model.glb"
    );
    match observed.stability() {
        ResourceIdentityStability::Stable {
            owner,
            schema,
            version,
        } => {
            assert_eq!(owner.as_str(), "baozi-tests:profile-authority");
            assert_eq!(schema.as_str(), "baozi-tests:profile-resource");
            assert_eq!(version.get(), 1);
        }
        ResourceIdentityStability::SessionOpaque(reason) => {
            panic!("fixture authority unexpectedly became session-opaque: {reason:?}")
        }
    }

    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut control);
    let resources = [observed];
    let sources = [source_row(RESOURCE_ID)];
    let provenance = [ProvenanceNodeAuthoring::source(SOURCE_ID)];
    let scene_provenance = [SOURCE_PROVENANCE];
    let synthetic_root_provenance = [SOURCE_PROVENANCE];
    let node_provenance = [SOURCE_PROVENANCE];
    let owners = mandatory_owner_rows(
        &scene_provenance,
        &synthetic_root_provenance,
        &node_provenance,
    );

    let validated = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&resources, &sources, &provenance, &owners),
        MetadataAuthoringBatch::empty(),
        domains.owners(),
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("authority-backed stable identity must pass profile validation");
    assert!(matches!(
        validated.lineage().resources()[0].stability(),
        ResourceIdentityStability::Stable { .. }
    ));
}

#[test]
fn full_profile_preserves_identity_lineage_owners_and_metadata() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut control);
    let owners = domains.owners();

    let resources = resource_rows();
    let sources = [source_row(RESOURCE_ID)];
    let parents = [SOURCE_PROVENANCE];
    let provenance = [
        ProvenanceNodeAuthoring::source(SOURCE_ID),
        ProvenanceNodeAuthoring::operation(ProvenanceOperationAuthoring::new(
            &vocabulary().operation_kind,
            OptionsDigest::sha256([11; 32]),
            &parents,
            &[],
        )),
    ];
    let scene_provenance = [GENERATED_PROVENANCE];
    let synthetic_root_provenance = [GENERATED_PROVENANCE];
    let node_provenance = [SOURCE_PROVENANCE];
    let owner_rows = mandatory_owner_rows(
        &scene_provenance,
        &synthetic_root_provenance,
        &node_provenance,
    );
    let metadata = [MetadataAuthoringEntry::new(
        ProfileOwner::Node(NodeLocalId::new(0)),
        &vocabulary().metadata_key,
        ExtensionValueRef::F64(2.0),
    )];

    let validated = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&resources, &sources, &provenance, &owner_rows),
        MetadataAuthoringBatch::new(&metadata),
        owners,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("the complete retained profile must validate");

    assert_eq!(validated.resource_count(), 1);
    assert_eq!(validated.source_count(), 1);
    assert_eq!(validated.operation_count(), 1);
    assert_eq!(validated.provenance_node_count(), 2);
    assert_eq!(validated.parent_edge_count(), 1);
    assert_eq!(validated.owner_attachment_count(), 3);
    assert_eq!(validated.metadata_entry_count(), 1);
    assert_eq!(validated.entity_count(), 4);
    assert_eq!(validated.maximum_depth(), 2);
    assert_eq!(validated.provenance_depth(SOURCE_PROVENANCE), Some(1));
    assert_eq!(validated.provenance_depth(GENERATED_PROVENANCE), Some(2));

    let source = validated
        .source_identity(SOURCE_ID)
        .expect("the source identity must remain inspectable");
    assert_eq!(
        source.resource().identity().as_str(),
        "fixtures/profile/model.glb"
    );
    assert_eq!(
        source.resource().stability(),
        &ResourceIdentityStability::SessionOpaque(SessionOpaqueReason::CallerLabel)
    );
    assert_eq!(source.source().format().as_str(), "org.baozi.gltf");
    assert_eq!(
        source.source().content_digest(),
        Some(ContentDigest::sha256([7; 32]))
    );
    assert_eq!(validated.source_leaf(SOURCE_PROVENANCE), Some(SOURCE_ID));

    let operation = validated
        .operation(GENERATED_PROVENANCE)
        .expect("the generated operation must remain inspectable");
    assert_eq!(operation.kind(), &OperationKind::Generated);
    assert_eq!(operation.options_digest(), OptionsDigest::sha256([11; 32]));
    assert_eq!(operation.parents(), &[SOURCE_PROVENANCE]);
    assert_eq!(
        validated.owner_provenance(CanonicalProfileOwner::Scene),
        Some(scene_provenance.as_slice())
    );
    assert_eq!(
        validated.owner_provenance(CanonicalProfileOwner::SyntheticRoot),
        Some(synthetic_root_provenance.as_slice())
    );
    assert_eq!(
        validated.owner_provenance(CanonicalProfileOwner::Node(1)),
        Some(node_provenance.as_slice())
    );

    let metadata = validated
        .metadata_entry(0)
        .expect("the metadata entry must remain inspectable");
    assert_eq!(
        metadata.owner(),
        CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Node(1))
    );
    assert_eq!(metadata.key().as_str(), "gltf:generator_version");
    assert_eq!(metadata.value(), ExtensionValueRef::F64(2.0));

    drop(validated);
    drop(domains);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn duplicate_and_forward_operation_parents_are_rejected() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut control);
    let owners = domains.owners();
    let resources = resource_rows();
    let sources = [source_row(RESOURCE_ID)];
    let scene = [SOURCE_PROVENANCE];
    let synthetic_root = [SOURCE_PROVENANCE];
    let node = [SOURCE_PROVENANCE];
    let owner_rows = mandatory_owner_rows(&scene, &synthetic_root, &node);

    let duplicate_parents = [SOURCE_PROVENANCE, SOURCE_PROVENANCE];
    let duplicate_provenance = [
        ProvenanceNodeAuthoring::source(SOURCE_ID),
        ProvenanceNodeAuthoring::operation(ProvenanceOperationAuthoring::new(
            &vocabulary().operation_kind,
            OptionsDigest::sha256([0; 32]),
            &duplicate_parents,
            &[],
        )),
    ];
    let duplicate = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&resources, &sources, &duplicate_provenance, &owner_rows),
        MetadataAuthoringBatch::empty(),
        owners,
        SceneValidationLimits::default(),
        &mut control,
    );
    assert!(matches!(
        duplicate,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::DuplicateParent { node, parent }
        )) if node == GENERATED_PROVENANCE.index() && parent == SOURCE_PROVENANCE.index()
    ));

    let forward_parents = [GENERATED_PROVENANCE];
    let forward_provenance = [
        ProvenanceNodeAuthoring::source(SOURCE_ID),
        ProvenanceNodeAuthoring::operation(ProvenanceOperationAuthoring::new(
            &vocabulary().operation_kind,
            OptionsDigest::sha256([0; 32]),
            &forward_parents,
            &[],
        )),
    ];
    let forward = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&resources, &sources, &forward_provenance, &owner_rows),
        MetadataAuthoringBatch::empty(),
        owners,
        SceneValidationLimits::default(),
        &mut control,
    );
    assert!(matches!(
        forward,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::ParentNotBeforeChild { node, parent }
        )) if node == GENERATED_PROVENANCE.index() && parent == GENERATED_PROVENANCE.index()
    ));

    drop(domains);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn owner_provenance_attachments_must_be_strictly_increasing() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut control);
    let resources = resource_rows();
    let sources = [source_row(RESOURCE_ID)];
    let operation_parents = [SOURCE_PROVENANCE];
    let provenance = [
        ProvenanceNodeAuthoring::source(SOURCE_ID),
        ProvenanceNodeAuthoring::operation(ProvenanceOperationAuthoring::new(
            &vocabulary().operation_kind,
            OptionsDigest::sha256([0; 32]),
            &operation_parents,
            &[],
        )),
    ];
    let out_of_order = [GENERATED_PROVENANCE, SOURCE_PROVENANCE];
    let synthetic_root = [SOURCE_PROVENANCE];
    let node = [SOURCE_PROVENANCE];
    let owners = mandatory_owner_rows(&out_of_order, &synthetic_root, &node);

    let result = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&resources, &sources, &provenance, &owners),
        MetadataAuthoringBatch::empty(),
        domains.owners(),
        SceneValidationLimits::default(),
        &mut control,
    );

    assert!(matches!(
        result,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::OwnerProvenanceOrder {
                owner: CanonicalProfileOwner::Scene,
                previous,
                current,
            }
        )) if previous == GENERATED_PROVENANCE.index() && current == SOURCE_PROVENANCE.index()
    ));

    drop(domains);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn missing_synthetic_root_owner_is_rejected() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut control);
    let resources = resource_rows();
    let sources = [source_row(RESOURCE_ID)];
    let provenance = [ProvenanceNodeAuthoring::source(SOURCE_ID)];
    let attachment = [SOURCE_PROVENANCE];
    let owner_rows = [
        OwnerProvenanceAuthoring::new(ProfileOwner::Scene, &attachment),
        OwnerProvenanceAuthoring::new(ProfileOwner::Node(NodeLocalId::new(0)), &attachment),
    ];

    let result = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&resources, &sources, &provenance, &owner_rows),
        MetadataAuthoringBatch::empty(),
        domains.owners(),
        SceneValidationLimits::default(),
        &mut control,
    );
    assert!(matches!(
        result,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::MissingOwnerProvenance {
                owner: CanonicalProfileOwner::SyntheticRoot
            }
        ))
    ));

    drop(domains);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn foreign_resource_source_and_provenance_references_are_rejected() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut control);
    let owners = domains.owners();
    let resources = resource_rows();
    let attachment = [SOURCE_PROVENANCE];
    let owner_rows = mandatory_owner_rows(&attachment, &attachment, &attachment);

    let foreign_resource_sources = [source_row(ResourceIdentityLocalId::new(1))];
    let source_provenance = [ProvenanceNodeAuthoring::source(SOURCE_ID)];
    let foreign_resource = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(
            &resources,
            &foreign_resource_sources,
            &source_provenance,
            &owner_rows,
        ),
        MetadataAuthoringBatch::empty(),
        owners,
        SceneValidationLimits::default(),
        &mut control,
    );
    assert!(matches!(
        foreign_resource,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::ResourceOutOfRange {
                source_index: 0,
                resource: 1,
                resource_count: 1
            }
        ))
    ));

    let sources = [source_row(RESOURCE_ID)];
    let foreign_source_provenance = [ProvenanceNodeAuthoring::source(SourceIdentityLocalId::new(
        1,
    ))];
    let foreign_source = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(
            &resources,
            &sources,
            &foreign_source_provenance,
            &owner_rows,
        ),
        MetadataAuthoringBatch::empty(),
        owners,
        SceneValidationLimits::default(),
        &mut control,
    );
    assert!(matches!(
        foreign_source,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::SourceIdentityOutOfRange {
                node: 0,
                source_index: 1,
                source_count: 1
            }
        ))
    ));

    let foreign_attachment = [ProvenanceLocalId::new(1)];
    let foreign_owner_rows = mandatory_owner_rows(&foreign_attachment, &attachment, &attachment);
    let foreign_provenance = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(
            &resources,
            &sources,
            &source_provenance,
            &foreign_owner_rows,
        ),
        MetadataAuthoringBatch::empty(),
        owners,
        SceneValidationLimits::default(),
        &mut control,
    );
    assert!(matches!(
        foreign_provenance,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::ProvenanceOutOfRange {
                provenance: 1,
                provenance_count: 1,
                ..
            }
        ))
    ));

    drop(domains);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn duplicate_metadata_keys_and_non_finite_values_are_rejected() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut control);
    let owners = domains.owners();
    let resources = resource_rows();
    let sources = [source_row(RESOURCE_ID)];
    let provenance = [ProvenanceNodeAuthoring::source(SOURCE_ID)];
    let attachment = [SOURCE_PROVENANCE];
    let owner_rows = mandatory_owner_rows(&attachment, &attachment, &attachment);
    let duplicate_metadata = [
        MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &vocabulary().metadata_key,
            ExtensionValueRef::U64(1),
        ),
        MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &vocabulary().metadata_key,
            ExtensionValueRef::U64(2),
        ),
    ];

    let duplicate = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&resources, &sources, &provenance, &owner_rows),
        MetadataAuthoringBatch::new(&duplicate_metadata),
        owners,
        SceneValidationLimits::default(),
        &mut control,
    );
    assert!(matches!(
        duplicate,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::DuplicateMetadataKey { .. }
        ))
    ));

    let non_finite_metadata = [MetadataAuthoringEntry::new(
        ProfileOwner::Scene,
        &vocabulary().metadata_key,
        ExtensionValueRef::F64(f64::NAN),
    )];
    let non_finite = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&resources, &sources, &provenance, &owner_rows),
        MetadataAuthoringBatch::new(&non_finite_metadata),
        owners,
        SceneValidationLimits::default(),
        &mut control,
    );
    assert!(matches!(
        non_finite,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::MetadataNonFinite { entry: 0 }
        ))
    ));

    let baseline = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&resources, &sources, &provenance, &owner_rows),
        MetadataAuthoringBatch::empty(),
        owners,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("the profile without metadata must validate");
    let baseline_cells = baseline.payload_cell_count();
    let baseline_work = baseline.validation_work();
    drop(baseline);
    let vector_key = NamespacedName::new("gltf:vectors").expect("metadata key must be canonical");
    let vectors = [Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 5.0, 6.0)];
    let dense_metadata = [MetadataAuthoringEntry::new(
        ProfileOwner::Scene,
        &vector_key,
        ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec3(&vectors)),
    )];
    let dense = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&resources, &sources, &provenance, &owner_rows),
        MetadataAuthoringBatch::new(&dense_metadata),
        owners,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("finite dense vector metadata must validate");
    assert_eq!(
        dense.payload_cell_count() - baseline_cells,
        u64::try_from(vector_key.as_str().len()).expect("key length must fit") + 6,
        "dense vector cells must count every scalar component"
    );
    assert_eq!(
        dense.validation_work() - baseline_work,
        75,
        "16 owner-table traversals, 24 key visits, 24 value-byte visits, six scalar checks and five metadata actions"
    );
    drop(dense);

    drop(domains);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn metadata_owner_buckets_are_linear_and_owner_local_keys_must_be_ordered() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut control);
    let owners = domains.owners();
    let resources = resource_rows();
    let sources = [source_row(RESOURCE_ID)];
    let provenance = [ProvenanceNodeAuthoring::source(SOURCE_ID)];
    let attachment = [SOURCE_PROVENANCE];
    let owner_rows = mandatory_owner_rows(&attachment, &attachment, &attachment);
    let first_key = NamespacedName::new("gltf:first").expect("metadata key must be canonical");
    let second_key = NamespacedName::new("gltf:second").expect("metadata key must be canonical");
    let interleaved = [
        MetadataAuthoringEntry::new(ProfileOwner::Scene, &first_key, ExtensionValueRef::U64(1)),
        MetadataAuthoringEntry::new(
            ProfileOwner::Node(NodeLocalId::new(0)),
            &first_key,
            ExtensionValueRef::U64(2),
        ),
        MetadataAuthoringEntry::new(ProfileOwner::Scene, &second_key, ExtensionValueRef::U64(3)),
        MetadataAuthoringEntry::new(
            ProfileOwner::Node(NodeLocalId::new(0)),
            &second_key,
            ExtensionValueRef::U64(4),
        ),
    ];
    let lineage = LineageAuthoringBatch::new(&resources, &sources, &provenance, &owner_rows);
    let validated = validate_profile_batch_with_control(
        lineage,
        MetadataAuthoringBatch::new(&interleaved),
        owners,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("interleaved owners with ordered local keys must validate");
    let canonical = (0..4)
        .map(|index| {
            let entry = validated
                .metadata_entry(index)
                .expect("canonical metadata row must exist");
            (entry.owner(), entry.key().as_str())
        })
        .collect::<Vec<_>>();
    assert_eq!(
        canonical,
        [
            (
                CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene),
                "gltf:first"
            ),
            (
                CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene),
                "gltf:second"
            ),
            (
                CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Node(1)),
                "gltf:first"
            ),
            (
                CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Node(1)),
                "gltf:second"
            ),
        ]
    );
    drop(validated);

    let reversed = [
        MetadataAuthoringEntry::new(ProfileOwner::Scene, &second_key, ExtensionValueRef::U64(1)),
        MetadataAuthoringEntry::new(ProfileOwner::Scene, &first_key, ExtensionValueRef::U64(2)),
    ];
    let rejected = validate_profile_batch_with_control(
        lineage,
        MetadataAuthoringBatch::new(&reversed),
        owners,
        SceneValidationLimits::default(),
        &mut control,
    );
    assert!(matches!(
        rejected,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::MetadataKeyOrder {
                previous: 0,
                entry: 1,
                owner: CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene),
            }
        ))
    ));

    drop(domains);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn source_metadata_has_independent_ordered_buckets_and_checked_bounds() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut control);
    let resources = resource_rows();
    let sources = [source_row(RESOURCE_ID)];
    let provenance = [ProvenanceNodeAuthoring::source(SOURCE_ID)];
    let attachment = [SOURCE_PROVENANCE];
    let owner_rows = mandatory_owner_rows(&attachment, &attachment, &attachment);
    let lineage = LineageAuthoringBatch::new(&resources, &sources, &provenance, &owner_rows);
    let a = NamespacedName::new("test:a").unwrap();
    let z = NamespacedName::new("test:z").unwrap();
    let entries = [
        MetadataAuthoringEntry::for_source(SOURCE_ID, &a, ExtensionValueRef::U64(1)),
        MetadataAuthoringEntry::new(ProfileOwner::Scene, &a, ExtensionValueRef::U64(2)),
        MetadataAuthoringEntry::for_source(SOURCE_ID, &z, ExtensionValueRef::U64(3)),
        MetadataAuthoringEntry::new(ProfileOwner::Scene, &z, ExtensionValueRef::U64(4)),
    ];
    let batch = MetadataAuthoringBatch::new(&entries);
    let mut profile_control = TestControl::default();
    let validated = validate_profile_batch_with_control(
        lineage,
        batch,
        domains.owners(),
        SceneValidationLimits::default(),
        &mut profile_control,
    )
    .unwrap();
    let canonical: Vec<_> = (0..4)
        .map(|i| {
            let entry = validated.metadata_entry(i).unwrap();
            (entry.owner(), entry.key().as_str())
        })
        .collect();
    assert_eq!(
        canonical,
        [
            (
                CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene),
                "test:a"
            ),
            (
                CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene),
                "test:z"
            ),
            (CanonicalMetadataOwner::SourceObject(0), "test:a"),
            (CanonicalMetadataOwner::SourceObject(0), "test:z"),
        ]
    );
    assert_eq!(
        validated.owner_count(),
        3,
        "source metadata does not create provenance owners"
    );
    let exact_work = validated.validation_work();
    let exact_scratch = profile_control.peak_bytes();
    drop(validated);
    let exact = validate_profile_batch_with_control(
        lineage,
        batch,
        domains.owners(),
        SceneValidationLimits::default().with_max_scratch_bytes(exact_scratch),
        &mut profile_control,
    )
    .unwrap();
    drop(exact);
    assert!(matches!(validate_profile_batch_with_control(
        lineage, batch, domains.owners(),
        SceneValidationLimits::default().with_max_scratch_bytes(exact_scratch - 1),
        &mut profile_control,
    ), Err(ProfileAuthoringFailure::Semantic(ProfileAuthoringSemanticError::LimitExceeded {
        limit: ProfileAuthoringLimit::ScratchBytes, actual, maximum,
    })) if actual == exact_scratch && maximum == exact_scratch - 1));
    let exact = validate_profile_batch_with_control(
        lineage,
        batch,
        domains.owners(),
        SceneValidationLimits::default().with_max_work(exact_work),
        &mut control,
    )
    .unwrap();
    drop(exact);
    assert!(matches!(
        validate_profile_batch_with_control(
            lineage,
            batch,
            domains.owners(),
            SceneValidationLimits::default().with_max_work(exact_work - 1),
            &mut control
        ),
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::LimitExceeded {
                limit: ProfileAuthoringLimit::Work,
                ..
            }
        ))
    ));

    for (entries, expected) in [
        ([entries[0], entries[0]], "duplicate"),
        ([entries[2], entries[0]], "order"),
        (
            [
                entries[0],
                MetadataAuthoringEntry::for_source(
                    SourceIdentityLocalId::new(1),
                    &a,
                    ExtensionValueRef::Bool(true),
                ),
            ],
            "bounds",
        ),
    ] {
        let rejected = validate_profile_batch_with_control(
            lineage,
            MetadataAuthoringBatch::new(&entries),
            domains.owners(),
            SceneValidationLimits::default(),
            &mut control,
        );
        match (expected, rejected) {
            (
                "duplicate",
                Err(ProfileAuthoringFailure::Semantic(
                    ProfileAuthoringSemanticError::DuplicateMetadataKey {
                        first: 0,
                        duplicate: 1,
                    },
                )),
            ) => {}
            (
                "order",
                Err(ProfileAuthoringFailure::Semantic(
                    ProfileAuthoringSemanticError::MetadataKeyOrder {
                        owner: CanonicalMetadataOwner::SourceObject(0),
                        ..
                    },
                )),
            ) => {}
            (
                "bounds",
                Err(ProfileAuthoringFailure::Semantic(
                    ProfileAuthoringSemanticError::MetadataSourceOutOfRange {
                        entry: 1,
                        source_index: 1,
                        source_count: 1,
                    },
                )),
            ) => {}
            _ => panic!("unexpected source metadata rejection for {expected}"),
        }
    }
    drop(domains);
    assert_eq!(control.live.get(), 0);
    assert_eq!(profile_control.live.get(), 0);
}

#[test]
fn exact_canonical_limit_succeeds_and_one_over_is_rejected() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut control);
    let owners = domains.owners();
    let resources = resource_rows();
    let sources = [source_row(RESOURCE_ID)];
    let provenance = [ProvenanceNodeAuthoring::source(SOURCE_ID)];
    let attachment = [SOURCE_PROVENANCE];
    let owner_rows = mandatory_owner_rows(&attachment, &attachment, &attachment);
    let metadata = [MetadataAuthoringEntry::new(
        ProfileOwner::Scene,
        &vocabulary().metadata_key,
        ExtensionValueRef::String("2.0"),
    )];
    let lineage = LineageAuthoringBatch::new(&resources, &sources, &provenance, &owner_rows);
    let metadata = MetadataAuthoringBatch::new(&metadata);
    let nonce_count_before = issued_profile_segment_nonce_count_for_test();

    let baseline = validate_profile_batch_with_control(
        lineage,
        metadata,
        owners,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("the baseline profile must validate");
    let exact_bytes = baseline.canonical_bytes();
    drop(baseline);

    let exact = validate_profile_batch_with_control(
        lineage,
        metadata,
        owners,
        SceneValidationLimits::default().with_max_canonical_bytes(exact_bytes),
        &mut control,
    )
    .expect("the exact canonical-byte limit must be inclusive");
    assert_eq!(exact.canonical_bytes(), exact_bytes);
    drop(exact);

    let one_over = validate_profile_batch_with_control(
        lineage,
        metadata,
        owners,
        SceneValidationLimits::default().with_max_canonical_bytes(exact_bytes - 1),
        &mut control,
    );
    assert!(matches!(
        one_over,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::LimitExceeded {
                limit: ProfileAuthoringLimit::CanonicalBytes,
                actual,
                maximum,
            }
        )) if actual == exact_bytes && maximum == exact_bytes - 1
    ));
    assert_eq!(
        issued_profile_segment_nonce_count_for_test(),
        nonce_count_before,
        "authoring preflight and exact-budget rejection must not issue a segment nonce",
    );

    drop(domains);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn provenance_uses_entity_and_lineage_limits_independently_of_scene_hierarchy() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut domain_control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut domain_control);
    let resources = resource_rows();
    let sources = [source_row(RESOURCE_ID)];
    let kind = OperationKind::Generated;
    let parents = [SOURCE_PROVENANCE];
    let provenance = [
        ProvenanceNodeAuthoring::source(SOURCE_ID),
        ProvenanceNodeAuthoring::operation(ProvenanceOperationAuthoring::new(
            &kind,
            OptionsDigest::sha256([9; 32]),
            &parents,
            &[],
        )),
    ];
    let attachment = [GENERATED_PROVENANCE];
    let owner_rows = mandatory_owner_rows(&attachment, &attachment, &attachment);
    let lineage = LineageAuthoringBatch::new(&resources, &sources, &provenance, &owner_rows);
    let mut control = TestControl::default();

    let validated = validate_profile_batch_with_control(
        lineage,
        MetadataAuthoringBatch::empty(),
        domains.owners(),
        SceneValidationLimits::default()
            .with_max_nodes(0)
            .with_max_depth(0)
            .with_max_provenance_depth(2),
        &mut control,
    )
    .expect("profile declarations do not consume the Scene hierarchy node limit");
    drop(validated);
    assert_eq!(control.live.get(), 0);

    let rejected = validate_profile_batch_with_control(
        lineage,
        MetadataAuthoringBatch::empty(),
        domains.owners(),
        SceneValidationLimits::default().with_max_entities(0),
        &mut control,
    );
    assert!(matches!(
        rejected,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::LimitExceeded {
                limit: ProfileAuthoringLimit::Entities,
                actual: 2,
                maximum: 0,
            }
        ))
    ));
    assert_eq!(control.live.get(), 0);

    let too_deep = validate_profile_batch_with_control(
        lineage,
        MetadataAuthoringBatch::empty(),
        domains.owners(),
        SceneValidationLimits::default().with_max_provenance_depth(1),
        &mut control,
    );
    assert!(matches!(
        too_deep,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::LimitExceeded {
                limit: ProfileAuthoringLimit::Depth,
                actual: 2,
                maximum: 1,
            }
        ))
    ));
    assert_eq!(control.live.get(), 0);
}

#[test]
fn profile_work_budget_is_preflighted_and_exact() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut domain_control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut domain_control);
    let owners = domains.owners();
    let resources = resource_rows();
    let sources = [source_row(RESOURCE_ID)];
    let provenance = [ProvenanceNodeAuthoring::source(SOURCE_ID)];
    let attachment = [SOURCE_PROVENANCE];
    let owner_rows = mandatory_owner_rows(&attachment, &attachment, &attachment);
    let lineage = LineageAuthoringBatch::new(&resources, &sources, &provenance, &owner_rows);

    let mut baseline_control = TestControl::default();
    let mut baseline = None;
    let allocation = allocation_counter::measure(|| {
        baseline = Some(
            validate_profile_batch_with_control(
                lineage,
                MetadataAuthoringBatch::empty(),
                owners,
                SceneValidationLimits::default(),
                &mut baseline_control,
            )
            .expect("the baseline profile must validate"),
        );
    });
    let baseline = baseline.unwrap();
    assert_eq!(
        allocation.count_total, 2,
        "empty metadata needs only provenance depths and owner plans"
    );
    assert_eq!(allocation.bytes_total, baseline.scratch_bytes());
    assert_eq!(allocation.bytes_max, allocation.bytes_total);
    assert_eq!(allocation.count_current, 2);
    assert_eq!(
        u64::try_from(allocation.bytes_current).unwrap(),
        baseline.scratch_bytes()
    );
    let exact_scratch = baseline_control.peak_bytes();
    let exact_work = baseline.validation_work();
    assert_eq!(baseline.metadata_entry_count(), 0);
    assert!(baseline.metadata_entry(0).is_none());
    assert_eq!(baseline.source_leaf(SOURCE_PROVENANCE), Some(SOURCE_ID));
    assert_eq!(baseline.provenance_depth(SOURCE_PROVENANCE), Some(1));
    let source = baseline.source_identity(SOURCE_ID).unwrap();
    assert_eq!(source.resource().identity(), &vocabulary().resource);
    assert_eq!(source.source().format(), &vocabulary().format);
    assert_eq!(source.source().locator(), &vocabulary().locator);
    assert_eq!(
        source.source().content_digest(),
        Some(ContentDigest::sha256([7; 32]))
    );
    for owner in [
        CanonicalProfileOwner::Scene,
        CanonicalProfileOwner::SyntheticRoot,
        CanonicalProfileOwner::Node(1),
    ] {
        assert_eq!(
            baseline.owner_provenance(owner),
            Some(attachment.as_slice())
        );
    }
    assert_eq!(baseline.payload_cell_count(), 71);
    assert_eq!(
        exact_work, 22,
        "three owner initializations, ten lineage actions and nine attachment actions"
    );
    assert_eq!(baseline_control.work, exact_work);
    assert_eq!(baseline_control.polls, 2);
    drop(baseline);

    let mut exact_control = TestControl::default();
    let exact = validate_profile_batch_with_control(
        lineage,
        MetadataAuthoringBatch::empty(),
        owners,
        SceneValidationLimits::default()
            .with_max_work(exact_work)
            .with_max_scratch_bytes(exact_scratch),
        &mut exact_control,
    )
    .expect("the exact profile work limit must be inclusive");
    assert_eq!(exact.validation_work(), exact_work);
    drop(exact);

    let mut one_short_control = TestControl::default();
    let one_short = validate_profile_batch_with_control(
        lineage,
        MetadataAuthoringBatch::empty(),
        owners,
        SceneValidationLimits::default().with_max_work(exact_work - 1),
        &mut one_short_control,
    );
    assert!(matches!(
        one_short,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::LimitExceeded {
                limit: ProfileAuthoringLimit::Work,
                actual,
                maximum,
            }
        )) if actual == exact_work && maximum == exact_work - 1
    ));
    assert_eq!(one_short_control.work, exact_work - 1);
    assert_eq!(one_short_control.polls, 1);

    let mut zero_control = TestControl::default();
    let zero = validate_profile_batch_with_control(
        lineage,
        MetadataAuthoringBatch::empty(),
        owners,
        SceneValidationLimits::default().with_max_work(0),
        &mut zero_control,
    );
    assert!(matches!(
        zero,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::LimitExceeded {
                limit: ProfileAuthoringLimit::Work,
                maximum: 0,
                ..
            }
        ))
    ));
    assert_eq!(zero_control.reserves, 0);
    assert_eq!(zero_control.work, 0);

    let mut entry_control = TestControl {
        cancel_on_poll: Some(1),
        ..TestControl::default()
    };
    assert!(matches!(
        validate_profile_batch_with_control(
            lineage,
            MetadataAuthoringBatch::empty(),
            owners,
            SceneValidationLimits::default(),
            &mut entry_control,
        ),
        Err(ProfileAuthoringFailure::Control(
            TestControlError::Cancelled
        ))
    ));
    assert_eq!(entry_control.work, 0);
    assert_eq!(entry_control.reserves, 0);

    let mut final_control = TestControl {
        cancel_on_poll: Some(2),
        ..TestControl::default()
    };
    assert!(matches!(
        validate_profile_batch_with_control(
            lineage,
            MetadataAuthoringBatch::empty(),
            owners,
            SceneValidationLimits::default(),
            &mut final_control,
        ),
        Err(ProfileAuthoringFailure::Control(
            TestControlError::Cancelled
        ))
    ));
    assert_eq!(final_control.work, 22);
    assert_eq!(final_control.polls, 2);

    drop(domains);
    assert_eq!(domain_control.live.get(), 0);
    assert_eq!(baseline_control.live.get(), 0);
    assert_eq!(exact_control.live.get(), 0);
    assert_eq!(one_short_control.live.get(), 0);
    assert_eq!(zero_control.live.get(), 0);
    assert_eq!(entry_control.live.get(), 0);
    assert_eq!(final_control.live.get(), 0);
}

#[test]
fn payload_cardinality_denial_preserves_only_prior_actions() {
    let mut domain_control = TestControl::default();
    let domains = validated_domains(&[], &[], &mut domain_control);
    assert_eq!(domains.owners().owner_count(), 2);
    let identity = ResourceIdentity::new("r").expect("one-byte resource identity must be valid");
    let resource =
        ObservedResourceAuthoring::session_opaque(&identity, SessionOpaqueReason::CallerLabel);
    let resources = [resource; 4];
    let lineage = LineageAuthoringBatch::new(&resources, &[], &[], &[]);

    let mut local_control = TestControl::default();
    let local_denial = validate_profile_batch_with_control(
        lineage,
        MetadataAuthoringBatch::empty(),
        domains.owners(),
        SceneValidationLimits::default().with_max_work(9),
        &mut local_control,
    );
    assert!(matches!(
        local_denial,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::LimitExceeded {
                limit: ProfileAuthoringLimit::Work,
                actual: 10,
                maximum: 9,
            }
        ))
    ));
    assert_eq!(local_control.work, 9);
    assert_eq!(local_control.last_work(), Some(SceneValidationWork::Entity));

    let mut outer_control = TestControl {
        reject_work_after: Some(5),
        ..TestControl::default()
    };
    let outer_denial = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&resources[..2], &[], &[], &[]),
        MetadataAuthoringBatch::empty(),
        domains.owners(),
        SceneValidationLimits::default().with_max_payload_cells(3),
        &mut outer_control,
    );
    assert!(matches!(
        outer_denial,
        Err(ProfileAuthoringFailure::Control(
            TestControlError::WorkRejected
        ))
    ));
    assert_eq!(outer_control.work, 5);
    assert_eq!(outer_control.last_work(), Some(SceneValidationWork::Entity));
    assert_eq!(local_control.polls, 1);
    assert_eq!(outer_control.polls, 1);
    assert_eq!(local_control.live.get(), 0);
    assert_eq!(outer_control.live.get(), 0);
    drop(domains);
    assert_eq!(domain_control.live.get(), 0);
}

#[test]
fn payload_cardinality_semantic_error_completes_before_the_due_poll() {
    let mut domain_control = TestControl::default();
    let domains = validated_domains(&[], &[], &mut domain_control);
    assert_eq!(domains.owners().owner_count(), 2);
    let identity = ResourceIdentity::new("r").expect("one-byte resource identity must be valid");
    let resources =
        [ObservedResourceAuthoring::session_opaque(&identity, SessionOpaqueReason::CallerLabel);
            127];
    let lineage = LineageAuthoringBatch::new(&resources, &[], &[], &[]);
    // Two owner initializations plus 127 Entity/Cardinality pairs end at literal action 256.
    // Each resource contributes three logical cells; the first 126 reach the exact limit 378.
    let limits = SceneValidationLimits::default().with_max_payload_cells(378);
    let mut semantic_control = TestControl::default();
    let semantic_error = validate_profile_batch_with_control(
        lineage,
        MetadataAuthoringBatch::empty(),
        domains.owners(),
        limits,
        &mut semantic_control,
    );
    assert!(matches!(
        semantic_error,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::LimitExceeded {
                limit: ProfileAuthoringLimit::PayloadCells,
                actual: 379,
                maximum: 378,
            }
        ))
    ));
    assert_eq!(semantic_control.work, 256);
    assert_eq!(semantic_control.polls, 2);
    assert_eq!(
        semantic_control.last_work(),
        Some(SceneValidationWork::PayloadCardinality)
    );

    let mut cancelled_control = TestControl {
        cancel_on_poll: Some(2),
        ..TestControl::default()
    };
    let cancelled = validate_profile_batch_with_control(
        lineage,
        MetadataAuthoringBatch::empty(),
        domains.owners(),
        limits,
        &mut cancelled_control,
    );
    assert!(matches!(
        cancelled,
        Err(ProfileAuthoringFailure::Control(
            TestControlError::Cancelled
        ))
    ));
    assert_eq!(cancelled_control.work, 256);
    assert_eq!(cancelled_control.polls, 2);
    assert_eq!(
        cancelled_control.last_work(),
        Some(SceneValidationWork::PayloadCardinality)
    );
    assert_eq!(semantic_control.live.get(), 0);
    assert_eq!(cancelled_control.live.get(), 0);
    drop(domains);
    assert_eq!(domain_control.live.get(), 0);
}

#[test]
fn source_references_precede_their_payload_cardinality() {
    let mut domain_control = TestControl::default();
    let domains = validated_domains(&[], &[], &mut domain_control);
    let resources = resource_rows();
    let foreign_sources = [source_row(ResourceIdentityLocalId::new(1))];
    let mut resource_control = TestControl::default();
    let foreign_resource = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&resources, &foreign_sources, &[], &[]),
        MetadataAuthoringBatch::empty(),
        domains.owners(),
        SceneValidationLimits::default().with_max_payload_cells(28),
        &mut resource_control,
    );
    assert!(matches!(
        foreign_resource,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::ResourceOutOfRange {
                source_index: 0,
                resource: 1,
                resource_count: 1,
            }
        ))
    ));
    assert_eq!(resource_control.work, 7);
    assert_eq!(
        resource_control.last_work(),
        Some(SceneValidationWork::Reference)
    );

    let sources = [source_row(RESOURCE_ID)];
    let provenance = [ProvenanceNodeAuthoring::source(SourceIdentityLocalId::new(
        1,
    ))];
    let mut source_control = TestControl::default();
    let foreign_source = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&resources, &sources, &provenance, &[]),
        MetadataAuthoringBatch::empty(),
        domains.owners(),
        SceneValidationLimits::default().with_max_payload_cells(70),
        &mut source_control,
    );
    assert!(matches!(
        foreign_source,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::SourceIdentityOutOfRange {
                node: 0,
                source_index: 1,
                source_count: 1,
            }
        ))
    ));
    assert_eq!(source_control.work, 11);
    assert_eq!(
        source_control.last_work(),
        Some(SceneValidationWork::Reference)
    );
    assert_eq!(resource_control.live.get(), 0);
    assert_eq!(source_control.live.get(), 0);
    drop(domains);
    assert_eq!(domain_control.live.get(), 0);
}

#[test]
fn owner_plan_initialization_is_cancellable_midstream() {
    const OWNER_COUNT: u32 = 300;

    let roots = (0..OWNER_COUNT).map(NodeLocalId::new).collect::<Vec<_>>();
    let nodes = (0..OWNER_COUNT)
        .map(|_| trs(Presence::Absent))
        .collect::<Vec<_>>();
    let mut domain_control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut domain_control);
    let owners = domains.owners();
    let mut profile_control = TestControl {
        cancel_on_poll: Some(2),
        ..TestControl::default()
    };
    let cancelled = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&[], &[], &[], &[]),
        MetadataAuthoringBatch::empty(),
        owners,
        SceneValidationLimits::default(),
        &mut profile_control,
    );
    assert!(matches!(
        cancelled,
        Err(ProfileAuthoringFailure::Control(
            TestControlError::Cancelled
        ))
    ));
    assert_eq!(profile_control.polls, 2);
    assert_eq!(profile_control.work, 256);
    assert_eq!(profile_control.live.get(), 0);

    drop(domains);
    assert_eq!(domain_control.live.get(), 0);
}

#[test]
fn missing_owner_scan_meters_and_polls_a_long_matched_prefix() {
    const NODE_COUNT: u32 = 300;

    let roots = (0..NODE_COUNT).map(NodeLocalId::new).collect::<Vec<_>>();
    let nodes = (0..NODE_COUNT)
        .map(|_| trs(Presence::Absent))
        .collect::<Vec<_>>();
    let mut domain_control = TestControl::default();
    let domains = validated_domains(&roots, &nodes, &mut domain_control);
    let owners = domains.owners();
    let last_owner = owners
        .owner_at(owners.owner_count() - 1)
        .expect("the nonempty owner catalog must have a final row");
    let resources = resource_rows();
    let sources = [source_row(RESOURCE_ID)];
    let provenance = [ProvenanceNodeAuthoring::source(SOURCE_ID)];
    let attachment = [SOURCE_PROVENANCE];
    let owner_rows = std::iter::once(ProfileOwner::Scene)
        .chain(std::iter::once(ProfileOwner::SyntheticRoot))
        .chain((0..NODE_COUNT).map(|index| ProfileOwner::Node(NodeLocalId::new(index))))
        .map(|owner| OwnerProvenanceAuthoring::new(owner, &attachment))
        .collect::<Vec<_>>();

    let mut first_missing_control = TestControl::default();
    let first_missing = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(&resources, &sources, &provenance, &owner_rows[1..]),
        MetadataAuthoringBatch::empty(),
        owners,
        SceneValidationLimits::default(),
        &mut first_missing_control,
    );
    assert!(matches!(
        first_missing,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::MissingOwnerProvenance {
                owner: CanonicalProfileOwner::Scene,
            }
        ))
    ));

    let mut last_missing_control = TestControl::default();
    let last_missing = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(
            &resources,
            &sources,
            &provenance,
            &owner_rows[..owner_rows.len() - 1],
        ),
        MetadataAuthoringBatch::empty(),
        owners,
        SceneValidationLimits::default(),
        &mut last_missing_control,
    );
    assert!(matches!(
        last_missing,
        Err(ProfileAuthoringFailure::Semantic(
            ProfileAuthoringSemanticError::MissingOwnerProvenance {
                owner,
            }
        )) if owner == last_owner
    ));
    assert_eq!(
        last_missing_control.work - first_missing_control.work,
        u64::from(NODE_COUNT) + 1,
        "every matched owner before the missing tail row must consume traversal work",
    );
    assert!(last_missing_control.polls > first_missing_control.polls);

    let mut cancelled_control = TestControl {
        cancel_on_poll: Some(last_missing_control.polls),
        ..TestControl::default()
    };
    let cancelled = validate_profile_batch_with_control(
        LineageAuthoringBatch::new(
            &resources,
            &sources,
            &provenance,
            &owner_rows[..owner_rows.len() - 1],
        ),
        MetadataAuthoringBatch::empty(),
        owners,
        SceneValidationLimits::default(),
        &mut cancelled_control,
    );
    assert!(matches!(
        cancelled,
        Err(ProfileAuthoringFailure::Control(
            TestControlError::Cancelled
        ))
    ));
    assert!(cancelled_control.work >= first_missing_control.work);
    assert!(cancelled_control.work <= last_missing_control.work);
    assert_eq!(cancelled_control.polls, last_missing_control.polls);

    drop(domains);
    assert_eq!(domain_control.live.get(), 0);
    assert_eq!(first_missing_control.live.get(), 0);
    assert_eq!(last_missing_control.live.get(), 0);
    assert_eq!(cancelled_control.live.get(), 0);
}
