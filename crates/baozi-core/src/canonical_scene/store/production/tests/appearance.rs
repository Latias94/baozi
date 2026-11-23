//! Source-bound appearance measurement, checked writes, and retained admission.

use std::convert::Infallible;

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
    TextureRole, TextureSourceKey, TextureStrength, TextureStrengthRequirement, TextureTransform,
    ThicknessFactors, TransmissionFactors,
};
use crate::canonical_scene::store::construction::node_scene::SceneConstructionRejection;
use crate::canonical_scene::store::construction::node_scene::appearance::{
    measure_appearance, retain_appearance,
};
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
use crate::canonical_scene::store::typed_storage::build::TypedStorageBuildControl;
use crate::extension::ExtensionMediaType;
use crate::image::{MAX_ENCODED_IMAGE_BYTES, SamplerState};
use crate::math::{Color, Vec2, Vec3};
use crate::provenance::ResourceIdentity;

use super::super::{
    AppearanceAuthoringBatch, AuthoringRange, ImageAuthoring, ImageLocalId, MaterialAuthoring,
    MaterialBindingAuthoring, ObservedResourceAuthoring, Presence, ResourceIdentityLocalId,
    SamplerAuthoring, SamplerLocalId, SessionOpaqueReason, TextureAuthoring, TextureLocalId,
};
use super::{SceneValidationLimits, TestControl, TestControlError};

#[derive(Default)]
struct WriteControl {
    completed: u64,
    copied_bytes: u64,
}

impl TypedStorageBuildControl for WriteControl {
    type Error = Infallible;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        let value = action();
        self.completed += 1;
        Ok(value)
    }

    fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        let value = action();
        self.completed += u64::from(bytes);
        self.copied_bytes += u64::from(bytes);
        Ok(value)
    }
}

fn try_write(
    input: AppearanceAuthoringBatch<'_>,
    resources: &[ObservedResourceAuthoring<'_>],
    control: &mut WriteControl,
) -> Result<AppearanceStorage, AppearanceStorageBuildError<Infallible>> {
    let construction = AppearanceConstruction::measure(
        input,
        resources,
        SceneValidationLimits::default(),
        &mut TestControl::default(),
    )
    .expect("descriptor measurement must preserve this source shape");
    let capacities = construction.storage_plan().capacities().unwrap();
    construction
        .build(&capacities, control)
        .map(|(storage, _)| storage)
}

fn write(
    input: AppearanceAuthoringBatch<'_>,
    resources: &[ObservedResourceAuthoring<'_>],
) -> (AppearanceRows, AppearancePayloads) {
    let AppearanceStorage { rows, payloads } =
        try_write(input, resources, &mut WriteControl::default()).unwrap();
    (rows, payloads)
}

fn write_error(
    input: AppearanceAuthoringBatch<'_>,
    resources: &[ObservedResourceAuthoring<'_>],
    control: &mut WriteControl,
) -> AppearanceAuthoringSemanticError {
    match try_write(input, resources, control) {
        Err(AppearanceStorageBuildError::Semantic(error)) => error,
        Err(error) => panic!("unexpected storage error: {error:?}"),
        Ok(_) => panic!("the writer must retain the authored semantic error"),
    }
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
        &[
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
        ],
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
        &[(
            TestDimension::SceneOutput,
            DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, maximum),
        )],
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
    action: impl FnOnce(AppearanceAuthoringBatch<'_>, &[ObservedResourceAuthoring<'_>]) -> T,
) -> T {
    // Equal bytes are two source identities, resolved from different authorities.
    let encoded = vec![0_u8, 255, 2];
    let resource_bytes = vec![0_u8, 255, 2];
    let media = ExtensionMediaType::new("image/png").unwrap();
    let images = [
        ImageAuthoring::encoded(&encoded, Presence::Present(&media)),
        ImageAuthoring::session_resource(ResourceIdentityLocalId::new(0), Presence::Absent),
    ];
    let identity = ResourceIdentity::new("fixtures/appearance.png").unwrap();
    let resources =
        [
            ObservedResourceAuthoring::session_opaque(&identity, SessionOpaqueReason::CallerLabel)
                .with_snapshot_bytes(&resource_bytes),
        ];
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
        MaterialBindingAuthoring::try_from_semantics(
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
        .unwrap()
    });
    let alphas = [
        AlphaMode::Opaque,
        AlphaMode::Blend,
        AlphaMode::mask(-0.0).unwrap(),
    ];
    let name = String::from("材");
    let materials = [
        MaterialAuthoring::try_from_semantics(
            AuthoringRange::new(0, 2),
            MaterialSemantics::new(
                ShadingModel::Unlit,
                alphas[0],
                false,
                MaterialFactors::empty(),
            ),
        )
        .unwrap()
        .with_name(&name),
        MaterialAuthoring::try_from_semantics(
            AuthoringRange::new(2, 0),
            MaterialSemantics::new(
                ShadingModel::Unlit,
                alphas[1],
                true,
                MaterialFactors::empty(),
            ),
        )
        .unwrap()
        .with_name(""),
        MaterialAuthoring::try_from_semantics(
            AuthoringRange::new(2, 1),
            MaterialSemantics::new(
                ShadingModel::Unlit,
                alphas[2],
                false,
                MaterialFactors::empty(),
            ),
        )
        .unwrap(),
    ];
    action(
        AppearanceAuthoringBatch::new(&images, &samplers, &textures, &bindings, &materials),
        &resources,
    )
}

