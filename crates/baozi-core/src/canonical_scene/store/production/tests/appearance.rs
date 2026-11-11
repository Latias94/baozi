//! Source-bound measurement, actual writers, and destination appearance relations.

use std::num::{NonZeroU32, NonZeroU64};
use std::panic::{AssertUnwindSafe, catch_unwind};

use baozi_operation::__retained_store_integration::authority::{
    RetainedStoreOperation, RetainedStoreSharePlan, RetainedStoreStartPlan,
    RetainedStoreWriterPlan, StoreInvocationRoot, StoreOutputExecution, StoreOutputPolicy,
};
use baozi_operation::{
    DimensionPolicy, LedgerLimits, OperationControl, PhysicalStorageAccount,
    PhysicalStorageAccountFactory, PhysicalStorageAccountFactoryLimits,
    PhysicalStorageAccountLimits, RetainedStoreBatchLimits, RetainedStoreFailureTerminalWorkPlan,
    StoreDimensionSemanticId, StoreFallbackEnvelope, StoreKeyDomain, StoreLedgerPlan,
    StorePhaseSemanticId, StoreSemanticCatalogId,
};

use crate::SCENE_VALIDATION_POLL_INTERVAL;
use crate::appearance::{
    AlphaMode, AppearanceBuildError, ClearcoatFactors, ColorInterpretation, EmissionFactors,
    LegacyMaterialFactors, MaterialFactorField, MaterialFactorGroup, MaterialFactors,
    MaterialSemantics, PbrMetallicRoughnessFactors, PbrSpecularGlossinessFactors, ShadingModel,
    SheenFactors, TextureBindingSemantics, TextureBlendOperation, TextureChannel,
    TextureChannelSwizzle, TextureRole, TextureSourceKey, TextureStrength, TextureTransform,
    ThicknessFactors, TransmissionFactors,
};
use crate::canonical_scene::store::construction::node_scene::SceneConstructionRejection;
use crate::canonical_scene::store::construction::node_scene::appearance::retain_appearance;
use crate::canonical_scene::store::construction::{
    SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit,
};
use crate::canonical_scene::store::typed_storage::appearance::build::{
    AppearanceStorageBuildError, AppearanceStoragePlan, validate_encoded_payload_limit,
};
use crate::canonical_scene::store::typed_storage::appearance::construction::AppearanceConstruction;
use crate::canonical_scene::store::typed_storage::appearance::error::{
    AppearanceAuthoringFailure, AppearanceAuthoringLimit, AppearanceAuthoringSemanticError,
};
use crate::canonical_scene::store::typed_storage::appearance::relations::appearance_relation_work;
use crate::canonical_scene::store::typed_storage::appearance::{
    AppearancePayloads, AppearanceRows, AppearanceStorage, StoredBinding, StoredImage,
    StoredMaterial, StoredTexture,
};
use crate::canonical_scene::store::typed_storage::build::{
    TypedStorageBuildControl, TypedStorageBuildError,
};
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;
use crate::entity::{EntityNameError, MAX_ENTITY_NAME_BYTES};
use crate::extension::ExtensionMediaType;
use crate::image::{MAX_ENCODED_IMAGE_BYTES, SamplerState};
use crate::math::{Color, Vec2, Vec3};

use super::super::{
    AppearanceAuthoringBatch, AuthoringRange, ImageAuthoring, ImageLocalId, MaterialAuthoring,
    MaterialBindingAuthoring, Presence, ResourceIdentityLocalId, ResourceSnapshotAuthoring,
    ResourceSnapshotAuthoringTable, SamplerAuthoring, SamplerLocalId, TextureAuthoring,
    TextureLocalId,
};
use super::{SceneValidationLimits, TestControl, TestControlError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("appearance action interrupted after {0} completed actions")]
struct Interrupted(u64);

#[derive(Default)]
struct WriteControl {
    completed: u64,
    strings: u64,
    reject_before: Option<u64>,
    panic_before: Option<u64>,
}

impl TypedStorageBuildControl for WriteControl {
    type Error = Interrupted;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        if self.reject_before == Some(self.completed) {
            return Err(Interrupted(self.completed));
        }
        if self.panic_before == Some(self.completed) {
            // Keep panic-hook allocations outside partial-buffer lifetime observations.
            std::panic::resume_unwind(Box::new(Interrupted(self.completed)));
        }
        let value = action();
        self.completed += 1;
        Ok(value)
    }

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        let value = self.run_unit(action)?;
        self.strings += 1;
        Ok(value)
    }
}

#[derive(Default)]
struct RelationControl {
    completed: u64,
    stop_before: Option<u64>,
    reject_before: Option<u64>,
}

impl TypedStorageValidationControl for RelationControl {
    type Error = Interrupted;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
        if self.reject_before == Some(self.completed) {
            return Err(Interrupted(self.completed));
        }
        if self.stop_before == Some(self.completed) {
            return Ok(None);
        }
        let value = action();
        self.completed += 1;
        Ok(Some(value))
    }
}

fn write(
    input: AppearanceAuthoringBatch<'_>,
    snapshots: ResourceSnapshotAuthoringTable<'_>,
) -> (AppearanceRows, AppearancePayloads) {
    let construction = AppearanceConstruction::measure(
        input,
        snapshots,
        SceneValidationLimits::default(),
        &mut TestControl::default(),
    )
    .expect("descriptor measurement must preserve this source shape");
    let (rows, _, _) = construction
        .build_rows(&mut WriteControl::default())
        .unwrap();
    let (payloads, _, _) = construction
        .build_payloads(&mut WriteControl::default())
        .unwrap();
    (rows, payloads)
}

fn relation_error(rows: &AppearanceRows) -> AppearanceAuthoringSemanticError {
    rows.validate_relations(&mut RelationControl::default())
        .expect("the relation control must complete")
        .expect_err("the actual rows must retain the authored relation error")
        .into_authoring()
}

type AppearanceExecution<'op> = StoreOutputExecution<
    'op,
    SceneConstructionOwner,
    SceneConstructionPhase,
    SceneConstructionUnit,
>;

#[allow(
    clippy::result_large_err,
    reason = "the physical harness preserves the bounded original construction rejection inline"
)]
fn with_retained_execution<R>(
    account: &PhysicalStorageAccount,
    action: impl for<'op> FnOnce(&mut AppearanceExecution<'op>) -> Result<R, SceneConstructionRejection>,
) -> Result<R, SceneConstructionRejection> {
    let catalog = StoreSemanticCatalogId::new(*b"appearance-tests", NonZeroU32::MIN);
    let domain = StoreKeyDomain::try_new(catalog).unwrap();
    let dimension = domain
        .try_admit_dimension(StoreDimensionSemanticId::new(catalog, NonZeroU64::MIN))
        .unwrap();
    let failure_dimension = domain
        .try_admit_dimension(StoreDimensionSemanticId::new(
            catalog,
            NonZeroU64::new(2).unwrap(),
        ))
        .unwrap();
    let phase = domain
        .try_admit_phase(StorePhaseSemanticId::new(catalog, NonZeroU64::MIN))
        .unwrap();
    let failure = RetainedStoreFailureTerminalWorkPlan::with_evidence_work(
        failure_dimension,
        1,
        0,
        0,
        u64::MAX,
        u64::MAX,
    )
    .unwrap();
    let ordinary = DimensionPolicy::reservable_bytes(
        failure.ordinary_attempted_work_limit(),
        failure.ordinary_consumed_work_limit(),
        u64::MAX,
        u64::MAX,
    )
    .with_published_outcome_evidence_limit(u64::MAX);
    let limits = LedgerLimits::new(
        u64::MAX,
        [
            (dimension, ordinary),
            (failure_dimension, failure.requirement().dimension_policy()),
        ],
    )
    .unwrap();
    let ledger = StoreLedgerPlan::try_new(domain, limits, &[phase]).unwrap();
    let writer = RetainedStoreWriterPlan::new(
        phase,
        dimension,
        dimension,
        RetainedStoreBatchLimits::new(8, 8).unwrap(),
    );
    let start = RetainedStoreStartPlan::new(
        writer,
        RetainedStoreSharePlan::new(dimension, dimension),
        StoreFallbackEnvelope::new(0x5343_2001),
        dimension,
        1,
        dimension,
        1,
        failure,
    );
    let policy = StoreOutputPolicy {
        phase,
        work_dimension: dimension,
        scratch_dimension: dimension,
        retained_dimension: dimension,
        output_dimension: dimension,
        evidence_dimension: dimension,
        semantic_bytes_dimension: None,
    };
    let mut root = StoreInvocationRoot::<
        SceneConstructionOwner,
        SceneConstructionPhase,
        SceneConstructionUnit,
    >::new();
    let mut operation = RetainedStoreOperation::try_start(
        &mut root,
        OperationControl::default(),
        ledger,
        account,
        start,
    )
    .unwrap();
    let result = operation.with_output_execution(policy, None, action);
    // Every test releases the actual appearance owners before closing the operation.
    let terminal = operation
        .prepare_minimal_fallback(0x5343_2001)
        .unwrap()
        .handoff();
    drop(terminal);
    drop(root);
    result
}

