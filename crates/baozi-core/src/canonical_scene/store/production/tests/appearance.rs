//! Source-bound measurement, actual writers, and destination appearance relations.

use std::panic::{AssertUnwindSafe, catch_unwind};

use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, StoreExecutionPolicy,
};
use baozi_operation::{
    CounterClass, DimensionPolicy, FinalProgress, LedgerCause, LedgerLimits, OperationControl,
    StorePreparationFailureClass, StoreRuntimeError, StoreTerminalCause,
};

use crate::appearance::{
    AlphaMode, AppearanceBuildError, ClearcoatFactors, ColorInterpretation, EmissionFactors,
    LegacyMaterialFactors, MaterialFactorGroup, MaterialFactors, MaterialSemantics,
    PbrMetallicRoughnessFactors, PbrSpecularGlossinessFactors, ShadingModel, SheenFactors,
    TextureBindingSemantics, TextureBlendOperation, TextureChannel, TextureChannelSwizzle,
    TextureRole, TextureSourceKey, TextureStrength, TextureTransform, ThicknessFactors,
    TransmissionFactors,
};
use crate::canonical_scene::store::construction::node_scene::SceneConstructionRejection;
use crate::canonical_scene::store::construction::node_scene::appearance::retain_appearance;
use crate::canonical_scene::store::construction::{
    SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit, TestDimension,
};
use crate::canonical_scene::store::typed_storage::appearance::build::{
    AppearanceStorageBuildError, AppearanceStoragePlan, validate_encoded_payload_limit,
};
use crate::canonical_scene::store::typed_storage::appearance::construction::AppearanceConstruction;
use crate::canonical_scene::store::typed_storage::appearance::error::{
    AppearanceAuthoringFailure, AppearanceAuthoringLimit, AppearanceAuthoringSemanticError,
};
use crate::canonical_scene::store::typed_storage::appearance::{
    AppearancePayloads, AppearanceRows, AppearanceStorage, StoredBinding, StoredImage,
    StoredMaterial, StoredSampler, StoredTexture,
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

    fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        if bytes == 0 {
            return Ok(action());
        }
        for _ in 1..bytes {
            self.run_unit(|| ())?;
            self.strings += 1;
        }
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
    let (rows, _) = construction
        .build_rows(&mut WriteControl::default())
        .unwrap();
    let (payloads, _) = construction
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

type AppearanceOperation = DirectStoreOperation<
    SceneConstructionOwner,
    SceneConstructionPhase,
    SceneConstructionUnit,
    TestDimension,
>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum RetainedDimension {
    Work,
    Scratch,
    Retained,
    Text,
}

type RetainedAppearanceOperation = DirectStoreOperation<
    SceneConstructionOwner,
    SceneConstructionPhase,
    SceneConstructionUnit,
    RetainedDimension,
>;

fn retained_operation(
    control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
    [work, scratch, retained, text]: [u64; 4],
) -> RetainedAppearanceOperation {
    let limits = LedgerLimits::new(
        u64::MAX,
        [
            (
                RetainedDimension::Work,
                DimensionPolicy::counter(work, work),
            ),
            (
                RetainedDimension::Scratch,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, scratch),
            ),
            (
                RetainedDimension::Retained,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, retained),
            ),
            (
                RetainedDimension::Text,
                DimensionPolicy::counter(text, text),
            ),
        ]
        .into_iter(),
    )
    .unwrap();
    RetainedAppearanceOperation::try_new(
        control,
        limits,
        StoreExecutionPolicy {
            work_dimension: RetainedDimension::Work as usize,
            scratch_dimension: RetainedDimension::Scratch as usize,
            retained_dimension: RetainedDimension::Retained as usize,
            semantic_bytes_dimension: Some(RetainedDimension::Text as usize),
        },
    )
    .unwrap()
}

fn retained_state(
    operation: &mut RetainedAppearanceOperation,
    dimension: RetainedDimension,
) -> (u64, u64, u64) {
    operation
        .with_exclusive_execution::<_, StoreRuntimeError<RetainedDimension>>(|execution| {
            let state = execution.dimension_state(dimension as usize)?;
            Ok((state.attempted(), state.consumed(), state.live_bytes()))
        })
        .unwrap()
}