#[test]
fn measurement_is_allocation_free_and_writer_reports_actual_backing() {
    with_input(|input, resources| {
        let mut control = TestControl::default();
        let mut result = None;
        let allocation = allocation_counter::measure(|| {
            result = Some(
                AppearanceConstruction::measure(
                    input,
                    resources,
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
        // Y + X + 6B + present factor cells + authored Mask cutoff.
        assert_eq!(construction.semantic_cell_count(), 6 + 24 + 18 + 9 + 1);
        assert_eq!(control.work, 8);
        let capacities = construction.storage_plan().capacities().unwrap();
        let mut writer = WriteControl::default();
        let mut written = None;
        let allocation = allocation_counter::measure(|| {
            written = Some(construction.build(&capacities, &mut writer).unwrap());
        });
        let (AppearanceStorage { rows, payloads }, actual_bytes) = written.unwrap();
        assert_eq!(writer.completed, 11 + 6 + 24);
        assert_eq!(writer.copied_bytes, 6 + 24);
        assert_eq!(actual_bytes, allocation.bytes_current as u64);
        let plan = AppearanceStoragePlan::for_storage(&rows, &payloads).unwrap();
        assert_eq!(plan.row_counts(), [2, 1, 2, 3, 3]);
        assert_eq!(plan.payload_counts(), [6, 24]);
        assert_eq!(plan.rows_capacities().unwrap().len(), 5);
        assert_eq!(plan.payload_capacities().unwrap().len(), 2);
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
    assert_eq!(payloads.text, "image/png材src:αsrc:α".as_bytes());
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
        (-0.0_f64).to_bits()
    );
    // The empty middle owner preserves the binding coordinate of the next owner.
    assert_eq!(
        rows.materials[0]
            .bindings
            .get(&rows.bindings)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(rows.materials[1].bindings.start(), 2);
    assert_eq!(rows.materials[1].bindings.len(), 0);
    let bindings = rows.materials[2].bindings.get(&rows.bindings).unwrap();
    assert_eq!(rows.materials[2].bindings.start(), 2);
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].role, TextureRole::BaseColor);
}

#[test]
fn exact_measurement_limits_accept_and_each_one_short_boundary_rejects() {
    with_input(|input, resources| {
        let exact = SceneValidationLimits::default()
            .with_max_entities(11)
            .with_max_edges(10)
            .with_max_payload_cells(58)
            .with_max_scratch_bytes(0);
        AppearanceConstruction::measure(input, resources, exact, &mut TestControl::default())
            .unwrap();
        for (limit, limits) in [
            (
                AppearanceAuthoringLimit::Entities,
                exact.with_max_entities(10),
            ),
            (AppearanceAuthoringLimit::Edges, exact.with_max_edges(9)),
            (
                AppearanceAuthoringLimit::SemanticCells,
                exact.with_max_payload_cells(57),
            ),
        ] {
            let mut control = TestControl::default();
            let allocation = allocation_counter::measure(|| {
                let result =
                    AppearanceConstruction::measure(input, resources, limits, &mut control);
                assert!(
                    matches!(result,
                    Err(AppearanceAuthoringFailure::Semantic(
                        AppearanceAuthoringSemanticError::LimitExceeded { limit: actual, .. }
                    )) if actual == limit),
                    "wrong boundary failure for {limit:?}"
                );
            });
            assert_eq!(allocation.count_total, 0);
        }
    });
}

#[test]
fn every_factor_presence_counts_only_authored_cells_and_survives_actual_writes() {
    let empty = MaterialFactors::empty();
    let emission =
        EmissionFactors::try_new(Vec3::new(-0.0, f32::from_bits(1), 0.0), Some(-0.0)).unwrap();
    let metallic =
        PbrMetallicRoughnessFactors::try_new([-0.0, f32::from_bits(1), 0.5], 0.7, -0.0, 0.25)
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
        for alpha in [
            AlphaMode::Opaque,
            AlphaMode::mask(-0.0).unwrap(),
            AlphaMode::mask(1.5).unwrap(),
        ] {
            let cells = cells + u64::from(alpha.mask_cutoff().is_some());
            let materials = [MaterialAuthoring::try_from_semantics(
                AuthoringRange::new(0, 0),
                MaterialSemantics::new(ShadingModel::Unlit, alpha, true, factors),
            )
            .unwrap()];
            let input = AppearanceAuthoringBatch::new(&[], &[], &[], &[], &materials);
            let exact = SceneValidationLimits::default().with_max_payload_cells(cells);
            let construction =
                AppearanceConstruction::measure(input, &[], exact, &mut TestControl::default())
                    .unwrap();
            assert_eq!(construction.semantic_cell_count(), cells);
            let capacities = construction.storage_plan().capacities().unwrap();
            let (storage, _) = construction
                .build(&capacities, &mut WriteControl::default())
                .unwrap();
            let row = storage.rows.materials[0];
            assert!(
                row.factors.same_bits(factors),
                "every present and absent group retains its bits"
            );
            assert_eq!(row.shading, ShadingModel::Unlit);
            assert!(row.double_sided);
            assert_eq!(
                row.alpha.mask_cutoff().map(f64::to_bits),
                alpha.mask_cutoff().map(f64::to_bits)
            );
            assert!(matches!(
                AppearanceConstruction::measure(
                    input,
                    &[],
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
fn empty_appearance_requires_no_writer_work_or_allocation() {
    let limits = SceneValidationLimits::default()
        .with_max_scratch_bytes(0)
        .with_max_entities(0)
        .with_max_payload_cells(0)
        .with_max_edges(0);
    let mut control = TestControl::default();
    let allocation = allocation_counter::measure(|| {
        let construction = AppearanceConstruction::measure(
            AppearanceAuthoringBatch::empty(),
            &[],
            limits,
            &mut control,
        )
        .unwrap();
        assert_eq!(construction.semantic_cell_count(), 0);
        let capacities = construction.storage_plan().capacities().unwrap();
        let mut writer = WriteControl::default();
        let (AppearanceStorage { rows, payloads }, bytes) =
            construction.build(&capacities, &mut writer).unwrap();
        assert_eq!(bytes, 0);
        assert!(rows.images.is_empty() && rows.samplers.is_empty() && rows.textures.is_empty());
        assert!(rows.bindings.is_empty() && rows.materials.is_empty());
        assert!(payloads.image_bytes.is_empty() && payloads.text.is_empty());
        assert_eq!(writer.completed, 0);
        assert_eq!(writer.copied_bytes, 0);
    });
    assert_eq!(allocation.count_total, 0);
    assert_eq!(control.work, 0);
    assert_eq!(control.polls, 2);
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
            &[],
            SceneValidationLimits::default(),
            &mut cancelled,
        ),
        Err(AppearanceAuthoringFailure::Control(
            TestControlError::Cancelled
        ))
    ));
    assert_eq!(cancelled.work, 0);
    let mut control = TestControl::default();
    assert!(matches!(
        AppearanceConstruction::measure(
            input,
            &[],
            SceneValidationLimits::default().with_max_entities(0),
            &mut control,
        ),
        Err(AppearanceAuthoringFailure::Semantic(
            AppearanceAuthoringSemanticError::LimitExceeded { .. }
        ))
    ));
    assert_eq!(control.work, 0);
}

#[test]
fn resource_row_bounds_and_absent_snapshots_keep_source_coordinates() {
    let bytes = [1_u8];
    let present = ResourceIdentity::new("fixtures/present.png").unwrap();
    let absent = ResourceIdentity::new("fixtures/absent.png").unwrap();
    let resources = [
        ObservedResourceAuthoring::session_opaque(&present, SessionOpaqueReason::CallerLabel)
            .with_snapshot_bytes(&bytes),
        ObservedResourceAuthoring::session_opaque(&absent, SessionOpaqueReason::CallerLabel),
    ];
    for resource in [1, 2, u32::MAX] {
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
            &resources,
            SceneValidationLimits::default(),
            &mut control,
        );
        match (resource, result) {
            (
                1,
                Err(AppearanceAuthoringFailure::Semantic(
                    AppearanceAuthoringSemanticError::ImageResourceSnapshotAbsent {
                        image: 1,
                        resource: 1,
                    },
                )),
            ) => {}
            (
                2 | u32::MAX,
                Err(AppearanceAuthoringFailure::Semantic(
                    AppearanceAuthoringSemanticError::ImageResourceOutOfRange {
                        image: 1,
                        resource: actual,
                        resource_count: 2,
                    },
                )),
            ) => assert_eq!(actual, resource),
            (_, other) => panic!("wrong outcome for resource {resource}: {other:?}"),
        }
        assert_eq!(control.work, 2);
    }
    for (start, end) in [(0, 2), (1, 0), (usize::MAX, usize::MAX)] {
        let images = [
            ImageAuthoring::encoded(&bytes, Presence::Absent),
            ImageAuthoring::session_resource_range(
                ResourceIdentityLocalId::new(0),
                start..end,
                Presence::Absent,
            ),
        ];
        assert!(matches!(
            AppearanceConstruction::measure(
                AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]),
                &resources,
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            ),
            Err(AppearanceAuthoringFailure::Semantic(
                AppearanceAuthoringSemanticError::ImageResourceRangeOutOfBounds {
                    image: 1,
                    resource: 0,
                    start: rejected_start,
                    end: rejected_end,
                    snapshot_bytes: 1,
                }
            )) if (rejected_start, rejected_end) == (start, end)
        ));
    }
    let images = [ImageAuthoring::encoded(&bytes, Presence::Absent)];
    let (rows, payloads) = write(
        AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]),
        &resources[1..],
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
    let [first_identity, unused_identity, last_identity] = [
        "fixtures/first.png",
        "fixtures/unused.png",
        "fixtures/last.png",
    ]
    .map(|path| ResourceIdentity::new(path).unwrap());
    let resources = [
        ObservedResourceAuthoring::session_opaque(
            &first_identity,
            SessionOpaqueReason::CallerLabel,
        )
        .with_snapshot_bytes(&first),
        ObservedResourceAuthoring::session_opaque(
            &unused_identity,
            SessionOpaqueReason::CallerLabel,
        ),
        ObservedResourceAuthoring::session_opaque(&last_identity, SessionOpaqueReason::CallerLabel)
            .with_snapshot_bytes(&last),
        ObservedResourceAuthoring::session_opaque(
            &first_identity,
            SessionOpaqueReason::CallerLabel,
        )
        .with_snapshot_bytes(&last),
    ];
    let images = [
        ImageAuthoring::session_resource(ResourceIdentityLocalId::new(3), Presence::Present(&png)),
        ImageAuthoring::session_resource(ResourceIdentityLocalId::new(0), Presence::Absent),
        ImageAuthoring::session_resource(ResourceIdentityLocalId::new(3), Presence::Present(&jpeg)),
        ImageAuthoring::session_resource(ResourceIdentityLocalId::new(2), Presence::Absent),
        ImageAuthoring::encoded(&last, Presence::Absent),
        ImageAuthoring::encoded(&last, Presence::Absent),
    ];
    let input = AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]);
    let construction = AppearanceConstruction::measure(
        input,
        &resources,
        SceneValidationLimits::default().with_max_scratch_bytes(0),
        &mut TestControl::default(),
    )
    .unwrap();
    assert_eq!(construction.semantic_cell_count(), 11 + 9 + 10);
    let plan = construction.storage_plan();
    assert_eq!(plan.payload_counts(), [9, 19]);
    let mut writer = WriteControl::default();
    let (AppearanceStorage { rows, payloads }, _) = construction
        .build(&plan.capacities().unwrap(), &mut writer)
        .unwrap();
    assert_eq!(writer.completed, 6 + 9 + 19);
    assert_eq!(payloads.image_bytes, [20, 30, 10, 20, 30, 20, 30, 20, 30]);
    assert_eq!(
        rows.images
            .iter()
            .map(|row| (row.payload.start(), row.payload.len()))
            .collect::<Vec<_>>(),
        [(0, 2), (2, 1), (0, 2), (3, 2), (5, 2), (7, 2)]
    );
    assert!(matches!(
        AppearanceConstruction::measure(
            input,
            &resources,
            SceneValidationLimits::default().with_max_payload_cells(29),
            &mut TestControl::default(),
        ),
        Err(AppearanceAuthoringFailure::Semantic(
            AppearanceAuthoringSemanticError::LimitExceeded {
                limit: AppearanceAuthoringLimit::SemanticCells,
                actual: 30,
                maximum: 29,
            }
        ))
    ));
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
fn sorted_image_range_index_uses_scoped_scratch_with_typed_admission() {
    use std::mem::size_of;

    let identity = ResourceIdentity::new("fixtures/image-ranges.bin").unwrap();
    let snapshot = [0_u8, 1, 2, 3, 4, 5];
    let resources =
        [
            ObservedResourceAuthoring::session_opaque(&identity, SessionOpaqueReason::CallerLabel)
                .with_snapshot_bytes(&snapshot),
        ];
    let images = [4, 0, 4, 2, 1, 3, 0, 3, 5, 2, 5].map(|start| {
        ImageAuthoring::session_resource_range(
            ResourceIdentityLocalId::new(0),
            start..start + 1,
            Presence::Absent,
        )
    });
    let input = AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]);
    let scratch_bytes = (images.len() * size_of::<u32>()) as u64;
    let retained_bytes = (images.len() * size_of::<StoredImage>() + 6) as u64;
    let work_through_two_index_rows = images.len() as u64 + 2;
    for (work, scratch, scene_scratch) in [
        (u64::MAX, scratch_bytes, scratch_bytes),
        (u64::MAX, scratch_bytes - 1, scratch_bytes),
        (u64::MAX, scratch_bytes, scratch_bytes - 1),
        (work_through_two_index_rows, scratch_bytes, scratch_bytes),
    ] {
        let mut operation = retained_operation(
            OperationControl::default(),
            [work, scratch, retained_bytes, 0],
        );
        let result = operation.with_output_execution(|execution| {
            execution.with_output_storage(|storage| {
                let construction = measure_appearance(
                    storage.execution(),
                    input,
                    &resources,
                    SceneValidationLimits::default().with_max_scratch_bytes(scene_scratch),
                )?;
                retain_appearance(storage, construction)
            })
        });
        let requested = match result {
            Ok(storage) => {
                assert_eq!(
                    (work, scratch, scene_scratch),
                    (u64::MAX, scratch_bytes, scratch_bytes),
                );
                let appearance = storage.as_ref();
                assert_eq!(appearance.payloads.image_bytes, [4, 0, 2, 1, 3, 5]);
                assert_eq!(
                    appearance
                        .rows
                        .images
                        .iter()
                        .map(|row| row.payload.start())
                        .collect::<Vec<_>>(),
                    [0, 1, 0, 2, 3, 4, 1, 4, 5, 2, 5],
                );
                assert_eq!(
                    retained_state(&mut operation, RetainedDimension::Scratch),
                    (0, 0, 0),
                );
                assert_eq!(
                    retained_state(&mut operation, RetainedDimension::Retained),
                    (0, 0, retained_bytes),
                );
                drop(storage);
                None
            }
            Err(error) => {
                if scene_scratch < scratch_bytes {
                    assert_eq!(
                        error.scene_validation_error(),
                        Some(crate::SceneValidationError::LimitExceeded {
                            domain: crate::SceneValidationDomain::Scene,
                            limit: crate::SceneValidationLimit::ScratchBytes,
                            actual: scratch_bytes,
                            maximum: scene_scratch,
                        }),
                    );
                } else {
                    let (dimension, class, value, limit) = if scratch < scratch_bytes {
                        (
                            RetainedDimension::Scratch,
                            CounterClass::Live,
                            scratch_bytes,
                            scratch,
                        )
                    } else {
                        assert_eq!(work, work_through_two_index_rows);
                        (
                            RetainedDimension::Work,
                            CounterClass::Attempted,
                            work + 1,
                            work,
                        )
                    };
                    assert_eq!(
                        error.runtime_error(),
                        Some(&StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
                            dimension,
                            class,
                            value,
                            limit,
                        })),
                    );
                }
                Some(error.stable_code())
            }
        };
        let finished = operation
            .finish_without_output(
                requested,
                FinalProgress::new(
                    SceneConstructionPhase::Publication,
                    SceneConstructionUnit::Scene,
                    1,
                ),
            )
            .expect("the temporary index and pending appearance must release all backing");
        if work == work_through_two_index_rows {
            assert_eq!(finished.resources.consumed_work(), work);
        }
    }
}