fn physical_account(
    factory: &PhysicalStorageAccountFactory,
    maximum: u64,
) -> PhysicalStorageAccount {
    factory
        .try_create_account(PhysicalStorageAccountLimits::new(u64::MAX, maximum).unwrap())
        .unwrap()
}

fn with_input<T>(
    action: impl FnOnce(AppearanceAuthoringBatch<'_>, ResourceSnapshotAuthoringTable<'_>) -> T,
) -> T {
    // Equal bytes are two source identities, resolved from different authorities.
    let encoded = vec![0_u8, 255, 2];
    let resource = vec![0_u8, 255, 2];
    let media = ExtensionMediaType::new("image/png").unwrap();
    let images = [
        ImageAuthoring::encoded(&encoded, Presence::Present(&media)),
        ImageAuthoring::session_resource(ResourceIdentityLocalId::new(0), Presence::Absent),
    ];
    let snapshots = [ResourceSnapshotAuthoring::snapshotted(&resource)];
    let samplers = [SamplerAuthoring::new(SamplerState::CANONICAL_DEFAULT)];
    let textures = [
        TextureAuthoring::new(ImageLocalId::new(1), SamplerLocalId::new(0)),
        TextureAuthoring::new(ImageLocalId::new(0), SamplerLocalId::new(0)),
    ];
    let roles = [
        TextureRole::BaseColor,
        TextureRole::Normal,
        TextureRole::BaseColor,
    ];
    let uv_sets = [0, 1, u16::MAX];
    let channels = [
        TextureChannelSwizzle::RGBA,
        TextureChannelSwizzle::RGB,
        TextureChannelSwizzle::RGBA,
    ];
    let colors = [
        ColorInterpretation::SrgbColor,
        ColorInterpretation::Data,
        ColorInterpretation::SrgbColor,
    ];
    let key = TextureSourceKey::try_new("src:α").unwrap();
    let bindings: [_; 3] = std::array::from_fn(|index| {
        MaterialBindingAuthoring::new(
            TextureLocalId::new([0, 1, 0][index]),
            TextureBindingSemantics::new(
                roles[index],
                uv_sets[index],
                channels[index],
                colors[index],
                TextureTransform::IDENTITY,
                TextureStrength::try_new(if index == 1 { -0.0 } else { 1.0 }).unwrap(),
                TextureBlendOperation::Replace,
                if index == 1 { None } else { Some(&key) },
            ),
        )
    });
    let alphas = [
        AlphaMode::Opaque,
        AlphaMode::Blend,
        AlphaMode::mask(-0.0).unwrap(),
    ];
    let name = String::from("材");
    let materials = [
        MaterialAuthoring::new(
            AuthoringRange::new(0, 2),
            MaterialSemantics::new(
                ShadingModel::Unlit,
                alphas[0],
                false,
                MaterialFactors::empty(),
            ),
        )
        .with_name(&name),
        MaterialAuthoring::new(
            AuthoringRange::new(2, 0),
            MaterialSemantics::new(
                ShadingModel::Unlit,
                alphas[1],
                true,
                MaterialFactors::empty(),
            ),
        )
        .with_name(""),
        MaterialAuthoring::new(
            AuthoringRange::new(2, 1),
            MaterialSemantics::new(
                ShadingModel::Unlit,
                alphas[2],
                false,
                MaterialFactors::empty(),
            ),
        ),
    ];
    action(
        AppearanceAuthoringBatch::new(&images, &samplers, &textures, &bindings, &materials),
        ResourceSnapshotAuthoringTable::new(1, &snapshots),
    )
}

#[test]
fn measurement_is_allocation_free_and_admits_the_actual_two_owner_footprint() {
    with_input(|input, snapshots| {
        let mut control = TestControl::default();
        let mut result = None;
        let allocation = allocation_counter::measure(|| {
            result = Some(
                AppearanceConstruction::measure(
                    input,
                    snapshots,
                    SceneValidationLimits::default().with_max_scratch_bytes(0),
                    &mut control,
                )
                .unwrap(),
            );
        });
        let construction = result.unwrap();
        assert_eq!(allocation.count_total, 0);
        assert_eq!(allocation.bytes_total, 0);
        assert_eq!(construction.entity_count(), 11);
        assert_eq!(construction.edge_count(), 10);
        assert_eq!(construction.reference_count(), 10);
        // Y + X + 6B + present factor cells + authored Mask cutoff.
        assert_eq!(construction.semantic_cell_count(), 6 + 24 + 18 + 9 + 1);
        // Measurement D, row writer R, payload writer D + Y + X.
        assert_eq!(construction.construction_work(), 8 + 11 + 8 + 6 + 24);
        assert_eq!(control.work, 8);
        assert_eq!(construction.scratch_bytes(), 0);
        assert_eq!(control.reserves, 0);
        assert_eq!(control.resizes, 0);
        assert_eq!(control.current_bytes.get(), 0);
        let expected = (std::mem::size_of::<AppearanceStorage>()
            + std::mem::size_of::<AppearanceRows>()
            + std::mem::size_of::<AppearancePayloads>()
            + 2 * std::mem::size_of::<StoredImage>()
            + std::mem::size_of::<SamplerState>()
            + 2 * std::mem::size_of::<StoredTexture>()
            + 3 * std::mem::size_of::<StoredBinding>()
            + 3 * std::mem::size_of::<StoredMaterial>()
            + 6
            + 24) as u64;
        assert_eq!(construction.canonical_bytes(), expected);

        let mut rows_control = WriteControl::default();
        let mut payload_control = WriteControl::default();
        let mut written = None;
        let allocation = allocation_counter::measure(|| {
            written = Some((
                construction.build_rows(&mut rows_control).unwrap(),
                construction.build_payloads(&mut payload_control).unwrap(),
            ));
        });
        let ((rows, row_bytes, row_allocations), (payloads, payload_bytes, payload_allocations)) =
            written.unwrap();
        assert_eq!(rows_control.completed, 11);
        assert_eq!(rows_control.strings, 0);
        assert_eq!(payload_control.completed, 8 + 6 + 24);
        assert_eq!(payload_control.strings, 24);
        assert_eq!(
            control.work + rows_control.completed + payload_control.completed,
            construction.construction_work()
        );
        assert_eq!(row_bytes + payload_bytes, allocation.bytes_current as u64);
        assert_eq!(
            row_allocations + payload_allocations,
            allocation.count_current as u64
        );
        let plan = AppearanceStoragePlan::for_storage(&rows, &payloads).unwrap();
        assert_eq!(plan.row_counts(), [2, 1, 2, 3, 3]);
        assert_eq!(plan.payload_counts(), [6, 24]);
        assert_eq!(plan.canonical_bytes().unwrap(), expected);
        assert_eq!(plan.rows_capacities().unwrap().len(), 5);
        assert_eq!(plan.payload_capacities().unwrap().len(), 2);
        let mut relations = RelationControl::default();
        assert!(matches!(
            rows.validate_relations(&mut relations),
            Ok(Ok(true))
        ));
        assert_eq!(appearance_relation_work(&rows), Some(2 + 3 + 3 + 1));
        assert_eq!(relations.completed, 2 + 3 + 3 + 1);
    });
}