fn appearance_backing_bytes(storage: &AppearanceStorage) -> (u64, u64) {
    use std::mem::size_of;

    let rows = &storage.rows;
    let payloads = &storage.payloads;
    (
        (rows.images.capacity() * size_of::<StoredImage>()
            + rows.samplers.capacity() * size_of::<StoredSampler>()
            + rows.textures.capacity() * size_of::<StoredTexture>()
            + rows.bindings.capacity() * size_of::<StoredBinding>()
            + rows.materials.capacity() * size_of::<StoredMaterial>()) as u64,
        (payloads.image_bytes.capacity() + payloads.text.capacity()) as u64,
    )
}

#[allow(
    clippy::result_large_err,
    reason = "the invocation harness preserves the bounded original construction rejection inline"
)]
fn with_direct_execution<R>(
    maximum: u64,
    action: impl FnOnce(
        &mut AppearanceOperation,
    ) -> Result<R, SceneConstructionRejection<TestDimension>>,
) -> Result<R, SceneConstructionRejection<TestDimension>> {
    let dimension: usize = 0;
    let limits = LedgerLimits::new(
        maximum,
        [(
            TestDimension::SceneOutput,
            DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, maximum),
        )]
        .into_iter(),
    )
    .unwrap();
    let policy = StoreExecutionPolicy {
        work_dimension: dimension,
        scratch_dimension: dimension,
        retained_dimension: dimension,
        semantic_bytes_dimension: None,
    };
    let mut operation =
        AppearanceOperation::try_new(OperationControl::default(), limits, policy).unwrap();

    let result = action(&mut operation);
    // Every test releases the actual appearance owners before closing the operation.

    let requested = result.as_ref().err().map(|error| error.stable_code());
    let finished = operation
        .finish_without_output(
            requested,
            FinalProgress::new(
                SceneConstructionPhase::Publication,
                SceneConstructionUnit::Scene,
                1,
            ),
        )
        .unwrap();
    assert!(finished.output.is_none());
    assert!(finished.control_cause.is_none());

    assert_eq!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(_)),
        requested.is_some(),
    );

    result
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
        assert_eq!(control.work, 8);
        assert_eq!(construction.scratch_bytes(), 0);
        assert_eq!(control.reserves, 0);
        assert_eq!(control.resizes, 0);
        assert_eq!(control.current_bytes.get(), 0);
        let expected = (std::mem::size_of::<AppearanceRows>()
            + std::mem::size_of::<AppearancePayloads>()
            + 2 * std::mem::size_of::<StoredImage>()
            + std::mem::size_of::<
                crate::canonical_scene::store::typed_storage::appearance::StoredSampler,
            >()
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
        let ((rows, row_bytes), (payloads, payload_bytes)) = written.unwrap();
        assert_eq!(rows_control.completed, 11);
        assert_eq!(rows_control.strings, 0);
        assert_eq!(payload_control.completed, 8 + 6 + 24);
        assert_eq!(payload_control.strings, 24);
        assert_eq!(
            rows_control.completed + payload_control.completed,
            construction.storage_plan().work().unwrap()
        );
        assert_eq!(row_bytes + payload_bytes, allocation.bytes_current as u64);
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
    assert_eq!(rows.samplers.len(), 1);
    assert_eq!(rows.samplers[0].state, SamplerState::CANONICAL_DEFAULT);
    assert!(!rows.samplers[0].implicit_default);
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
        let exact = SceneValidationLimits::default()
            .with_max_entities(11)
            .with_max_edges(10)
            .with_max_references(10)
            .with_max_payload_cells(58)
            .with_max_canonical_bytes(bytes)
            .with_max_scratch_bytes(0);
        let construction =
            AppearanceConstruction::measure(input, snapshots, exact, &mut TestControl::default())
                .unwrap();
        assert_eq!(construction.storage_plan().work().unwrap(), 49);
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
    let expected_bytes = (std::mem::size_of::<AppearanceRows>()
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
            let (rows, _) = construction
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
fn empty_appearance_has_zero_writer_work_and_one_actual_relation_action() {
    let bytes =
        (std::mem::size_of::<AppearanceRows>() + std::mem::size_of::<AppearancePayloads>()) as u64;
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
        assert_eq!(construction.storage_plan().work().unwrap(), 0);
        assert_eq!(construction.scratch_bytes(), 0);
        let (rows, _) = construction
            .build_rows(&mut WriteControl::default())
            .unwrap();
        let (payloads, _) = construction
            .build_payloads(&mut WriteControl::default())
            .unwrap();
        assert!(rows.images.is_empty() && rows.samplers.is_empty() && rows.textures.is_empty());
        assert!(rows.bindings.is_empty() && rows.materials.is_empty());
        assert!(payloads.image_bytes.is_empty() && payloads.text.is_empty());
        let mut relations = RelationControl::default();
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
    let mut control = TestControl::default();
    assert!(matches!(
        AppearanceConstruction::measure(
            input,
            ResourceSnapshotAuthoringTable::empty(),
            SceneValidationLimits::default().with_max_entities(0),
            &mut control,
        ),
        Err(AppearanceAuthoringFailure::Semantic(
            AppearanceAuthoringSemanticError::LimitExceeded { .. }
        ))
    ));
    assert_eq!(control.work, 0);
    assert_eq!(control.reserves, 0);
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
            SceneValidationLimits::default(),
            &mut control,
        )
        .expect("opaque contents contribute copy work, not a semantic byte scan");
        assert_eq!(control.work, 1);
        assert_eq!(construction.storage_plan().work().unwrap(), size as u64 + 2);
        assert_eq!(construction.semantic_cell_count(), size as u64);
        let mut rows_control = WriteControl::default();
        construction.build_rows(&mut rows_control).unwrap();
        assert_eq!(rows_control.completed, 1);
        let mut payload_control = WriteControl::default();
        let (payloads, _) = construction.build_payloads(&mut payload_control).unwrap();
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
                                let (rows, _) = construction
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
    let mut baseline = RelationControl::default();
    assert!(matches!(
        rows.validate_relations(&mut baseline),
        Ok(Ok(true))
    ));
    let work = baseline.completed;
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
                (3, Ok((rows, _))) => {
                    let (payloads, _) = construction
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
fn retained_appearance_keeps_one_pending_root_and_refunds_actual_bytes_after_drop() {
    fn live_bytes(operation: &mut AppearanceOperation) -> u64 {
        operation
            .with_exclusive_execution::<_, baozi_operation::StoreRuntimeError<TestDimension>>(
                |runtime| runtime.dimension_state(0).map(|state| state.live_bytes()),
            )
            .unwrap()
    }
    let (startup, rows, payloads) = with_direct_execution(u64::MAX, |operation| {
        let baseline = live_bytes(operation);
        let storage = with_input(|input, snapshots| {
            let construction = AppearanceConstruction::measure(
                input,
                snapshots,
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            )
            .unwrap();
            operation.with_output_execution(|execution| {
                execution.with_output_storage(|storage| retain_appearance(storage, construction))
            })
        })?;
        let (row_bytes, payload_bytes) = appearance_backing_bytes(storage.as_ref());
        assert_eq!(
            storage.as_ref().payloads.image_bytes,
            [0, 255, 2, 0, 255, 2]
        );
        assert_eq!(
            storage.as_ref().payloads.text,
            "image/pngsrc:αsrc:α材".as_bytes()
        );
        assert!(matches!(
            storage
                .as_ref()
                .rows
                .validate_relations(&mut RelationControl::default()),
            Ok(Ok(true))
        ));
        assert!(row_bytes > 0 && payload_bytes > 0);
        assert_eq!(live_bytes(operation), baseline + row_bytes + payload_bytes);
        drop(storage);
        assert_eq!(live_bytes(operation), baseline);
        Ok((baseline, row_bytes, payload_bytes))
    })
    .unwrap();
    for maximum in [startup + rows - 1, startup + rows + payloads - 1] {
        let result: Result<(), _> = with_direct_execution(maximum, |operation| {
            let result = with_input(|input, snapshots| {
                let construction = AppearanceConstruction::measure(
                    input,
                    snapshots,
                    SceneValidationLimits::default(),
                    &mut TestControl::default(),
                )
                .unwrap();
                operation.with_output_execution(|execution| {
                    execution
                        .with_output_storage(|storage| retain_appearance(storage, construction))
                })
            });
            let error = result
                .err()
                .expect("the complete output must fit its invocation byte budget");
            assert!(error.runtime_error().is_some());
            assert!(!error.is_authoring_rejection());
            assert!(!error.is_draft_built());
            Err(error)
        });
        assert!(result.is_err());
    }

    use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
        finish_output, fixture_operation,
    };
    for payload_first in [false, true] {
        let allocations = allocation_counter::measure(|| {
            let mut operation = fixture_operation();
            let storage = with_input(|input, snapshots| {
                let construction = AppearanceConstruction::measure(
                    input,
                    snapshots,
                    SceneValidationLimits::default(),
                    &mut TestControl::default(),
                )
                .unwrap();
                operation
                    .with_output_execution(|execution| {
                        execution
                            .with_output_storage(|storage| retain_appearance(storage, construction))
                    })
                    .unwrap()
            });
            let AppearanceStorage { rows, payloads } = finish_output(operation, storage);
            if payload_first {
                drop(payloads);
                assert_eq!(rows.images.len(), 2);
                drop(rows);
            } else {
                drop(rows);
                assert_eq!(payloads.image_bytes, [0, 255, 2, 0, 255, 2]);
                drop(payloads);
            }
        });
        assert!(allocations.count_total > 0);
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
    }
}

#[test]
#[allow(
    clippy::result_large_err,
    reason = "the real writer test preserves its original bounded inline construction rejection"
)]
fn retained_local_semantic_failure_releases_its_owner_without_claiming_complete_tables() {
    let result: Result<(), _> = with_direct_execution(u64::MAX, |operation| {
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
            operation.with_output_execution(|execution| {
                execution.with_output_storage(|storage| retain_appearance(storage, construction))
            })
        });
        let error = result
            .err()
            .expect("the actual material write must reject the source name");
        assert!(error.is_authoring_rejection());
        assert_eq!(error.stable_code(), 0x5343_1102);
        assert!(!error.is_draft_built());
        assert!(error.runtime_error().is_none());

        Err(error)
    });
    assert!(result.is_err());
}