#[test]
fn encoded_and_snapshotted_empty_payloads_fail_at_actual_image_writes() {
    let bytes = [9_u8];
    let empty = [];
    let identity = ResourceIdentity::new("fixtures/empty.png").unwrap();
    let resources =
        [
            ObservedResourceAuthoring::session_opaque(&identity, SessionOpaqueReason::CallerLabel)
                .with_snapshot_bytes(&empty),
        ];
    for image in [
        ImageAuthoring::encoded(&empty, Presence::Absent),
        ImageAuthoring::session_resource(ResourceIdentityLocalId::new(0), Presence::Absent),
    ] {
        let images = [ImageAuthoring::encoded(&bytes, Presence::Absent), image];
        let mut measured = TestControl::default();
        let construction = AppearanceConstruction::measure(
            AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]),
            &resources,
            SceneValidationLimits::default(),
            &mut measured,
        )
        .expect("present empty bytes have a measurable length and are not an absent snapshot");
        assert_eq!(measured.work, 2);
        let capacities = construction.storage_plan().capacities().unwrap();
        let mut control = WriteControl::default();
        let allocation = allocation_counter::measure(|| {
            assert!(matches!(
                construction.build(&capacities, &mut control),
                Err(AppearanceStorageBuildError::Semantic(
                    AppearanceAuthoringSemanticError::EmptyEncodedPayload { image: 1 }
                ))
            ));
        });
        assert_eq!(control.completed, 3);
        assert_eq!(control.copied_bytes, 1);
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
            &[],
            SceneValidationLimits::default(),
            &mut control,
        )
        .expect("opaque contents contribute copy work, not a semantic byte scan");
        assert_eq!(control.work, 1);
        assert_eq!(construction.semantic_cell_count(), size as u64);
        let capacities = construction.storage_plan().capacities().unwrap();
        let mut writer = WriteControl::default();
        let (storage, _) = construction.build(&capacities, &mut writer).unwrap();
        assert_eq!(writer.completed, size as u64 + 1);
        assert_eq!(writer.copied_bytes, size as u64);
        assert_eq!(storage.payloads.image_bytes, payload);
    }
}