#[test]
fn actual_writers_own_original_bytes_and_preserve_source_order_after_source_drop() {
    let (rows, payloads) = with_input(write);
    // Every source descriptor, snapshot, byte owner, and bounded text value has left scope.
    assert_eq!(payloads.image_bytes, [0, 255, 2, 0, 255, 2]);
    assert_eq!(
        rows.images.len(),
        2,
        "equal bytes do not merge source identities"
    );
    assert_eq!(rows.images[0].payload.start(), 0);
    assert_eq!(rows.images[1].payload.start(), 3);
    assert_eq!(
        rows.images[0].payload.get(&payloads.image_bytes),
        Some(&[0, 255, 2][..])
    );
    assert_eq!(
        rows.images[1].payload.get(&payloads.image_bytes),
        Some(&[0, 255, 2][..])
    );
    assert_eq!(payloads.text, "image/pngsrc:αsrc:α材".as_bytes());
    assert_eq!(
        rows.images[0].media_type.unwrap().get(&payloads.text),
        Some("image/png")
    );
    assert!(rows.images[1].media_type.is_none());
    assert_eq!(rows.samplers, [SamplerState::CANONICAL_DEFAULT]);
    assert_eq!(rows.textures[0].image.0, 1);
    assert_eq!(rows.textures[1].image.0, 0);
    assert_eq!(
        rows.bindings
            .iter()
            .map(|row| row.uv_set)
            .collect::<Vec<_>>(),
        [0, 1, u16::MAX]
    );
    assert_eq!(
        rows.bindings[1].strength.get().to_bits(),
        (-0.0_f32).to_bits()
    );
    assert_eq!(
        rows.bindings[0].source_key.unwrap().get(&payloads.text),
        Some("src:α")
    );
    assert!(rows.bindings[1].source_key.is_none());
    assert_eq!(
        rows.bindings[2].source_key.unwrap().get(&payloads.text),
        Some("src:α")
    );
    assert_ne!(rows.bindings[0].source_key, rows.bindings[2].source_key);
    assert_eq!(
        rows.materials[0].name.unwrap().get(&payloads.text),
        Some("材")
    );
    assert_eq!(
        rows.materials[1].name.unwrap().get(&payloads.text),
        Some("")
    );
    assert!(rows.materials[2].name.is_none());
    assert_eq!(rows.materials[0].alpha, AlphaMode::Opaque);
    assert_eq!(rows.materials[1].alpha, AlphaMode::Blend);
    assert!(rows.materials[1].double_sided);
    assert_eq!(
        rows.materials[2].alpha.mask_cutoff().unwrap().to_bits(),
        (-0.0_f32).to_bits()
    );
    // Both materials may own BaseColor authority; the empty middle owner resets no source IDs.
    assert!(matches!(
        rows.validate_relations(&mut RelationControl::default()),
        Ok(Ok(true))
    ));
}

#[test]
fn exact_measurement_limits_accept_and_each_one_short_boundary_rejects() {
    with_input(|input, snapshots| {
        let baseline = AppearanceConstruction::measure(
            input,
            snapshots,
            SceneValidationLimits::default(),
            &mut TestControl::default(),
        )
        .unwrap();
        let bytes = baseline.canonical_bytes();
        let work = baseline.construction_work();
        let exact = SceneValidationLimits::default()
            .with_max_entities(11)
            .with_max_edges(10)
            .with_max_references(10)
            .with_max_payload_cells(58)
            .with_max_canonical_bytes(bytes)
            .with_max_work(work)
            .with_max_scratch_bytes(0);
        let construction =
            AppearanceConstruction::measure(input, snapshots, exact, &mut TestControl::default())
                .unwrap();
        assert_eq!(construction.construction_work(), 57);
        for (limit, limits) in [
            (
                AppearanceAuthoringLimit::Entities,
                exact.with_max_entities(10),
            ),
            (AppearanceAuthoringLimit::Edges, exact.with_max_edges(9)),
            (
                AppearanceAuthoringLimit::References,
                exact.with_max_references(9),
            ),
            (
                AppearanceAuthoringLimit::SemanticCells,
                exact.with_max_payload_cells(57),
            ),
            (
                AppearanceAuthoringLimit::CanonicalBytes,
                exact.with_max_canonical_bytes(bytes - 1),
            ),
            (
                AppearanceAuthoringLimit::Work,
                exact.with_max_work(work - 1),
            ),
        ] {
            let mut control = TestControl::default();
            let allocation = allocation_counter::measure(|| {
                let result =
                    AppearanceConstruction::measure(input, snapshots, limits, &mut control);
                assert!(
                    matches!(result,
                    Err(AppearanceAuthoringFailure::Semantic(
                        AppearanceAuthoringSemanticError::LimitExceeded { limit: actual, .. }
                    )) if actual == limit),
                    "wrong boundary failure for {limit:?}"
                );
            });
            assert_eq!(allocation.count_total, 0);
            assert_eq!(control.reserves, 0);
            assert_eq!(control.resizes, 0);
            assert_eq!(control.current_bytes.get(), 0);
        }
    });
}

#[test]
fn every_factor_presence_counts_only_authored_cells_and_survives_actual_writes() {
    let empty = MaterialFactors::empty();
    let emission =
        EmissionFactors::try_new(Vec3::new(-0.0, f32::from_bits(1), 0.0), Some(-0.0)).unwrap();
    let metallic = PbrMetallicRoughnessFactors::try_new(
        Color::linear_rgba(-0.0, f32::from_bits(1), 0.5, 1.0),
        -0.0,
        0.25,
    )
    .unwrap();
    let specular = PbrSpecularGlossinessFactors::try_new(Color::WHITE, Vec3::ZERO, -0.0).unwrap();
    let legacy =
        LegacyMaterialFactors::try_new(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, -0.0, 0.0)
            .unwrap();
    let clearcoat = ClearcoatFactors::try_new(-0.0, f32::from_bits(1)).unwrap();
    let transmission = TransmissionFactors::try_new(-0.0).unwrap();
    let thickness = ThicknessFactors::try_new(f32::from_bits(1)).unwrap();
    let sheen = SheenFactors::try_new(Vec3::new(-0.0, f32::from_bits(1), 0.5), -0.0).unwrap();
    let all = empty
        .with_emission(emission)
        .with_pbr_metallic_roughness(Some(metallic))
        .with_pbr_specular_glossiness(Some(specular))
        .with_legacy(Some(legacy))
        .with_clearcoat(Some(clearcoat))
        .with_transmission(Some(transmission))
        .with_thickness(Some(thickness))
        .with_sheen(Some(sheen));
    let expected_bytes = (std::mem::size_of::<AppearanceStorage>()
        + std::mem::size_of::<AppearanceRows>()
        + std::mem::size_of::<AppearancePayloads>()
        + std::mem::size_of::<StoredMaterial>()) as u64;
    for (factors, cells) in [
        (empty, 3),
        (empty.with_emission(emission), 4),
        (empty.with_pbr_metallic_roughness(Some(metallic)), 9),
        (empty.with_pbr_specular_glossiness(Some(specular)), 11),
        (empty.with_legacy(Some(legacy)), 17),
        (empty.with_clearcoat(Some(clearcoat)), 5),
        (empty.with_transmission(Some(transmission)), 4),
        (empty.with_thickness(Some(thickness)), 4),
        (empty.with_sheen(Some(sheen)), 7),
        (all, 40),
    ] {
        for alpha in [AlphaMode::Opaque, AlphaMode::mask(-0.0).unwrap()] {
            let cells = cells + u64::from(alpha.mask_cutoff().is_some());
            let materials = [MaterialAuthoring::new(
                AuthoringRange::new(0, 0),
                MaterialSemantics::new(ShadingModel::Unlit, alpha, true, factors),
            )];
            let input = AppearanceAuthoringBatch::new(&[], &[], &[], &[], &materials);
            let snapshots = ResourceSnapshotAuthoringTable::empty();
            let exact = SceneValidationLimits::default().with_max_payload_cells(cells);
            let construction = AppearanceConstruction::measure(
                input,
                snapshots,
                exact,
                &mut TestControl::default(),
            )
            .unwrap();
            assert_eq!(construction.semantic_cell_count(), cells);
            assert_eq!(construction.canonical_bytes(), expected_bytes);
            let (rows, _, _) = construction
                .build_rows(&mut WriteControl::default())
                .unwrap();
            let row = rows.materials[0];
            assert!(
                row.factors.same_bits(factors),
                "every present and absent group retains its bits"
            );
            assert_eq!(row.shading, ShadingModel::Unlit);
            assert!(row.double_sided);
            assert_eq!(
                row.alpha.mask_cutoff().map(f32::to_bits),
                alpha.mask_cutoff().map(f32::to_bits)
            );
            assert!(matches!(
                AppearanceConstruction::measure(
                    input,
                    snapshots,
                    exact.with_max_payload_cells(cells - 1),
                    &mut TestControl::default(),
                ),
                Err(AppearanceAuthoringFailure::Semantic(
                    AppearanceAuthoringSemanticError::LimitExceeded {
                        limit: AppearanceAuthoringLimit::SemanticCells,
                        ..
                    }
                ))
            ));
        }
    }
}