#[test]
#[allow(
    clippy::result_large_err,
    reason = "real retained admission preserves the original inline runtime cause"
)]
fn retained_combined_admission_is_exact_and_rejects_before_allocation() {
    with_input(|input, snapshots| {
        let construction = AppearanceConstruction::measure(
            input,
            snapshots,
            SceneValidationLimits::default(),
            &mut TestControl::default(),
        )
        .unwrap();
        let shape = construction.storage_plan();
        assert_eq!(shape.rows_work().unwrap(), 11);
        assert_eq!(shape.payload_work().unwrap(), 38);
        assert_eq!(shape.name_bytes(), 24);
        let envelope: u64 = shape
            .rows_capacities()
            .unwrap()
            .into_iter()
            .chain(shape.payload_capacities().unwrap())
            .map(|capacity| capacity.envelope_delta_bytes().unwrap())
            .sum();

        for (work, text, retained) in [
            (49, 24, envelope),
            (48, 24, envelope),
            (49, 23, envelope),
            (49, 24, envelope - 1),
        ] {
            let construction = AppearanceConstruction::measure(
                input,
                snapshots,
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            )
            .unwrap();
            let mut operation =
                retained_operation(OperationControl::default(), [work, 8, retained, text]);
            let existing = operation
                .with_exclusive_execution::<_, StoreRuntimeError<RetainedDimension>>(|execution| {
                    execution.allocate_bytes(RetainedDimension::Scratch as usize, 8)
                })
                .unwrap();
            assert_eq!(existing.as_ref().capacity(), 8);
            let mut completed = u64::MAX;
            let mut requested = None;
            let allocations = allocation_counter::measure(|| {
                let result = operation.with_output_execution(|execution| {
                    let result = execution
                        .with_output_storage(|storage| retain_appearance(storage, construction));
                    completed = execution.consumed_work().unwrap();
                    result
                });
                match result {
                    Ok(storage) => {
                        assert_eq!((work, text), (49, 24));
                        assert_eq!(retained, envelope);
                        assert_eq!(completed, 49);
                        assert_eq!(
                            storage.as_ref().payloads.text,
                            "image/pngsrc:αsrc:α材".as_bytes()
                        );
                        let (rows, payloads) = appearance_backing_bytes(storage.as_ref());
                        assert_eq!(
                            retained_state(&mut operation, RetainedDimension::Work),
                            (49, 49, 0)
                        );
                        assert_eq!(
                            retained_state(&mut operation, RetainedDimension::Text),
                            (24, 24, 0)
                        );
                        assert_eq!(
                            retained_state(&mut operation, RetainedDimension::Scratch),
                            (0, 0, 8)
                        );
                        assert_eq!(
                            retained_state(&mut operation, RetainedDimension::Retained),
                            (0, 0, rows + payloads)
                        );
                        drop(storage);
                        assert_eq!(
                            retained_state(&mut operation, RetainedDimension::Retained),
                            (0, 0, 0)
                        );
                    }
                    Err(error) => {
                        let (dimension, class, value, limit) = if text == 23 {
                            (RetainedDimension::Text, CounterClass::Attempted, 24, 23)
                        } else if retained < envelope {
                            (
                                RetainedDimension::Retained,
                                CounterClass::Live,
                                envelope,
                                retained,
                            )
                        } else {
                            (RetainedDimension::Work, CounterClass::Attempted, 49, 48)
                        };
                        assert_eq!(
                            error.runtime_error(),
                            Some(&StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
                                dimension,
                                class,
                                value,
                                limit,
                            }))
                        );
                        assert_eq!(completed, 0);
                        assert!(!error.is_authoring_rejection());
                        assert!(!error.is_draft_built());
                        requested = Some(error.stable_code());
                    }
                }
            });
            if requested.is_some() {
                assert_eq!(allocations.count_total, 0);
                assert_eq!(allocations.bytes_total, 0);
            }
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);
            assert_eq!(existing.as_ref().capacity(), 8);
            drop(existing);
            let finished = operation
                .finish_without_output(
                    requested,
                    FinalProgress::new(
                        SceneConstructionPhase::Publication,
                        SceneConstructionUnit::Scene,
                        1,
                    ),
                )
                .expect("the actual buffers and pending reservation must be released");
            assert!(finished.output.is_none());
            assert!(finished.control_cause.is_none());
            assert_eq!(
                finished.resources.attempted_work(),
                if text == 23 || retained < envelope {
                    0
                } else {
                    49
                }
            );
            assert_eq!(finished.resources.consumed_work(), completed);
            assert_eq!(finished.resources.peak_staging_bytes(), 8);
            assert_eq!(
                finished.resources.peak_live_bytes(),
                8 + if text == 23 || retained < envelope {
                    0
                } else {
                    envelope
                }
            );
            if requested.is_some() {
                assert!(matches!(
                    finished.terminal_cause,
                    StoreTerminalCause::Failure(cause)
                        if cause.class() == StorePreparationFailureClass::Ledger
                ));
            } else {
                assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
            }
        }
    });
}