#[test]
fn measurement_control_denial_and_each_poll_preserve_the_exact_prefix_without_scratch() {
    with_input(|input, resources| {
        let mut complete = TestControl::default();
        AppearanceConstruction::measure(
            input,
            resources,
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
                        resources,
                        SceneValidationLimits::default(),
                        &mut control,
                    ),
                    Err(AppearanceAuthoringFailure::Control(
                        TestControlError::WorkRejected
                    ))
                ));
            });
            assert_eq!(control.work, prefix);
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
                    resources,
                    SceneValidationLimits::default(),
                    &mut control,
                ),
                Err(AppearanceAuthoringFailure::Control(
                    TestControlError::Cancelled
                ))
            ));
            assert_eq!(control.polls, poll);
        }
    });
}

#[test]
fn material_ranges_close_at_the_owner_with_original_coordinates() {
    with_input(|input, resources| {
        let range_error = |materials: &[MaterialAuthoring<'_>]| {
            write_error(
                AppearanceAuthoringBatch::new(
                    input.images(),
                    input.samplers(),
                    input.textures(),
                    input.bindings(),
                    materials,
                ),
                resources,
                &mut WriteControl::default(),
            )
        };
        for (offset, count, out_of_bounds) in [(1, 0, false), (0, 4, true)] {
            let materials = [MaterialAuthoring::try_from_semantics(
                AuthoringRange::new(offset, count),
                input.materials()[0].semantics(),
            )
            .unwrap()];
            match range_error(&materials) {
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
                MaterialAuthoring::try_from_semantics(
                    AuthoringRange::new(offset, count),
                    input.materials()[1].semantics(),
                )
                .unwrap(),
            ];
            assert!(matches!(range_error(&materials),
                AppearanceAuthoringSemanticError::MaterialBindingRangeOrder {
                    material: 1, expected: 2, actual,
                } if actual == offset));
        }
        let materials = [
            input.materials()[0],
            MaterialAuthoring::try_from_semantics(
                AuthoringRange::new(2, u32::MAX),
                input.materials()[1].semantics(),
            )
            .unwrap(),
        ];
        assert!(matches!(
            range_error(&materials),
            AppearanceAuthoringSemanticError::MaterialBindingRangeOutOfBounds {
                material: 1,
                binding_count: 3
            }
        ));
        let bindings = [
            input.bindings()[0],
            input.bindings()[1],
            MaterialBindingAuthoring::try_from_semantics(
                TextureLocalId::new(u32::MAX),
                input.bindings()[2].semantics(),
            )
            .unwrap(),
        ];
        let mut control = WriteControl::default();
        let error = write_error(
            AppearanceAuthoringBatch::new(
                input.images(),
                input.samplers(),
                input.textures(),
                &bindings,
                &input.materials()[..2],
            ),
            resources,
            &mut control,
        );
        assert!(matches!(
            error,
            AppearanceAuthoringSemanticError::UnownedBindings { unowned: 1 }
        ));
        assert_eq!(control.copied_bytes, 24);
        assert_eq!(control.completed, 2 + 1 + 2 + 2 + 2 + 24);
    });
}