#[test]
fn unselected_present_numeric_groups_are_checked_in_the_actual_material_action() {
    let all = MaterialFactors::empty()
        .with_emission(EmissionFactors::try_new(Vec3::ZERO, Some(0.0)).unwrap())
        .with_pbr_specular_glossiness(Some(
            PbrSpecularGlossinessFactors::try_new(Color::WHITE, Vec3::ZERO, 0.0).unwrap(),
        ))
        .with_clearcoat(Some(ClearcoatFactors::default()))
        .with_transmission(Some(TransmissionFactors::default()))
        .with_thickness(Some(ThicknessFactors::default()))
        .with_sheen(Some(SheenFactors::default()));
    for case in 0..9 {
        let mut factors = all;
        match case {
            0 => factors.corrupt_emissive_for_test(),
            1 => factors.corrupt_glossiness_for_test(),
            _ => factors.corrupt_optional_factor_for_test(
                [
                    MaterialFactorField::EmissiveStrength,
                    MaterialFactorField::Clearcoat,
                    MaterialFactorField::ClearcoatRoughness,
                    MaterialFactorField::Transmission,
                    MaterialFactorField::Thickness,
                    MaterialFactorField::SheenColor,
                    MaterialFactorField::SheenRoughness,
                ][case - 2],
            ),
        }
        let materials = [MaterialAuthoring::new(
            AuthoringRange::new(0, 0),
            MaterialSemantics::new(ShadingModel::Unlit, AlphaMode::Opaque, false, factors),
        )];
        let construction = AppearanceConstruction::measure(
            AppearanceAuthoringBatch::new(&[], &[], &[], &[], &materials),
            ResourceSnapshotAuthoringTable::empty(),
            SceneValidationLimits::default(),
            &mut TestControl::default(),
        )
        .expect("measurement inspects group presence without reading local scalar validity");
        let mut control = WriteControl::default();
        assert!(matches!(
            construction.build_rows(&mut control),
            Err(AppearanceStorageBuildError::Storage(
                TypedStorageBuildError::Invariant
            ))
        ));
        assert_eq!(
            control.completed, 1,
            "the local check belongs to the material write action"
        );
    }
}

#[test]
fn empty_appearance_has_zero_construction_work_and_one_actual_relation_action() {
    let bytes = (std::mem::size_of::<AppearanceStorage>()
        + std::mem::size_of::<AppearanceRows>()
        + std::mem::size_of::<AppearancePayloads>()) as u64;
    let limits = SceneValidationLimits::default()
        .with_max_canonical_bytes(bytes)
        .with_max_scratch_bytes(0)
        .with_max_entities(0)
        .with_max_payload_cells(0)
        .with_max_edges(0)
        .with_max_references(0)
        .with_max_work(0);
    let mut control = TestControl::default();
    let allocation = allocation_counter::measure(|| {
        let construction = AppearanceConstruction::measure(
            AppearanceAuthoringBatch::empty(),
            ResourceSnapshotAuthoringTable::empty(),
            limits,
            &mut control,
        )
        .unwrap();
        assert_eq!(construction.canonical_bytes(), bytes);
        assert_eq!(construction.semantic_cell_count(), 0);
        assert_eq!(construction.construction_work(), 0);
        assert_eq!(construction.scratch_bytes(), 0);
        let (rows, _, _) = construction
            .build_rows(&mut WriteControl::default())
            .unwrap();
        let (payloads, _, _) = construction
            .build_payloads(&mut WriteControl::default())
            .unwrap();
        assert!(rows.images.is_empty() && rows.samplers.is_empty() && rows.textures.is_empty());
        assert!(rows.bindings.is_empty() && rows.materials.is_empty());
        assert!(payloads.image_bytes.is_empty() && payloads.text.is_empty());
        let mut relations = RelationControl::default();
        assert_eq!(appearance_relation_work(&rows), Some(1));
        assert!(matches!(
            rows.validate_relations(&mut relations),
            Ok(Ok(true))
        ));
        assert_eq!(relations.completed, 1);
    });
    assert_eq!(allocation.count_total, 0);
    assert_eq!(control.work, 0);
    assert_eq!(control.polls, 2);
    assert_eq!(control.reserves, 0);
    assert!(matches!(
        AppearanceConstruction::measure(
            AppearanceAuthoringBatch::empty(),
            ResourceSnapshotAuthoringTable::empty(),
            limits.with_max_canonical_bytes(bytes - 1),
            &mut control,
        ),
        Err(AppearanceAuthoringFailure::Semantic(
            AppearanceAuthoringSemanticError::LimitExceeded {
                limit: AppearanceAuthoringLimit::CanonicalBytes,
                ..
            }
        ))
    ));
}

#[test]
fn initial_cancellation_and_known_shape_denial_precede_image_resolution() {
    let images = [ImageAuthoring::session_resource(
        ResourceIdentityLocalId::new(u32::MAX),
        Presence::Absent,
    )];
    let input = AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]);
    let mut cancelled = TestControl {
        cancel_on_poll: Some(1),
        ..TestControl::default()
    };
    assert!(matches!(
        AppearanceConstruction::measure(
            input,
            ResourceSnapshotAuthoringTable::empty(),
            SceneValidationLimits::default(),
            &mut cancelled,
        ),
        Err(AppearanceAuthoringFailure::Control(
            TestControlError::Cancelled
        ))
    ));
    assert_eq!(cancelled.work, 0);
    assert_eq!(cancelled.reserves, 0);
    for limits in [
        SceneValidationLimits::default().with_max_entities(0),
        SceneValidationLimits::default().with_max_work(0),
    ] {
        let mut control = TestControl::default();
        assert!(matches!(
            AppearanceConstruction::measure(
                input,
                ResourceSnapshotAuthoringTable::empty(),
                limits,
                &mut control,
            ),
            Err(AppearanceAuthoringFailure::Semantic(
                AppearanceAuthoringSemanticError::LimitExceeded { .. }
            ))
        ));
        assert_eq!(control.work, 0);
        assert_eq!(control.reserves, 0);
    }
}

#[test]
fn original_resource_table_bounds_and_absent_snapshots_keep_source_coordinates() {
    let bytes = [1_u8];
    let absent = [ResourceSnapshotAuthoring::absent()];
    let present = [ResourceSnapshotAuthoring::snapshotted(&bytes)];
    let extra = [
        ResourceSnapshotAuthoring::snapshotted(&bytes),
        ResourceSnapshotAuthoring::absent(),
    ];
    for (resource, table, expected_work) in [
        (0, ResourceSnapshotAuthoringTable::new(1, &absent), 2),
        (0, ResourceSnapshotAuthoringTable::new(1, &[]), 2),
        (1, ResourceSnapshotAuthoringTable::new(1, &present), 2),
        (u32::MAX, ResourceSnapshotAuthoringTable::new(1, &[]), 2),
        (0, ResourceSnapshotAuthoringTable::new(1, &extra), 0),
    ] {
        let images = [
            ImageAuthoring::encoded(&bytes, Presence::Absent),
            ImageAuthoring::session_resource(
                ResourceIdentityLocalId::new(resource),
                Presence::Absent,
            ),
        ];
        let mut control = TestControl::default();
        let result = AppearanceConstruction::measure(
            AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]),
            table,
            SceneValidationLimits::default(),
            &mut control,
        );
        match result {
            Err(AppearanceAuthoringFailure::Semantic(
                AppearanceAuthoringSemanticError::ImageResourceSnapshotAbsent {
                    image: 1,
                    resource: 0,
                },
            )) => assert_eq!(resource, 0),
            Err(AppearanceAuthoringFailure::Semantic(
                AppearanceAuthoringSemanticError::ImageResourceOutOfRange {
                    image: 1,
                    resource: actual,
                    resource_count: 1,
                },
            )) => assert_eq!(actual, resource),
            Err(AppearanceAuthoringFailure::Semantic(
                AppearanceAuthoringSemanticError::ResourceSnapshotCardinalityMismatch {
                    snapshot_count: 2,
                    resource_count: 1,
                },
            )) => assert_eq!(expected_work, 0),
            other => panic!("wrong original resource outcome: {other:?}"),
        }
        assert_eq!(control.work, expected_work);
        assert_eq!(control.reserves, 0);
    }
    // A declared resource that no image uses needs no snapshot table.
    let images = [ImageAuthoring::encoded(&bytes, Presence::Absent)];
    let (rows, payloads) = write(
        AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]),
        ResourceSnapshotAuthoringTable::new(1, &[]),
    );
    assert_eq!(rows.images.len(), 1);
    assert_eq!(payloads.image_bytes, bytes);
}