#[test]
#[allow(
    clippy::result_large_err,
    reason = "independent byte ceilings retain their exact original ledger cause"
)]
fn retained_exact_final_bytes_and_one_short_keep_scratch_and_retained_independent() {
    use std::mem::size_of;

    with_input(|input, _| {
        let encoded = [0_u8, 255, 2, 7];
        let images = [ImageAuthoring::encoded(&encoded, Presence::Absent)];
        let textures = [TextureAuthoring::new(
            ImageLocalId::new(0),
            SamplerLocalId::new(0),
        )];
        let bindings = [MaterialBindingAuthoring::new(
            TextureLocalId::new(0),
            input.bindings()[1].semantics(),
        )];
        let materials =
            [
                MaterialAuthoring::new(AuthoringRange::new(0, 1), input.materials()[0].semantics())
                    .with_name("材a"),
            ];
        let batch = AppearanceAuthoringBatch::new(
            &images,
            input.samplers(),
            &textures,
            &bindings,
            &materials,
        );
        let construction = AppearanceConstruction::measure(
            batch,
            ResourceSnapshotAuthoringTable::empty(),
            SceneValidationLimits::default(),
            &mut TestControl::default(),
        )
        .unwrap();
        let shape = construction.storage_plan();
        assert_eq!(shape.row_counts(), [1; 5]);
        assert_eq!(shape.payload_counts(), [4, 4]);
        assert_eq!(shape.work().unwrap(), 16);
        let final_bytes = (size_of::<StoredImage>()
            + size_of::<StoredSampler>()
            + size_of::<StoredTexture>()
            + size_of::<StoredBinding>()
            + size_of::<StoredMaterial>()
            + 8) as u64;
        let envelope: u64 = shape
            .rows_capacities()
            .unwrap()
            .into_iter()
            .chain(shape.payload_capacities().unwrap())
            .map(|capacity| capacity.envelope_delta_bytes().unwrap())
            .sum();
        assert_eq!(envelope, final_bytes);

        for existing_dimension in [RetainedDimension::Scratch, RetainedDimension::Retained] {
            for one_short in [false, true] {
                let construction = AppearanceConstruction::measure(
                    batch,
                    ResourceSnapshotAuthoringTable::empty(),
                    SceneValidationLimits::default(),
                    &mut TestControl::default(),
                )
                .unwrap();
                let scratch = if existing_dimension == RetainedDimension::Scratch {
                    8
                } else {
                    0
                };
                let retained = 8 - scratch;
                let ceiling = retained + final_bytes - u64::from(one_short);
                let mut operation =
                    retained_operation(OperationControl::default(), [16, scratch, ceiling, 4]);
                let existing = operation
                    .with_exclusive_execution::<_, StoreRuntimeError<RetainedDimension>>(
                        |execution| execution.allocate_bytes(existing_dimension as usize, 8),
                    )
                    .unwrap();
                assert_eq!(existing.as_ref().capacity(), 8);
                let mut completed = u64::MAX;
                let mut requested = None;
                let allocations = allocation_counter::measure(|| {
                    let result = operation.with_output_execution(|execution| {
                        let result = execution.with_output_storage(|storage| {
                            retain_appearance(storage, construction)
                        });
                        completed = execution.consumed_work().unwrap();
                        result
                    });
                    match result {
                        Ok(storage) => {
                            assert!(!one_short);
                            let (rows, payloads) = appearance_backing_bytes(storage.as_ref());
                            assert_eq!(rows + payloads, final_bytes);
                            assert_eq!(storage.as_ref().payloads.image_bytes, encoded);
                            assert_eq!(storage.as_ref().payloads.text, "材a".as_bytes());
                            assert_eq!(
                                retained_state(&mut operation, RetainedDimension::Scratch),
                                (0, 0, scratch)
                            );
                            assert_eq!(
                                retained_state(&mut operation, RetainedDimension::Retained),
                                (0, 0, retained + final_bytes)
                            );
                            drop(storage);
                            assert_eq!(
                                retained_state(&mut operation, RetainedDimension::Retained),
                                (0, 0, retained)
                            );
                        }
                        Err(error) => {
                            assert!(one_short);
                            assert_eq!(
                                error.runtime_error(),
                                Some(&StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
                                    dimension: RetainedDimension::Retained,
                                    class: CounterClass::Live,
                                    value: retained + final_bytes,
                                    limit: ceiling,
                                }))
                            );
                            assert!(!error.is_authoring_rejection());
                            assert!(!error.is_draft_built());
                            requested = Some(error.stable_code());
                        }
                    }
                });
                assert_eq!(completed, if one_short { 0 } else { 16 });
                if one_short {
                    assert_eq!(allocations.count_total, 0);
                }
                assert_eq!(
                    allocations.bytes_total as u64,
                    if one_short { 0 } else { final_bytes }
                );
                assert_eq!(allocations.count_current, 0);
                assert_eq!(allocations.bytes_current, 0);
                assert_eq!(existing.as_ref().capacity(), 8);
                drop(existing);
                let finished = operation
                    .finish_without_output(
                        requested,
                        FinalProgress::new(
                            SceneConstructionPhase::Publication,
                            SceneConstructionUnit::Scene,
                            1,
                        ),
                    )
                    .expect("independent live reservations must leave no residue");
                assert!(finished.output.is_none());
                assert!(finished.control_cause.is_none());
                assert_eq!(finished.resources.attempted_work(), completed);
                assert_eq!(finished.resources.consumed_work(), completed);
                assert_eq!(finished.resources.peak_staging_bytes(), scratch);
                assert_eq!(
                    finished.resources.peak_live_bytes(),
                    8 + if one_short { 0 } else { final_bytes }
                );
                if one_short {
                    assert!(matches!(
                        finished.terminal_cause,
                        StoreTerminalCause::Failure(cause)
                            if cause.class() == StorePreparationFailureClass::Ledger
                    ));
                } else {
                    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
                }
            }
        }
    });
}