#[test]
fn duplicate_roles_use_material_local_indices_and_stop_at_the_actual_duplicate() {
    with_input(|input, resources| {
        let mut bindings = [input.bindings()[0]; 4];
        let original = bindings[2].semantics();
        let other_key = TextureSourceKey::try_new("other").unwrap();
        bindings[2] = MaterialBindingAuthoring::try_from_semantics(
            bindings[2].texture(),
            TextureBindingSemantics::new(
                original.role(),
                original.uv_set(),
                original.channel_mapping(),
                original.color_interpretation(),
                original.transform(),
                original.strength(),
                original.blend(),
                Some(&other_key),
            ),
        )
        .unwrap();
        let materials = [
            MaterialAuthoring::try_from_semantics(
                AuthoringRange::new(0, 1),
                input.materials()[0].semantics(),
            )
            .unwrap(),
            MaterialAuthoring::try_from_semantics(
                AuthoringRange::new(1, 3),
                input.materials()[0].semantics(),
            )
            .unwrap(),
        ];
        let mut control = WriteControl::default();
        let error = write_error(
            AppearanceAuthoringBatch::new(
                input.images(),
                input.samplers(),
                input.textures(),
                &bindings,
                &materials,
            ),
            resources,
            &mut control,
        );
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
        assert_eq!(control.copied_bytes, 27);
        assert_eq!(control.completed, 2 + 1 + 2 + 2 + 3 + 27);
    });
}