#[test]
fn last_original_resource_and_reused_snapshot_keep_each_image_media_and_row() {
    let first = [10_u8];
    let last = [20_u8, 30];
    let png = ExtensionMediaType::new("image/png").unwrap();
    let jpeg = ExtensionMediaType::new("image/jpeg").unwrap();
    let snapshots = [
        ResourceSnapshotAuthoring::snapshotted(&first),
        ResourceSnapshotAuthoring::snapshotted(&last),
    ];
    let images = [
        ImageAuthoring::session_resource(ResourceIdentityLocalId::new(1), Presence::Present(&png)),
        ImageAuthoring::session_resource(ResourceIdentityLocalId::new(0), Presence::Absent),
        ImageAuthoring::session_resource(ResourceIdentityLocalId::new(1), Presence::Present(&jpeg)),
    ];
    let (rows, payloads) = write(
        AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]),
        ResourceSnapshotAuthoringTable::new(2, &snapshots),
    );
    assert_eq!(payloads.image_bytes, [20, 30, 10, 20, 30]);
    assert_eq!(
        rows.images[0].media_type.unwrap().get(&payloads.text),
        Some("image/png")
    );
    assert!(rows.images[1].media_type.is_none());
    assert_eq!(
        rows.images[2].media_type.unwrap().get(&payloads.text),
        Some("image/jpeg")
    );
}

#[test]
fn encoded_and_snapshotted_empty_payloads_fail_at_actual_image_writes() {
    let bytes = [9_u8];
    let empty = [];
    let snapshots = [ResourceSnapshotAuthoring::snapshotted(&empty)];
    for image in [
        ImageAuthoring::encoded(&empty, Presence::Absent),
        ImageAuthoring::session_resource(ResourceIdentityLocalId::new(0), Presence::Absent),
    ] {
        let images = [ImageAuthoring::encoded(&bytes, Presence::Absent), image];
        let mut measured = TestControl::default();
        let construction = AppearanceConstruction::measure(
            AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]),
            ResourceSnapshotAuthoringTable::new(1, &snapshots),
            SceneValidationLimits::default(),
            &mut measured,
        )
        .expect("present empty bytes have a measurable length and are not an absent snapshot");
        assert_eq!(measured.work, 2);
        let mut control = WriteControl::default();
        let allocation = allocation_counter::measure(|| {
            assert!(matches!(
                construction.build_rows(&mut control),
                Err(AppearanceStorageBuildError::Semantic(
                    AppearanceAuthoringSemanticError::EmptyEncodedPayload { image: 1 }
                ))
            ));
        });
        assert_eq!(control.completed, 2);
        assert_eq!(allocation.count_current, 0);
        assert_eq!(allocation.bytes_current, 0);
    }
    // This is the length check used by the actual image-row action, without a 256 MiB fixture.
    assert!(validate_encoded_payload_limit(7, MAX_ENCODED_IMAGE_BYTES).is_ok());
    assert!(
        matches!(validate_encoded_payload_limit(7, MAX_ENCODED_IMAGE_BYTES + 1),
        Err(AppearanceAuthoringSemanticError::EncodedPayloadTooLarge { image: 7, actual, maximum })
            if actual == MAX_ENCODED_IMAGE_BYTES + 1 && maximum == MAX_ENCODED_IMAGE_BYTES)
    );
}

#[test]
fn opaque_encoded_bytes_change_capacity_and_copy_work_without_a_measurement_scan() {
    for size in [1, 1024 * 1024] {
        let payload = vec![0xff; size];
        let images = [ImageAuthoring::encoded(&payload, Presence::Absent)];
        let mut control = TestControl::default();
        let construction = AppearanceConstruction::measure(
            AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]),
            ResourceSnapshotAuthoringTable::empty(),
            SceneValidationLimits::default().with_max_work(size as u64 + 3),
            &mut control,
        )
        .expect("opaque contents contribute copy work, not a semantic byte scan");
        assert_eq!(control.work, 1);
        assert_eq!(construction.construction_work(), size as u64 + 3);
        assert_eq!(construction.semantic_cell_count(), size as u64);
        let mut rows_control = WriteControl::default();
        construction.build_rows(&mut rows_control).unwrap();
        assert_eq!(rows_control.completed, 1);
        let mut payload_control = WriteControl::default();
        let (payloads, _, _) = construction.build_payloads(&mut payload_control).unwrap();
        assert_eq!(payload_control.completed, size as u64 + 1);
        assert_eq!(payload_control.strings, 0);
        assert_eq!(payloads.image_bytes, payload);
    }
}

#[test]
fn measurement_control_denial_and_each_poll_preserve_the_exact_prefix_without_scratch() {
    with_input(|input, snapshots| {
        let mut complete = TestControl::default();
        AppearanceConstruction::measure(
            input,
            snapshots,
            SceneValidationLimits::default(),
            &mut complete,
        )
        .unwrap();
        assert_eq!(complete.work, 8);
        for prefix in 0..complete.work {
            let mut control = TestControl {
                reject_work_after: Some(prefix),
                ..TestControl::default()
            };
            let allocation = allocation_counter::measure(|| {
                assert!(matches!(
                    AppearanceConstruction::measure(
                        input,
                        snapshots,
                        SceneValidationLimits::default(),
                        &mut control,
                    ),
                    Err(AppearanceAuthoringFailure::Control(
                        TestControlError::WorkRejected
                    ))
                ));
            });
            assert_eq!(control.work, prefix);
            assert_eq!(control.reserves, 0);
            assert_eq!(allocation.count_total, 0);
        }
        for poll in 1..=complete.polls {
            let mut control = TestControl {
                cancel_on_poll: Some(poll),
                ..TestControl::default()
            };
            assert!(matches!(
                AppearanceConstruction::measure(
                    input,
                    snapshots,
                    SceneValidationLimits::default(),
                    &mut control,
                ),
                Err(AppearanceAuthoringFailure::Control(
                    TestControlError::Cancelled
                ))
            ));
            assert_eq!(control.polls, poll);
            assert_eq!(control.reserves, 0);
            assert_eq!(control.current_bytes.get(), 0);
        }
    });
}

#[test]
fn periodic_measurement_polls_stop_at_the_original_descriptor_prefix() {
    let images = vec![
        ImageAuthoring::encoded(&[9], Presence::Absent);
        (2 * SCENE_VALIDATION_POLL_INTERVAL + 3) as usize
    ];
    for poll in [2, 3] {
        let mut control = TestControl {
            cancel_on_poll: Some(poll),
            ..TestControl::default()
        };
        assert!(matches!(
            AppearanceConstruction::measure(
                AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]),
                ResourceSnapshotAuthoringTable::empty(),
                SceneValidationLimits::default(),
                &mut control,
            ),
            Err(AppearanceAuthoringFailure::Control(
                TestControlError::Cancelled
            ))
        ));
        assert_eq!(control.work, (poll - 1) * SCENE_VALIDATION_POLL_INTERVAL);
        assert_eq!(control.reserves, 0);
        assert_eq!(control.current_bytes.get(), 0);
    }
}