#[test]
#[allow(
    clippy::result_large_err,
    reason = "the real writer keeps both admission precedence and original semantic detail"
)]
fn retained_payload_budget_denial_precedes_invalid_rows_and_preserves_the_admitted_cause() {
    with_input(|input, snapshots| {
        let materials = [
            input.materials()[0],
            input.materials()[1],
            input.materials()[2].with_name("bad\nname"),
        ];
        let batch = AppearanceAuthoringBatch::new(
            input.images(),
            input.samplers(),
            input.textures(),
            input.bindings(),
            &materials,
        );
        for (work, text) in [(56, 32), (57, 31), (57, 32)] {
            let construction = AppearanceConstruction::measure(
                batch,
                snapshots,
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            )
            .expect("the actual row writer owns local material name validation");
            assert_eq!(construction.storage_plan().rows_work().unwrap(), 11);
            assert_eq!(construction.storage_plan().payload_work().unwrap(), 46);
            assert_eq!(construction.storage_plan().name_bytes(), 32);
            let mut operation =
                retained_operation(OperationControl::default(), [work, 8, u64::MAX, text]);
            let existing = operation
                .with_exclusive_execution::<_, StoreRuntimeError<RetainedDimension>>(|execution| {
                    execution.allocate_bytes(RetainedDimension::Scratch as usize, 8)
                })
                .unwrap();
            let mut completed = u64::MAX;
            let mut requested = None;
            let allocations = allocation_counter::measure(|| {
                let result = operation.with_output_execution(|execution| {
                    let result = execution
                        .with_output_storage(|storage| retain_appearance(storage, construction));
                    completed = execution.consumed_work().unwrap();
                    result
                });
                let error = result.err().expect("every case has a real rejection");
                assert!(!error.is_draft_built());
                if work == 56 || text == 31 {
                    let (dimension, value, limit) = if text == 31 {
                        (RetainedDimension::Text, 32, 31)
                    } else {
                        (RetainedDimension::Work, 57, 56)
                    };
                    assert_eq!(
                        error.runtime_error(),
                        Some(&StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
                            dimension,
                            class: CounterClass::Attempted,
                            value,
                            limit,
                        }))
                    );
                    assert!(!error.is_authoring_rejection());
                    assert!(error.scene_validation_error().is_none());
                    assert_eq!(completed, 0);
                } else {
                    assert!(error.is_authoring_rejection());
                    assert!(error.runtime_error().is_none());
                    assert!(matches!(
                        error.scene_validation_error(),
                        Some(crate::SceneValidationError::InvalidMaterialName {
                            material: 2,
                            source: EntityNameError::ControlCharacter { offset: 3 },
                        })
                    ));
                    assert_eq!(completed, 11);
                }
                requested = Some(error.stable_code());
            });
            if work == 57 && text == 32 {
                assert!(allocations.count_total > 0);
            } else {
                assert_eq!(allocations.count_total, 0);
                assert_eq!(allocations.bytes_total, 0);
            }
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);
            assert_eq!(existing.as_ref().capacity(), 8);
            drop(existing);
            let finished = operation
                .finish_output::<(), u64>(
                    None,
                    requested,
                    FinalProgress::new(
                        SceneConstructionPhase::Publication,
                        SceneConstructionUnit::Scene,
                        1,
                    ),
                    || panic!("a rejected appearance cannot reserve a publication generation"),
                )
                .expect("the first cause must survive complete pending-root cleanup");
            assert!(finished.output.is_none());
            assert!(finished.control_cause.is_none());
            assert_eq!(
                finished.resources.attempted_work(),
                if text == 31 { 0 } else { 57 }
            );
            assert_eq!(finished.resources.consumed_work(), completed);
            match finished.terminal_cause {
                StoreTerminalCause::Failure(cause) if work == 57 && text == 32 => {
                    assert_eq!(cause.class(), StorePreparationFailureClass::Requested);
                    assert_eq!(Some(cause.code()), requested);
                }
                StoreTerminalCause::Failure(cause) => {
                    assert_eq!(cause.class(), StorePreparationFailureClass::Ledger);
                }
                StoreTerminalCause::Success => panic!("the actual first rejection must survive"),
            }
        }
    });
}