#[test]
fn combined_metallic_roles_conflict_in_both_orders_regardless_of_descriptive_keys() {
    with_input(|input, resources| {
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
                    MaterialBindingAuthoring::try_from_semantics(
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
                    .unwrap()
                });
                let materials = [
                    MaterialAuthoring::try_from_semantics(
                        AuthoringRange::new(0, 1),
                        input.materials()[0].semantics(),
                    )
                    .unwrap(),
                    MaterialAuthoring::try_from_semantics(
                        AuthoringRange::new(1, 2),
                        input.materials()[0].semantics(),
                    )
                    .unwrap(),
                ];
                let error = write_error(
                    AppearanceAuthoringBatch::new(
                        input.images(),
                        input.samplers(),
                        input.textures(),
                        &bindings,
                        &materials,
                    ),
                    resources,
                    &mut WriteControl::default(),
                );
                assert!(matches!(error,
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
fn each_binding_cross_field_error_is_rejected_at_construction() {
    for (case, expected) in [
        AppearanceBuildError::IncompatibleColorInterpretation {
            role: TextureRole::BaseColor,
            interpretation: ColorInterpretation::Data,
        },
        AppearanceBuildError::IncompatibleChannelCount {
            role: TextureRole::BaseColor,
            minimum: 3,
            maximum: 4,
            actual: 1,
        },
        AppearanceBuildError::IncompatibleStrength {
            role: TextureRole::BaseColor,
            requirement: TextureStrengthRequirement::UnitInterval,
        },
        AppearanceBuildError::BuiltInRoleRequiresReplace {
            role: TextureRole::BaseColor,
        },
    ]
    .into_iter()
    .enumerate()
    {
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
        assert_eq!(
            MaterialBindingAuthoring::try_from_semantics(TextureLocalId::new(0), invalid)
                .unwrap_err(),
            expected,
        );
    }
}

#[test]
fn actual_writes_preserve_complete_binding_closed_values_and_unbounded_uv_set_identity() {
    with_input(|input, resources| {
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
        let bindings =
            [
                MaterialBindingAuthoring::try_from_semantics(TextureLocalId::new(0), semantics)
                    .unwrap(),
            ];
        let materials = [MaterialAuthoring::try_from_semantics(
            AuthoringRange::new(0, 1),
            input.materials()[0].semantics(),
        )
        .unwrap()];
        let (rows, _) = write(
            AppearanceAuthoringBatch::new(
                input.images(),
                input.samplers(),
                input.textures(),
                &bindings,
                &materials,
            ),
            resources,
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
    });
}

#[test]
fn material_factor_requirements_are_checked_at_construction() {
    assert_eq!(
        MaterialAuthoring::try_from_semantics(
            AuthoringRange::new(2, 0),
            MaterialSemantics::new(
                ShadingModel::PbrMetallicRoughness,
                AlphaMode::Opaque,
                false,
                MaterialFactors::empty(),
            ),
        )
        .unwrap_err(),
        AppearanceBuildError::MissingFactorGroup {
            shading: ShadingModel::PbrMetallicRoughness,
            required: MaterialFactorGroup::PbrMetallicRoughness,
        },
    );
}

#[test]
fn material_display_names_preserve_literal_utf8_with_exact_byte_work() {
    with_input(|input, resources| {
        let exact_name = "名".repeat(341) + "a";
        let long_name = exact_name.clone() + "字";
        assert_eq!(exact_name.len(), 1024);
        assert_eq!(long_name.len(), 1027);
        for name in [
            "  literal\n\t\0名  ",
            exact_name.as_str(),
            long_name.as_str(),
        ] {
            let materials = [
                input.materials()[0],
                input.materials()[1].with_name(name),
                input.materials()[2],
            ];
            let construction = AppearanceConstruction::measure(
                AppearanceAuthoringBatch::new(
                    input.images(),
                    input.samplers(),
                    input.textures(),
                    input.bindings(),
                    &materials,
                ),
                resources,
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            )
            .expect("measurement only reads material name length and numeric presence");
            let plan = construction.storage_plan();
            assert_eq!(plan.name_bytes(), 24 + name.len());
            let mut control = WriteControl::default();
            let (AppearanceStorage { rows, payloads }, _) = construction
                .build(&plan.capacities().unwrap(), &mut control)
                .unwrap();
            assert_eq!(
                rows.materials[1].name.unwrap().get(&payloads.text),
                Some(name)
            );
            let copied_bytes = (6 + 24 + name.len()) as u64;
            assert_eq!(control.copied_bytes, copied_bytes);
            assert_eq!(control.completed, 11 + copied_bytes);
        }
    });
}

#[test]
fn target_bounds_are_checked_at_writes_with_original_global_source_indices() {
    with_input(|input, resources| {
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
                    MaterialBindingAuthoring::try_from_semantics(
                        TextureLocalId::new(texture),
                        input.bindings()[1].semantics(),
                    )
                    .unwrap(),
                ];
                let mut materials = [
                    MaterialAuthoring::try_from_semantics(
                        AuthoringRange::new(0, 1),
                        input.materials()[0].semantics(),
                    )
                    .unwrap(),
                    MaterialAuthoring::try_from_semantics(
                        AuthoringRange::new(1, 1),
                        input.materials()[1].semantics(),
                    )
                    .unwrap(),
                ];
                if invalid != 2 {
                    materials[1] = materials[1].with_name("later\nbad name");
                }
                let error = write_error(
                    AppearanceAuthoringBatch::new(
                        input.images(),
                        input.samplers(),
                        &textures,
                        &bindings,
                        &materials,
                    ),
                    resources,
                    &mut WriteControl::default(),
                );
                match (invalid, error) {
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
        let storage = with_input(|input, resources| {
            let construction = AppearanceConstruction::measure(
                input,
                resources,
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
            "image/png材src:αsrc:α".as_bytes()
        );
        assert!(row_bytes > 0 && payload_bytes > 0);
        assert_eq!(live_bytes(operation), baseline + row_bytes + payload_bytes);
        drop(storage);
        assert_eq!(live_bytes(operation), baseline);
        Ok((baseline, row_bytes, payload_bytes))
    })
    .unwrap();
    for maximum in [startup + rows - 1, startup + rows + payloads - 1] {
        let result: Result<(), _> = with_direct_execution(maximum, |operation| {
            let result = with_input(|input, resources| {
                let construction = AppearanceConstruction::measure(
                    input,
                    resources,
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
            let storage = with_input(|input, resources| {
                let construction = AppearanceConstruction::measure(
                    input,
                    resources,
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
fn retained_binding_failure_releases_its_owner_without_claiming_complete_tables() {
    let result: Result<(), _> = with_direct_execution(u64::MAX, |operation| {
        let result = with_input(|input, resources| {
            let bindings = [
                input.bindings()[0],
                input.bindings()[1],
                MaterialBindingAuthoring::try_from_semantics(
                    TextureLocalId::new(3),
                    input.bindings()[2].semantics(),
                )
                .unwrap(),
            ];
            let construction = AppearanceConstruction::measure(
                AppearanceAuthoringBatch::new(
                    input.images(),
                    input.samplers(),
                    input.textures(),
                    &bindings,
                    input.materials(),
                ),
                resources,
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            )
            .expect("binding targets are checked by the actual writer");
            operation.with_output_execution(|execution| {
                execution.with_output_storage(|storage| retain_appearance(storage, construction))
            })
        });
        let error = result
            .err()
            .expect("the binding write must reject the missing target");
        assert!(error.is_authoring_rejection());
        assert_eq!(error.stable_code(), 0x5343_1102);
        assert!(!error.is_draft_built());
        assert!(error.runtime_error().is_none());
        assert_eq!(
            error.scene_validation_error(),
            Some(crate::SceneValidationError::BindingTextureOutOfRange {
                binding: 2,
                texture: 3,
                texture_count: 2,
            })
        );

        Err(error)
    });
    assert!(result.is_err());
}

#[test]
#[allow(
    clippy::result_large_err,
    reason = "real retained admission preserves the original inline runtime cause"
)]
fn retained_combined_admission_preserves_action_prefix_and_checks_bytes_before_allocation() {
    with_input(|input, resources| {
        let construction = AppearanceConstruction::measure(
            input,
            resources,
            SceneValidationLimits::default(),
            &mut TestControl::default(),
        )
        .unwrap();
        let shape = construction.storage_plan();
        assert_eq!(shape.name_bytes(), 24);
        let envelope: u64 = shape
            .rows_capacities()
            .unwrap()
            .into_iter()
            .chain(shape.payload_capacities().unwrap())
            .map(|capacity| capacity.envelope_delta_bytes())
            .sum();

        for (work, text, retained) in [
            (41, 24, envelope),
            (40, 24, envelope),
            (41, 23, envelope),
            (41, 24, envelope - 1),
        ] {
            let construction = AppearanceConstruction::measure(
                input,
                resources,
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            )
            .unwrap();
            let mut operation =
                retained_operation(OperationControl::default(), [work, 8, retained, text]);
            let existing = operation
                .with_exclusive_execution::<_, StoreRuntimeError<RetainedDimension>>(|execution| {
                    Ok(execution
                        .ordinary_storage()
                        .reserve(RetainedDimension::Scratch as usize, 8)?
                        .bind_storage([0_u8; 8]))
                })
                .unwrap();
            assert_eq!(existing.as_ref(), &[0; 8]);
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
                        assert_eq!((work, text), (41, 24));
                        assert_eq!(retained, envelope);
                        assert_eq!(completed, 41);
                        assert_eq!(
                            storage.as_ref().payloads.text,
                            "image/png材src:αsrc:α".as_bytes()
                        );
                        let (rows, payloads) = appearance_backing_bytes(storage.as_ref());
                        assert_eq!(
                            retained_state(&mut operation, RetainedDimension::Work),
                            (41, 41, 0)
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
                            (RetainedDimension::Work, CounterClass::Attempted, 41, 40)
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
                        // The one-short budget rejects the last six-byte copy as a unit.
                        assert_eq!(completed, if work == 40 { 35 } else { 0 });
                        assert!(!error.is_authoring_rejection());
                        assert!(!error.is_draft_built());
                        requested = Some(error.stable_code());
                    }
                }
            });
            if text == 23 || retained < envelope {
                assert_eq!(allocations.count_total, 0);
                assert_eq!(allocations.bytes_total, 0);
            } else {
                assert!(allocations.count_total > 0);
            }
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);
            assert_eq!(existing.as_ref(), &[0; 8]);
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
                    41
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
        let bindings = [MaterialBindingAuthoring::try_from_semantics(
            TextureLocalId::new(0),
            input.bindings()[1].semantics(),
        )
        .unwrap()];
        let materials = [MaterialAuthoring::try_from_semantics(
            AuthoringRange::new(0, 1),
            input.materials()[0].semantics(),
        )
        .unwrap()
        .with_name("材a")];
        let batch = AppearanceAuthoringBatch::new(
            &images,
            input.samplers(),
            &textures,
            &bindings,
            &materials,
        );
        let construction = AppearanceConstruction::measure(
            batch,
            &[],
            SceneValidationLimits::default(),
            &mut TestControl::default(),
        )
        .unwrap();
        let shape = construction.storage_plan();
        assert_eq!(shape.row_counts(), [1; 5]);
        assert_eq!(shape.payload_counts(), [4, 4]);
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
            .map(|capacity| capacity.envelope_delta_bytes())
            .sum();
        assert_eq!(envelope, final_bytes);

        for existing_dimension in [RetainedDimension::Scratch, RetainedDimension::Retained] {
            for one_short in [false, true] {
                let construction = AppearanceConstruction::measure(
                    batch,
                    &[],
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
                    retained_operation(OperationControl::default(), [13, scratch, ceiling, 4]);
                let existing = operation
                    .with_exclusive_execution::<_, StoreRuntimeError<RetainedDimension>>(
                        |execution| {
                            Ok(execution
                                .ordinary_storage()
                                .reserve(existing_dimension as usize, 8)?
                                .bind_storage([0_u8; 8]))
                        },
                    )
                    .unwrap();
                assert_eq!(existing.as_ref(), &[0; 8]);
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
                assert_eq!(completed, if one_short { 0 } else { 13 });
                if one_short {
                    assert_eq!(allocations.count_total, 0);
                }
                assert_eq!(
                    allocations.bytes_total as u64,
                    if one_short { 0 } else { final_bytes }
                );
                assert_eq!(allocations.count_current, 0);
                assert_eq!(allocations.bytes_current, 0);
                assert_eq!(existing.as_ref(), &[0; 8]);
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
fn retained_row_admission_and_semantic_rejection_preserve_the_first_actual_cause() {
    with_input(|input, resources| {
        let materials = [
            input.materials()[0],
            input.materials()[1],
            MaterialAuthoring::try_from_semantics(
                AuthoringRange::new(1, 1),
                input.materials()[2].semantics(),
            )
            .unwrap()
            .with_name("bad\nname"),
        ];
        let batch = AppearanceAuthoringBatch::new(
            input.images(),
            input.samplers(),
            input.textures(),
            input.bindings(),
            &materials,
        );
        for (work, text) in [(33, 32), (34, 32), (u64::MAX, 31), (u64::MAX, 32)] {
            let construction = AppearanceConstruction::measure(
                batch,
                resources,
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            )
            .expect("binding ranges are checked by the actual writer");
            assert_eq!(construction.storage_plan().name_bytes(), 32);
            let mut operation =
                retained_operation(OperationControl::default(), [work, 8, u64::MAX, text]);
            let existing = operation
                .with_exclusive_execution::<_, StoreRuntimeError<RetainedDimension>>(|execution| {
                    Ok(execution
                        .ordinary_storage()
                        .reserve(RetainedDimension::Scratch as usize, 8)?
                        .bind_storage([0_u8; 8]))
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
                if work == 33 || text == 31 {
                    let (dimension, value, limit) = if text == 31 {
                        (RetainedDimension::Text, 32, 31)
                    } else {
                        (RetainedDimension::Work, 34, 33)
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
                    assert_eq!(completed, if work == 33 { 33 } else { 0 });
                } else {
                    assert!(error.is_authoring_rejection());
                    assert!(error.runtime_error().is_none());
                    assert!(matches!(
                        error.scene_validation_error(),
                        Some(crate::SceneValidationError::MaterialBindingRangeOrder {
                            material: 2,
                            expected: 2,
                            actual: 1,
                        })
                    ));
                    assert_eq!(completed, 34);
                }
                requested = Some(error.stable_code());
            });
            if text == 32 {
                assert!(allocations.count_total > 0);
            } else {
                assert_eq!(allocations.count_total, 0);
                assert_eq!(allocations.bytes_total, 0);
            }
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);
            assert_eq!(existing.as_ref(), &[0; 8]);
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
                if text == 31 { 0 } else { 34 }
            );
            assert_eq!(finished.resources.consumed_work(), completed);
            match finished.terminal_cause {
                StoreTerminalCause::Failure(cause) if work != 33 && text == 32 => {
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
fn retained_long_payload_cancellation_and_signal_unwind_release_partial_storage() {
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

    with_input(|input, resources| {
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
        for unwind in [false, true] {
            let construction = AppearanceConstruction::measure(
                batch,
                resources,
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            )
            .unwrap();
            let shape = construction.storage_plan();
            let envelope: u64 = shape
                .rows_capacities()
                .unwrap()
                .into_iter()
                .chain(shape.payload_capacities().unwrap())
                .map(|capacity| capacity.envelope_delta_bytes())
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
                            Ok(execution
                                .ordinary_storage()
                                .reserve(RetainedDimension::Scratch as usize, 8)?
                                .bind_storage([0_u8; 8]))
                        },
                    )
                    .unwrap();
                at.store(polls.load(Ordering::SeqCst) + 4, Ordering::SeqCst);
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
                    1 + baozi_operation::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS as u64,
                    "complete the first image row and one copied byte chunk"
                );
                assert_eq!(existing.as_ref(), &[0; 8]);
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
                assert_eq!(finished.resources.attempted_work(), completed);
                assert_eq!(finished.resources.consumed_work(), completed);
                assert_eq!(finished.resources.peak_live_bytes(), 8 + envelope);
                assert_eq!(finished.resources.peak_staging_bytes(), 8);
            });
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);
        }
    });
}