#[test]
fn each_actual_writer_action_releases_partial_buffers_on_error_and_unwind() {
    with_input(|input, snapshots| {
        let construction = AppearanceConstruction::measure(
            input,
            snapshots,
            SceneValidationLimits::default(),
            &mut TestControl::default(),
        )
        .unwrap();
        for payload in [false, true] {
            let work = if payload { 8 + 6 + 24 } else { 11 };
            for prefix in 0..work {
                for unwind in [false, true] {
                    let mut control = WriteControl {
                        reject_before: (!unwind).then_some(prefix),
                        panic_before: unwind.then_some(prefix),
                        ..WriteControl::default()
                    };
                    let allocation = allocation_counter::measure(|| {
                        let result = catch_unwind(AssertUnwindSafe(|| {
                            if payload {
                                let (rows, _, _) = construction
                                    .build_rows(&mut WriteControl::default())
                                    .unwrap();
                                let result = construction.build_payloads(&mut control);
                                drop(rows);
                                result.map(|_| ())
                            } else {
                                construction.build_rows(&mut control).map(|_| ())
                            }
                        }));
                        if unwind {
                            assert!(result.is_err());
                        } else {
                            assert!(matches!(result,
                                Ok(Err(AppearanceStorageBuildError::Storage(
                                    TypedStorageBuildError::Control(Interrupted(completed))
                                ))) if completed == prefix));
                        }
                    });
                    assert_eq!(control.completed, prefix);
                    assert_eq!(allocation.count_current, 0);
                    assert_eq!(allocation.bytes_current, 0);
                }
            }
        }
    });
}

#[test]
fn relations_have_exact_actual_work_and_distinguish_denial_from_absent_actions() {
    let (rows, _payloads) = with_input(write);
    let work = appearance_relation_work(&rows).unwrap();
    assert_eq!(work, 9);
    let allocation = allocation_counter::measure(|| {
        let mut exact = RelationControl {
            reject_before: Some(work),
            ..RelationControl::default()
        };
        assert!(matches!(rows.validate_relations(&mut exact), Ok(Ok(true))));
        assert_eq!(exact.completed, work);
        for prefix in 0..work {
            let mut control = RelationControl {
                reject_before: Some(prefix),
                ..RelationControl::default()
            };
            assert!(
                matches!(rows.validate_relations(&mut control), Err(Interrupted(completed)) if completed == prefix)
            );
            assert_eq!(control.completed, prefix);
            let mut control = RelationControl {
                stop_before: Some(prefix),
                ..RelationControl::default()
            };
            assert!(matches!(
                rows.validate_relations(&mut control),
                Ok(Ok(false))
            ));
            assert_eq!(control.completed, prefix);
        }
    });
    assert_eq!(allocation.count_total, 0);
}

#[test]
fn material_ranges_close_only_over_actual_rows_with_original_coordinates() {
    with_input(|input, snapshots| {
        for (range, out_of_bounds) in [
            (AuthoringRange::new(1, 0), false),
            (AuthoringRange::new(0, u32::MAX), true),
        ] {
            let materials = [MaterialAuthoring::new(
                range,
                input.materials()[0].semantics(),
            )];
            let (rows, _) = write(
                AppearanceAuthoringBatch::new(
                    input.images(),
                    input.samplers(),
                    input.textures(),
                    input.bindings(),
                    &materials,
                ),
                snapshots,
            );
            match relation_error(&rows) {
                AppearanceAuthoringSemanticError::MaterialBindingRangeOrder {
                    material: 0,
                    expected: 0,
                    actual: 1,
                } => assert!(!out_of_bounds),
                AppearanceAuthoringSemanticError::MaterialBindingRangeOutOfBounds {
                    material: 0,
                    binding_count: 3,
                } => assert!(out_of_bounds),
                other => panic!("wrong range failure: {other:?}"),
            }
        }
        for (offset, count) in [(1, 1), (3, 0)] {
            let materials = [
                input.materials()[0],
                MaterialAuthoring::new(
                    AuthoringRange::new(offset, count),
                    input.materials()[1].semantics(),
                ),
            ];
            let (rows, _) = write(
                AppearanceAuthoringBatch::new(
                    input.images(),
                    input.samplers(),
                    input.textures(),
                    input.bindings(),
                    &materials,
                ),
                snapshots,
            );
            assert!(matches!(relation_error(&rows),
                AppearanceAuthoringSemanticError::MaterialBindingRangeOrder {
                    material: 1, expected: 2, actual,
                } if actual == offset));
        }
        // An ordered nonzero start plus MAX count must not wrap the checked end.
        let materials = [
            input.materials()[0],
            MaterialAuthoring::new(
                AuthoringRange::new(2, u32::MAX),
                input.materials()[1].semantics(),
            ),
        ];
        let (rows, _) = write(
            AppearanceAuthoringBatch::new(
                input.images(),
                input.samplers(),
                input.textures(),
                input.bindings(),
                &materials,
            ),
            snapshots,
        );
        assert!(matches!(
            relation_error(&rows),
            AppearanceAuthoringSemanticError::MaterialBindingRangeOutOfBounds {
                material: 1,
                binding_count: 3
            }
        ));
        let (rows, _) = write(
            AppearanceAuthoringBatch::new(
                input.images(),
                input.samplers(),
                input.textures(),
                input.bindings(),
                &input.materials()[..2],
            ),
            snapshots,
        );
        let mut control = RelationControl::default();
        let error = rows
            .validate_relations(&mut control)
            .unwrap()
            .unwrap_err()
            .into_authoring();
        assert!(matches!(
            error,
            AppearanceAuthoringSemanticError::UnownedBindings { unowned: 1 }
        ));
        assert_eq!(control.completed, 2 + 2 + 2 + 1);
    });
}

#[test]
fn duplicate_roles_use_material_local_indices_and_stop_at_the_actual_duplicate() {
    with_input(|input, snapshots| {
        let bindings = [input.bindings()[0]; 4];
        let materials = [
            MaterialAuthoring::new(AuthoringRange::new(0, 1), input.materials()[0].semantics()),
            MaterialAuthoring::new(AuthoringRange::new(1, 3), input.materials()[0].semantics()),
        ];
        let (rows, _) = write(
            AppearanceAuthoringBatch::new(
                input.images(),
                input.samplers(),
                input.textures(),
                &bindings,
                &materials,
            ),
            snapshots,
        );
        let mut control = RelationControl::default();
        let error = rows
            .validate_relations(&mut control)
            .unwrap()
            .unwrap_err()
            .into_authoring();
        assert!(matches!(
            error,
            AppearanceAuthoringSemanticError::InvalidMaterialBindingSemantics {
                material: 1,
                source: AppearanceBuildError::DuplicateBindingAuthority {
                    first_index: 0,
                    duplicate_index: 1
                },
            }
        ));
        assert_eq!(
            control.completed,
            2 + 2 + 3,
            "no whole-binding prepass may consume the final row"
        );
    });
}

#[test]
fn combined_metallic_roles_conflict_in_both_orders_regardless_of_descriptive_keys() {
    with_input(|input, snapshots| {
        let key_a = TextureSourceKey::try_new("source:combined").unwrap();
        let key_b = TextureSourceKey::try_new("source:separate").unwrap();
        for separate in [TextureRole::Metallic, TextureRole::Roughness] {
            for reversed in [false, true] {
                let mut roles = [TextureRole::MetallicRoughness, separate];
                if reversed {
                    roles.reverse();
                }
                let bindings: [_; 3] = std::array::from_fn(|index| {
                    if index == 0 {
                        return input.bindings()[0];
                    }
                    let role = roles[index - 1];
                    let channels = if role == TextureRole::MetallicRoughness {
                        TextureChannelSwizzle::try_new(&[
                            TextureChannel::Green,
                            TextureChannel::Blue,
                        ])
                        .unwrap()
                    } else {
                        TextureChannelSwizzle::RED
                    };
                    MaterialBindingAuthoring::new(
                        TextureLocalId::new(0),
                        TextureBindingSemantics::new(
                            role,
                            0,
                            channels,
                            ColorInterpretation::Data,
                            TextureTransform::IDENTITY,
                            TextureStrength::ONE,
                            TextureBlendOperation::Replace,
                            Some(if index == 1 { &key_a } else { &key_b }),
                        ),
                    )
                });
                let materials = [
                    MaterialAuthoring::new(
                        AuthoringRange::new(0, 1),
                        input.materials()[0].semantics(),
                    ),
                    MaterialAuthoring::new(
                        AuthoringRange::new(1, 2),
                        input.materials()[0].semantics(),
                    ),
                ];
                let (rows, _) = write(
                    AppearanceAuthoringBatch::new(
                        input.images(),
                        input.samplers(),
                        input.textures(),
                        &bindings,
                        &materials,
                    ),
                    snapshots,
                );
                assert!(matches!(relation_error(&rows),
                    AppearanceAuthoringSemanticError::InvalidMaterialBindingSemantics {
                        material: 1,
                        source: AppearanceBuildError::ConflictingBindingRoles {
                            first_index: 0, first_role, duplicate_index: 1, duplicate_role,
                        },
                    } if first_role == roles[0] && duplicate_role == roles[1]));
            }
        }
    });
}