#[test]
#[allow(
    clippy::result_large_err,
    reason = "actual retained payload interruption preserves its original typed control cause"
)]
fn retained_long_payload_cancellation_and_signal_unwind_release_completed_rows_and_partial_pools() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use baozi_operation::{CancellationOrigin, CancellationSignal, ControlCause};

    struct PayloadSignal {
        polls: Arc<AtomicUsize>,
        at: Arc<AtomicUsize>,
        unwind: bool,
    }

    impl CancellationSignal for PayloadSignal {
        fn is_cancelled(&self) -> bool {
            let poll = self.polls.fetch_add(1, Ordering::SeqCst) + 1;
            if poll < self.at.load(Ordering::SeqCst) {
                return false;
            }
            if self.unwind {
                std::panic::resume_unwind(Box::new("appearance payload poll panicked"));
            }
            true
        }
    }

    with_input(|input, snapshots| {
        let encoded = vec![7_u8; baozi_operation::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS * 4];
        let media = ExtensionMediaType::new("image/png").unwrap();
        let images = [
            ImageAuthoring::encoded(&encoded, Presence::Present(&media)),
            input.images()[1],
        ];
        let batch = AppearanceAuthoringBatch::new(
            &images,
            input.samplers(),
            input.textures(),
            input.bindings(),
            input.materials(),
        );
        let work = 11 + 8 + encoded.len() as u64 + 3 + 24;
        for unwind in [false, true] {
            let construction = AppearanceConstruction::measure(
                batch,
                snapshots,
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            )
            .unwrap();
            let shape = construction.storage_plan();
            assert_eq!(shape.rows_work().unwrap(), 11);
            assert_eq!(shape.work().unwrap(), work);
            let envelope: u64 = shape
                .rows_capacities()
                .unwrap()
                .into_iter()
                .chain(shape.payload_capacities().unwrap())
                .map(|capacity| capacity.envelope_delta_bytes().unwrap())
                .sum();
            let polls = Arc::new(AtomicUsize::new(0));
            let at = Arc::new(AtomicUsize::new(usize::MAX));
            let allocations = allocation_counter::measure(|| {
                let mut operation = retained_operation(
                    OperationControl::default().with_cancellation(PayloadSignal {
                        polls: Arc::clone(&polls),
                        at: Arc::clone(&at),
                        unwind,
                    }),
                    [u64::MAX, 8, u64::MAX, u64::MAX],
                );
                let existing = operation
                    .with_exclusive_execution::<_, StoreRuntimeError<RetainedDimension>>(
                        |execution| {
                            execution.allocate_bytes(RetainedDimension::Scratch as usize, 8)
                        },
                    )
                    .unwrap();
                at.store(polls.load(Ordering::SeqCst) + 3, Ordering::SeqCst);
                let mut completed = u64::MAX;
                let error = operation
                    .with_output_execution(|execution| {
                        let result = execution.with_output_storage(|storage| {
                            retain_appearance(storage, construction)
                        });
                        completed = execution.consumed_work().unwrap();
                        result
                    })
                    .err()
                    .expect("the real payload writer must reach the armed signal");
                let cause = if unwind {
                    ControlCause::CancellationSignalPanicked
                } else {
                    ControlCause::Cancelled {
                        origin: CancellationOrigin::Signal,
                    }
                };
                assert_eq!(
                    error.runtime_error(),
                    Some(&StoreRuntimeError::Control(cause.clone()))
                );
                assert!(!error.is_authoring_rejection());
                assert!(!error.is_draft_built());
                assert_eq!(
                    completed,
                    baozi_operation::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS as u64,
                    "two admission checkpoints precede the first payload work checkpoint"
                );
                assert_eq!(existing.as_ref().capacity(), 8);
                drop(existing);
                let finished = operation
                    .finish_output::<(), u64>(
                        None,
                        Some(error.stable_code()),
                        FinalProgress::new(
                            SceneConstructionPhase::Publication,
                            SceneConstructionUnit::Scene,
                            1,
                        ),
                        || panic!("interrupted appearance cannot reserve a publication generation"),
                    )
                    .expect("completed rows, partial pools and their reservation must be gone");
                assert!(finished.output.is_none());
                assert_eq!(finished.control_cause, Some(cause));
                assert!(matches!(
                    finished.terminal_cause,
                    StoreTerminalCause::Failure(cause)
                        if cause.class() == StorePreparationFailureClass::Control
                ));
                assert_eq!(finished.resources.attempted_work(), work);
                assert_eq!(finished.resources.consumed_work(), completed);
                assert_eq!(finished.resources.peak_live_bytes(), 8 + envelope);
                assert_eq!(finished.resources.peak_staging_bytes(), 8);
            });
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);
        }
    });
}