#[test]
fn each_binding_cross_field_error_is_rejected_at_its_actual_global_write_index() {
    with_input(|input, snapshots| {
        for case in 0..4 {
            let key = TextureSourceKey::try_new("source:descriptive").unwrap();
            let invalid = TextureBindingSemantics::new(
                TextureRole::BaseColor,
                u16::MAX,
                if case == 1 {
                    TextureChannelSwizzle::RED
                } else {
                    TextureChannelSwizzle::RGBA
                },
                if case == 0 {
                    ColorInterpretation::Data
                } else {
                    ColorInterpretation::SrgbColor
                },
                TextureTransform::IDENTITY,
                TextureStrength::try_new(if case == 2 { 2.0 } else { 1.0 }).unwrap(),
                if case == 3 {
                    TextureBlendOperation::Add
                } else {
                    TextureBlendOperation::Replace
                },
                Some(&key),
            );
            let bindings = [
                input.bindings()[0],
                MaterialBindingAuthoring::new(TextureLocalId::new(0), invalid),
            ];
            let materials = [MaterialAuthoring::new(
                AuthoringRange::new(0, 2),
                input.materials()[0].semantics(),
            )];
            let construction = AppearanceConstruction::measure(
                AppearanceAuthoringBatch::new(
                    input.images(),
                    input.samplers(),
                    input.textures(),
                    &bindings,
                    &materials,
                ),
                snapshots,
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            )
            .expect("measurement must not grant or reject per-binding role semantics");
            let mut control = WriteControl::default();
            let result = construction.build_rows(&mut control);
            match result {
                Err(AppearanceStorageBuildError::Semantic(
                    AppearanceAuthoringSemanticError::InvalidBindingSemantics {
                        binding: 1,
                        source,
                    },
                )) => match (case, source) {
                    (
                        0,
                        AppearanceBuildError::IncompatibleColorInterpretation {
                            role: TextureRole::BaseColor,
                            ..
                        },
                    )
                    | (
                        1,
                        AppearanceBuildError::IncompatibleChannelCount {
                            role: TextureRole::BaseColor,
                            ..
                        },
                    )
                    | (
                        2,
                        AppearanceBuildError::IncompatibleStrength {
                            role: TextureRole::BaseColor,
                            ..
                        },
                    )
                    | (
                        3,
                        AppearanceBuildError::BuiltInRoleRequiresReplace {
                            role: TextureRole::BaseColor,
                        },
                    ) => {}
                    other => panic!("wrong binding semantic cause: {other:?}"),
                },
                _ => panic!("binding error must remain a typed actual-write rejection"),
            }
            assert_eq!(control.completed, 2 + 1 + 2 + 2);
        }
    });
}

#[test]
fn actual_writes_preserve_complete_binding_closed_values_and_unbounded_uv_set_identity() {
    with_input(|input, snapshots| {
        let transform = TextureTransform::try_new(
            Vec2::new(-0.0, f32::from_bits(1)),
            -0.0,
            Vec2::new(-2.0, 0.0),
        )
        .unwrap();
        let semantics = TextureBindingSemantics::new(
            TextureRole::Displacement,
            u16::MAX,
            TextureChannelSwizzle::RED,
            ColorInterpretation::Data,
            transform,
            TextureStrength::try_new(-0.0).unwrap(),
            TextureBlendOperation::Replace,
            None,
        );
        let bindings = [MaterialBindingAuthoring::new(
            TextureLocalId::new(0),
            semantics,
        )];
        let materials = [MaterialAuthoring::new(
            AuthoringRange::new(0, 1),
            input.materials()[0].semantics(),
        )];
        let (rows, _) = write(
            AppearanceAuthoringBatch::new(
                input.images(),
                input.samplers(),
                input.textures(),
                &bindings,
                &materials,
            ),
            snapshots,
        );
        let row = rows.bindings[0];
        assert_eq!(row.texture.0, 0);
        assert_eq!(row.role, TextureRole::Displacement);
        assert_eq!(row.uv_set, u16::MAX);
        assert_eq!(row.channels, TextureChannelSwizzle::RED);
        assert_eq!(row.color, ColorInterpretation::Data);
        assert_eq!(row.blend, TextureBlendOperation::Replace);
        assert!(row.source_key.is_none());
        assert_eq!(row.strength.get().to_bits(), (-0.0_f32).to_bits());
        assert_eq!(
            [
                row.transform.offset().x,
                row.transform.offset().y,
                row.transform.rotation_radians(),
                row.transform.scale().x,
                row.transform.scale().y,
            ]
            .map(f32::to_bits),
            [
                (-0.0_f32).to_bits(),
                1,
                (-0.0_f32).to_bits(),
                (-2.0_f32).to_bits(),
                0
            ]
        );
        assert!(matches!(
            rows.validate_relations(&mut RelationControl::default()),
            Ok(Ok(true))
        ));
    });
}

#[test]
fn material_factor_requirements_and_name_errors_belong_to_original_material_writes() {
    with_input(|input, snapshots| {
        let exact_name = "名".repeat(MAX_ENTITY_NAME_BYTES / 3) + "a";
        assert_eq!(exact_name.len(), MAX_ENTITY_NAME_BYTES);
        let too_long = String::from("\n") + &"x".repeat(MAX_ENTITY_NAME_BYTES);
        for case in 0..4 {
            let material = match case {
                0 => MaterialAuthoring::new(
                    AuthoringRange::new(2, 0),
                    MaterialSemantics::new(
                        ShadingModel::PbrMetallicRoughness,
                        AlphaMode::Opaque,
                        false,
                        MaterialFactors::empty(),
                    ),
                ),
                1 => input.materials()[1].with_name("invalid\nname"),
                2 => input.materials()[1].with_name(&too_long),
                _ => input.materials()[1].with_name(&exact_name),
            };
            let materials = [input.materials()[0], material, input.materials()[2]];
            let construction = AppearanceConstruction::measure(
                AppearanceAuthoringBatch::new(
                    input.images(),
                    input.samplers(),
                    input.textures(),
                    input.bindings(),
                    &materials,
                ),
                snapshots,
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            )
            .expect("measurement only reads material name length and numeric presence");
            let mut control = WriteControl::default();
            match (case, construction.build_rows(&mut control)) {
                (
                    0,
                    Err(AppearanceStorageBuildError::Semantic(
                        AppearanceAuthoringSemanticError::InvalidMaterialSemantics {
                            material: 1,
                            source:
                                AppearanceBuildError::MissingFactorGroup {
                                    shading: ShadingModel::PbrMetallicRoughness,
                                    required: MaterialFactorGroup::PbrMetallicRoughness,
                                },
                        },
                    )),
                ) => {}
                (
                    1,
                    Err(AppearanceStorageBuildError::Semantic(
                        AppearanceAuthoringSemanticError::InvalidMaterialName {
                            material: 1,
                            source: EntityNameError::ControlCharacter { offset: 7 },
                        },
                    )),
                ) => {}
                (
                    2,
                    Err(AppearanceStorageBuildError::Semantic(
                        AppearanceAuthoringSemanticError::InvalidMaterialName {
                            material: 1,
                            source: EntityNameError::TooLong { actual, maximum },
                        },
                    )),
                ) => {
                    assert_eq!(actual, MAX_ENTITY_NAME_BYTES + 1);
                    assert_eq!(maximum, MAX_ENTITY_NAME_BYTES);
                }
                (3, Ok((rows, _, _))) => {
                    let (payloads, _, _) = construction
                        .build_payloads(&mut WriteControl::default())
                        .unwrap();
                    assert_eq!(
                        rows.materials[1].name.unwrap().get(&payloads.text),
                        Some(exact_name.as_str())
                    );
                    continue;
                }
                _ => panic!("wrong actual material action outcome for case {case}"),
            }
            assert_eq!(control.completed, 2 + 1 + 2 + 3 + 2);
        }
    });
}

#[test]
fn target_bounds_are_checked_by_relations_with_original_global_source_indices() {
    with_input(|input, snapshots| {
        for invalid in 0..3 {
            for wide in [false, true] {
                let image = if invalid == 0 {
                    if wide { u32::MAX } else { 2 }
                } else {
                    1
                };
                let sampler = if invalid == 1 {
                    if wide { u32::MAX } else { 1 }
                } else {
                    0
                };
                let texture = if invalid == 2 {
                    if wide { u32::MAX } else { 2 }
                } else {
                    1
                };
                let textures = [
                    input.textures()[0],
                    TextureAuthoring::new(ImageLocalId::new(image), SamplerLocalId::new(sampler)),
                ];
                let bindings = [
                    input.bindings()[0],
                    MaterialBindingAuthoring::new(
                        TextureLocalId::new(texture),
                        input.bindings()[1].semantics(),
                    ),
                ];
                let materials = [
                    MaterialAuthoring::new(
                        AuthoringRange::new(0, 1),
                        input.materials()[0].semantics(),
                    ),
                    MaterialAuthoring::new(
                        AuthoringRange::new(1, 1),
                        input.materials()[1].semantics(),
                    ),
                ];
                let (rows, _) = write(
                    AppearanceAuthoringBatch::new(
                        input.images(),
                        input.samplers(),
                        &textures,
                        &bindings,
                        &materials,
                    ),
                    snapshots,
                );
                match (invalid, relation_error(&rows)) {
                    (
                        0,
                        AppearanceAuthoringSemanticError::TextureImageOutOfRange {
                            texture: 1,
                            image: actual,
                            image_count: 2,
                        },
                    ) => assert_eq!(actual, image),
                    (
                        1,
                        AppearanceAuthoringSemanticError::TextureSamplerOutOfRange {
                            texture: 1,
                            sampler: actual,
                            sampler_count: 1,
                        },
                    ) => assert_eq!(actual, sampler),
                    (
                        2,
                        AppearanceAuthoringSemanticError::BindingTextureOutOfRange {
                            binding: 1,
                            texture: actual,
                            texture_count: 2,
                        },
                    ) => assert_eq!(actual, texture),
                    other => panic!("wrong original relation coordinate: {other:?}"),
                }
            }
        }
    });
}

#[test]
#[allow(
    clippy::result_large_err,
    reason = "real owner admission failures retain their original inline construction rejection"
)]
fn retained_appearance_keeps_two_independent_physical_owners_and_releases_each_on_drop() {
    let factory = PhysicalStorageAccountFactory::try_new(
        PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
    )
    .unwrap();
    let mut owner_counts = None;
    for payload_first in [false, true] {
        let account = physical_account(&factory, 256);
        let counts = with_retained_execution(&account, |execution| {
            let baseline = account.snapshot();
            let storage = with_input(|input, snapshots| {
                let construction = AppearanceConstruction::measure(
                    input,
                    snapshots,
                    SceneValidationLimits::default(),
                    &mut TestControl::default(),
                )
                .unwrap();
                retain_appearance(execution, construction)
            })?;
            // Source byte owners and the snapshot table have already left scope.
            assert_eq!(
                storage.payloads.as_ref().image_bytes,
                [0, 255, 2, 0, 255, 2]
            );
            assert_eq!(
                storage.payloads.as_ref().text,
                "image/pngsrc:αsrc:α材".as_bytes()
            );
            assert!(matches!(
                storage
                    .rows
                    .as_ref()
                    .validate_relations(&mut RelationControl::default()),
                Ok(Ok(true))
            ));
            let complete = account.snapshot();
            let AppearanceStorage { rows, payloads } = storage;
            let (row_allocations, payload_allocations) = if payload_first {
                drop(payloads);
                let remaining = account.snapshot();
                assert!(remaining.live_retained_bytes() > baseline.live_retained_bytes());
                assert!(remaining.live_retained_bytes() < complete.live_retained_bytes());
                assert_eq!(rows.as_ref().images.len(), 2);
                let counts = (
                    remaining.live_retained_allocations() - baseline.live_retained_allocations(),
                    complete.live_retained_allocations() - remaining.live_retained_allocations(),
                );
                drop(rows);
                counts
            } else {
                drop(rows);
                let remaining = account.snapshot();
                assert!(remaining.live_retained_bytes() > baseline.live_retained_bytes());
                assert!(remaining.live_retained_bytes() < complete.live_retained_bytes());
                assert_eq!(payloads.as_ref().image_bytes, [0, 255, 2, 0, 255, 2]);
                let counts = (
                    complete.live_retained_allocations() - remaining.live_retained_allocations(),
                    remaining.live_retained_allocations() - baseline.live_retained_allocations(),
                );
                drop(payloads);
                counts
            };
            assert!(row_allocations > 0 && payload_allocations > 0);
            assert_eq!(
                account.snapshot().live_retained_bytes(),
                baseline.live_retained_bytes()
            );
            assert_eq!(
                account.snapshot().live_retained_allocations(),
                baseline.live_retained_allocations()
            );
            Ok((
                baseline.live_retained_allocations(),
                row_allocations,
                payload_allocations,
            ))
        })
        .unwrap();
        if let Some(expected) = owner_counts {
            assert_eq!(counts, expected);
        } else {
            owner_counts = Some(counts);
        }
        assert!(!account.snapshot().poisoned());
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
    }

    let (startup, rows, payloads) = owner_counts.unwrap();
    for (maximum, rows_completed) in [
        (startup + rows - 1, false),
        (startup + rows + payloads - 1, true),
    ] {
        let account = physical_account(&factory, maximum);
        let result: Result<(), _> = with_retained_execution(&account, |execution| {
            let baseline = account.snapshot();
            let result = with_input(|input, snapshots| {
                let construction = AppearanceConstruction::measure(
                    input,
                    snapshots,
                    SceneValidationLimits::default(),
                    &mut TestControl::default(),
                )
                .unwrap();
                retain_appearance(execution, construction)
            });
            let error = result
                .err()
                .expect("the selected real owner's physical admission must fail");
            assert!(error.runtime_error().is_some());
            assert!(!error.is_authoring_rejection());
            assert!(!error.is_draft_built());
            let released = account.snapshot();
            assert_eq!(
                released.live_retained_bytes(),
                baseline.live_retained_bytes()
            );
            assert_eq!(
                released.live_retained_allocations(),
                baseline.live_retained_allocations()
            );
            assert_eq!(
                released.total_admitted_retained_allocations()
                    > baseline.total_admitted_retained_allocations(),
                rows_completed,
                "payload admission failure must release the already completed row owner",
            );
            Err(error)
        });
        assert!(result.is_err());
        assert!(!account.snapshot().poisoned());
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
    }
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
#[allow(
    clippy::result_large_err,
    reason = "the real writer test preserves its original bounded inline construction rejection"
)]
fn retained_local_semantic_failure_releases_its_owner_without_claiming_complete_tables() {
    let factory = PhysicalStorageAccountFactory::try_new(
        PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
    )
    .unwrap();
    let account = physical_account(&factory, 256);
    let result: Result<(), _> = with_retained_execution(&account, |execution| {
        let baseline = account.snapshot();
        let result = with_input(|input, snapshots| {
            let materials = [
                input.materials()[0],
                input.materials()[1],
                input.materials()[2].with_name("bad\nname"),
            ];
            let construction = AppearanceConstruction::measure(
                AppearanceAuthoringBatch::new(
                    input.images(),
                    input.samplers(),
                    input.textures(),
                    input.bindings(),
                    &materials,
                ),
                snapshots,
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            )
            .expect("local name semantics are checked by the actual writer");
            retain_appearance(execution, construction)
        });
        let error = result
            .err()
            .expect("the actual material write must reject the source name");
        assert!(error.is_authoring_rejection());
        assert_eq!(error.stable_code(), 0x5343_1102);
        assert!(!error.is_draft_built());
        assert!(error.runtime_error().is_none());
        assert_eq!(
            account.snapshot().live_retained_bytes(),
            baseline.live_retained_bytes()
        );
        assert_eq!(
            account.snapshot().live_retained_allocations(),
            baseline.live_retained_allocations()
        );
        Err(error)
    });
    assert!(result.is_err());
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}
