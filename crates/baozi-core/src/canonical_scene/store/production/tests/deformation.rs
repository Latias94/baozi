//! Source-bound measurement, checked writes, and relations over actual deformation tables.

use std::panic::{AssertUnwindSafe, catch_unwind};

use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, RetainedStoreSharePlan, SharedRetainedStorage, StoreExecutionPolicy,
};
use baozi_operation::{
    DimensionPolicy, FinalProgress, LedgerLimits, OperationControl, PhysicalStorageAccount,
    PhysicalStorageAccountFactory, PhysicalStorageAccountFactoryLimits,
    PhysicalStorageAccountLimits, StoreTerminalCause,
};

use crate::attribute::{AttributeDomain, AttributeSemantic};
use crate::canonical_scene::store::construction::node_scene::SceneConstructionRejection;
use crate::canonical_scene::store::construction::node_scene::deformation::retain_deformation;
use crate::canonical_scene::store::construction::{
    SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit, TestDimension,
};
use crate::canonical_scene::store::typed_storage::build::{
    TypedStorageBuildControl, TypedStorageBuildError,
};
use crate::canonical_scene::store::typed_storage::deformation::construction::DeformationConstruction;
use crate::canonical_scene::store::typed_storage::deformation::error::{
    DeformationAuthoringFailure, DeformationAuthoringLimit, DeformationAuthoringSemanticError,
    DeformationStorageBuildError,
};
use crate::canonical_scene::store::typed_storage::deformation::relations::DeformationRelationScratch;
use crate::canonical_scene::store::typed_storage::deformation::{
    DeformationStorage, StoredLogicalMorph, StoredMorphDefinition, StoredMorphDelta,
    StoredMorphDeltaPayload, StoredMorphTarget, StoredPrimitiveDeformation, StoredSkin,
};
use crate::canonical_scene::store::typed_storage::geometry::build::GeometryConstruction;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    finish_output, fixture_operation,
};
use crate::canonical_scene::store::typed_storage::node::construction::NodeConstruction;
use crate::canonical_scene::store::typed_storage::spatial::construction::SpatialConstruction;
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;
use crate::canonical_scene::store::typed_storage::{GeometryStorage, NodeStorage, StoredNodeIndex};
use crate::deform::{MorphDeltaSemantic, SkinMatrixCorrection, SkinMatrixSpace, SkinMatrixSpaces};
use crate::math::Mat4;
use crate::scene_space::SceneSpace;

use super::super::{
    AuthoringRange, DeformationAuthoringBatch, GeometryAttributeAuthoring, GeometryAuthoringBatch,
    GeometryLogicalMeshAuthoring, GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring,
    GeometryTopologyAuthoring, InfluenceRowsAuthoring, LogicalMeshLocalId, LogicalMorphAuthoring,
    MeshInstanceDeformationAuthoring, MorphDeltaAuthoring, MorphDeltaPayloadAuthoring,
    MorphTargetDefinitionAuthoring, MorphTargetIdentity, NodeAuthoringBatch, NodeLocalId, Presence,
    PrimitiveDeformationAuthoring, PrimitiveMorphTargetAuthoring, SkinAuthoring, SkinLocalId,
    SpatialAuthoringBatch,
};
use super::{SceneValidationLimits, TestControl, TestControlError, trs};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
            // Keep panic-hook allocations outside the partial-storage observation.
            std::panic::resume_unwind(Box::new(Interrupted(self.completed)));
        }
        let result = action();
        self.completed += 1;
        Ok(result)
    }

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        let result = self.run_unit(action)?;
        self.strings += 1;
        Ok(result)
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
        let result = action();
        self.completed += 1;
        Ok(Some(result))
    }
}

fn initialize(
    scratch: &mut DeformationRelationScratch<'_>,
    control: &mut RelationControl,
) -> Result<bool, Interrupted> {
    for maximum in scratch.palette_maxima.iter_mut() {
        if control.run_unit(|| *maximum = None)? != Some(()) {
            return Ok(false);
        }
    }
    for mark in scratch.uniqueness_marks.iter_mut() {
        if control.run_unit(|| *mark = 0)? != Some(()) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn geometry(input: GeometryAuthoringBatch<'_>) -> SharedRetainedStorage<GeometryStorage> {
    let construction = GeometryConstruction::measure(
        input,
        SceneValidationLimits::default(),
        &mut TestControl::default(),
    )
    .unwrap();
    let mut operation = fixture_operation();
    let storage = operation
        .with_output_execution(|execution| construction.retain(execution, &[1]))
        .unwrap();
    finish_output(operation, storage).0
}

fn nodes() -> NodeStorage {
    let input = [trs(Presence::Absent)];
    let roots = [NodeLocalId::new(0)];
    let mut setup = TestControl::default();
    let construction = NodeConstruction::compile(
        NodeAuthoringBatch::new(Presence::Present(&roots), &input),
        SceneValidationLimits::default(),
        &mut setup,
    )
    .unwrap();
    let spatial = SpatialConstruction::measure(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        SceneValidationLimits::default(),
        &mut setup,
    )
    .unwrap()
    .build(&mut WriteControl::default())
    .unwrap()
    .0;
    construction
        .build(&spatial, &mut WriteControl::default())
        .unwrap()
        .0
}

fn write(input: DeformationAuthoringBatch<'_>, geometry: &GeometryStorage) -> DeformationStorage {
    DeformationConstruction::measure(
        input,
        geometry,
        &[1],
        SceneValidationLimits::default(),
        &mut TestControl::default(),
    )
    .unwrap()
    .build(&mut WriteControl::default())
    .unwrap()
    .0
}

fn relation_error(
    storage: &DeformationStorage,
    geometry: &GeometryStorage,
) -> DeformationAuthoringSemanticError {
    let requirements = storage
        .relation_requirements(&mut RelationControl::default(), u64::MAX)
        .unwrap()
        .unwrap();
    let mut palette = vec![None; requirements.palette_maxima];
    let mut marks = vec![0; requirements.uniqueness_marks];
    let mut scratch = DeformationRelationScratch::new(&mut palette, &mut marks);
    assert!(initialize(&mut scratch, &mut RelationControl::default()).unwrap());
    storage
        .validate_relations(
            &mut RelationControl::default(),
            &nodes(),
            geometry,
            &mut scratch,
        )
        .unwrap()
        .unwrap_err()
        .into_authoring()
        .expect("a bad authored relation must retain its typed semantic detail")
}

#[test]
fn empty_deformation_charges_its_real_header_without_measurement_scratch() {
    let geometry = geometry(GeometryAuthoringBatch::empty());
    let expected = std::mem::size_of::<DeformationStorage>() as u64;
    let limits = SceneValidationLimits::default().with_max_canonical_bytes(expected);
    let mut control = TestControl::default();
    let construction = DeformationConstruction::measure(
        DeformationAuthoringBatch::empty(),
        geometry.as_ref(),
        &[1],
        limits,
        &mut control,
    )
    .unwrap();
    assert_eq!(construction.canonical_bytes(), expected);
    assert_eq!(construction.semantic_cell_count(), 0);
    assert_eq!(construction.scratch_bytes(), 0);
    assert_eq!(control.reserves, 0);
    assert_eq!(control.resizes, 0);
    let (storage, backing_bytes, backing_allocations) =
        construction.build(&mut WriteControl::default()).unwrap();
    assert!(storage.skins.is_empty());
    assert_eq!((backing_bytes, backing_allocations), (0, 0));
    assert_eq!(control.live.get(), 0);

    let mut control = TestControl::default();
    assert!(matches!(
        DeformationConstruction::measure(
            DeformationAuthoringBatch::empty(), geometry.as_ref(), &[1],
            limits.with_max_canonical_bytes(expected - 1), &mut control,
        ),
        Err(DeformationAuthoringFailure::Semantic(
            DeformationAuthoringSemanticError::LimitExceeded {
                limit: DeformationAuthoringLimit::CanonicalBytes, actual, maximum,
            }
        )) if actual == expected && maximum == expected - 1
    ));
    assert_eq!(control.reserves, 0);
    assert_eq!(control.work, 0);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn skin_footprint_counts_used_matrices_and_inline_correction_exactly_once() {
    let geometry = geometry(GeometryAuthoringBatch::empty());
    let joints = [NodeLocalId::new(0)];
    let mut matrix = Mat4::IDENTITY;
    matrix.cols[0][0] = -2.0;
    matrix.cols[1][0] = 0.25;
    matrix.cols[2][2] = 0.0;
    matrix.cols[1][3] = -0.0;
    let matrices = [matrix];
    let correction = SkinMatrixCorrection::new(
        SkinMatrixSpace::LogicalMeshLocalBind,
        SkinMatrixSpace::MeshInstanceLocal,
        matrix,
    )
    .unwrap();
    let name = "骨架";
    let expected = (std::mem::size_of::<DeformationStorage>()
        + std::mem::size_of::<StoredSkin>()
        + std::mem::size_of::<StoredNodeIndex>()
        + std::mem::size_of::<Mat4>()
        + name.len()) as u64;
    let limits = SceneValidationLimits::default().with_max_canonical_bytes(expected);
    for spaces in [
        SkinMatrixSpaces::canonical(),
        SkinMatrixSpaces::canonical().with_correction(correction),
    ] {
        let skins = [SkinAuthoring::new(
            Presence::Present(name),
            &joints,
            &matrices,
            Presence::Absent,
            spaces,
        )];
        let input = DeformationAuthoringBatch::new(&skins, &[], &[], &[], &[]);
        let mut control = TestControl::default();
        let construction =
            DeformationConstruction::measure(input, geometry.as_ref(), &[1], limits, &mut control)
                .unwrap();
        assert_eq!(construction.canonical_bytes(), expected);
        assert_eq!(
            construction.semantic_cell_count(),
            16 + if spaces.correction().is_some() { 16 } else { 0 } + 1 + name.len() as u64,
        );
        assert_eq!(construction.scratch_bytes(), 0);
        let construction_work = construction.construction_work();
        let mut writer = WriteControl::default();
        let (storage, backing_bytes, backing_allocations) =
            construction.build(&mut writer).unwrap();
        assert_eq!(construction_work, control.work + writer.completed);
        assert_eq!(writer.strings, name.len() as u64);
        assert_eq!(storage.joints, [StoredNodeIndex(1)]);
        assert_eq!(storage.names, name.as_bytes());
        assert_eq!(
            storage.inverse_bind_matrices[0]
                .cols
                .map(|column| column.map(f32::to_bits)),
            matrix.cols.map(|column| column.map(f32::to_bits)),
        );
        assert_eq!(storage.skins[0].matrix_spaces, spaces);
        if let Some(correction) = spaces.correction() {
            assert_eq!(
                storage.skins[0]
                    .matrix_spaces
                    .correction()
                    .unwrap()
                    .matrix()
                    .cols
                    .map(|column| column.map(f32::to_bits)),
                correction
                    .matrix()
                    .cols
                    .map(|column| column.map(f32::to_bits)),
            );
        }
        assert!(backing_bytes >= expected - std::mem::size_of::<DeformationStorage>() as u64);
        assert_eq!(backing_allocations, 4);
        drop(storage);
        assert_eq!(control.live.get(), 0);
        assert_eq!(control.current_bytes.get(), 0);
        assert!(matches!(
            DeformationConstruction::measure(
                input, geometry.as_ref(), &[1], limits.with_max_canonical_bytes(expected - 1), &mut control,
            ),
            Err(DeformationAuthoringFailure::Semantic(
                DeformationAuthoringSemanticError::LimitExceeded {
                    limit: DeformationAuthoringLimit::CanonicalBytes, actual, maximum,
                }
            )) if actual == expected && maximum == expected - 1
        ));
    }
}

#[test]
fn zero_measurement_scratch_does_not_qualify_matrix_scalars() {
    let geometry = geometry(GeometryAuthoringBatch::empty());
    let matrices = [Mat4 {
        cols: [[f32::NAN; 4]; 4],
    }];
    let joints = [NodeLocalId::new(0)];
    let skins = [SkinAuthoring::new(
        Presence::Absent,
        &joints,
        &matrices,
        Presence::Absent,
        SkinMatrixSpaces::canonical(),
    )];
    let mut control = TestControl::default();
    let construction = DeformationConstruction::measure(
        DeformationAuthoringBatch::new(&skins, &[], &[], &[], &[]),
        geometry.as_ref(),
        &[1],
        SceneValidationLimits::default().with_max_scratch_bytes(0),
        &mut control,
    )
    .expect("measurement only needs descriptor lengths and optional-field presence");
    assert_eq!(construction.scratch_bytes(), 0);
    assert_eq!(control.reserves, 0);
    assert_eq!(control.resizes, 0);
    assert!(matches!(
        construction.build(&mut WriteControl::default()),
        Err(DeformationStorageBuildError::Semantic(
            DeformationAuthoringSemanticError::NonFiniteInverseBind { skin: 0, joint: 0 }
        ))
    ));
    assert_eq!(control.live.get(), 0);
}

#[test]
fn actual_skin_writer_rejects_finite_projective_inverse_binds_at_original_coordinates() {
    let geometry = geometry(GeometryAuthoringBatch::empty());
    let joints = [NodeLocalId::new(0)];
    for (column, value) in [(0, 0.5), (3, 2.0)] {
        let mut matrix = Mat4::IDENTITY;
        matrix.cols[column][3] = value;
        let matrices = [matrix];
        let skins = [SkinAuthoring::new(
            Presence::Absent,
            &joints,
            &matrices,
            Presence::Absent,
            SkinMatrixSpaces::canonical(),
        )];
        let construction = DeformationConstruction::measure(
            DeformationAuthoringBatch::new(&skins, &[], &[], &[], &[]),
            geometry.as_ref(),
            &[1],
            SceneValidationLimits::default(),
            &mut TestControl::default(),
        )
        .unwrap();
        assert!(matches!(
            construction.build(&mut WriteControl::default()),
            Err(DeformationStorageBuildError::Semantic(
                DeformationAuthoringSemanticError::NonAffineInverseBind { skin: 0, joint: 0 }
            ))
        ));
    }
}

#[test]
fn node_projection_errors_keep_original_local_ids_and_skin_joint_coordinates() {
    let geometry = geometry(GeometryAuthoringBatch::empty());
    let map = [3, 1, 2];
    let matrices = [Mat4::IDENTITY; 2];
    for invalid_root in [false, true] {
        let joints = [
            NodeLocalId::new(0),
            NodeLocalId::new(if invalid_root { 2 } else { 3 }),
        ];
        let skins = [
            SkinAuthoring::new(
                Presence::Absent,
                &[],
                &[],
                Presence::Absent,
                SkinMatrixSpaces::canonical(),
            ),
            SkinAuthoring::new(
                Presence::Absent,
                &joints,
                &matrices,
                if invalid_root {
                    Presence::Present(NodeLocalId::new(3))
                } else {
                    Presence::Absent
                },
                SkinMatrixSpaces::canonical(),
            ),
        ];
        let construction = DeformationConstruction::measure(
            DeformationAuthoringBatch::new(&skins, &[], &[], &[], &[]),
            geometry.as_ref(),
            &map,
            SceneValidationLimits::default(),
            &mut TestControl::default(),
        )
        .unwrap();
        match construction.build(&mut WriteControl::default()) {
            Err(DeformationStorageBuildError::Semantic(
                DeformationAuthoringSemanticError::SkeletonRootOutOfRange {
                    skin: 1,
                    node: 3,
                    node_count: 3,
                },
            )) if invalid_root => {}
            Err(DeformationStorageBuildError::Semantic(
                DeformationAuthoringSemanticError::JointNodeOutOfRange {
                    skin: 1,
                    joint: 1,
                    node: 3,
                    node_count: 3,
                },
            )) if !invalid_root => {}
            _ => panic!(
                "the synthetic node and canonical projection must not change producer coordinates"
            ),
        }
    }
}

#[test]
fn unresolved_geometry_mesh_targets_do_not_skip_checked_instance_writes() {
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let geometry = geometry(GeometryAuthoringBatch::new(&[], &[], &[], &instances));
    let skins = [SkinAuthoring::new(
        Presence::Absent,
        &[],
        &[],
        Presence::Absent,
        SkinMatrixSpaces::canonical(),
    )];
    let instances = [MeshInstanceDeformationAuthoring::new(
        Presence::Present(SkinLocalId::new(0)),
        Presence::Present(&[0.5]),
    )];
    let storage = write(
        DeformationAuthoringBatch::new(&skins, &[], &[], &[], &instances),
        geometry.as_ref(),
    );
    assert_eq!(storage.mesh_instances[0].skin.unwrap().0, 0);
    assert_eq!(storage.morph_weights, [0.5]);

    let instances = [MeshInstanceDeformationAuthoring::new(
        Presence::Present(SkinLocalId::new(0)),
        Presence::Present(&[f32::NAN]),
    )];
    let construction = DeformationConstruction::measure(
        DeformationAuthoringBatch::new(&skins, &[], &[], &[], &instances),
        geometry.as_ref(),
        &[1],
        SceneValidationLimits::default(),
        &mut TestControl::default(),
    )
    .unwrap();
    assert!(matches!(
        construction.build(&mut WriteControl::default()),
        Err(DeformationStorageBuildError::Semantic(
            DeformationAuthoringSemanticError::NonFiniteInstanceMorphWeight {
                instance: 0,
                target: 0,
            }
        ))
    ));
}

#[test]
fn actual_instance_relations_reject_bad_skin_ids_and_complete_override_widths() {
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 0),
    )];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let geometry = geometry(GeometryAuthoringBatch::new(
        &meshes,
        &primitives,
        &[],
        &instances,
    ));
    let skins = [SkinAuthoring::new(
        Presence::Absent,
        &[],
        &[],
        Presence::Absent,
        SkinMatrixSpaces::canonical(),
    )];
    let instances = [MeshInstanceDeformationAuthoring::new(
        Presence::Present(SkinLocalId::new(1)),
        Presence::Absent,
    )];
    let storage = write(
        DeformationAuthoringBatch::new(&skins, &[], &[], &[], &instances),
        geometry.as_ref(),
    );
    assert!(matches!(
        relation_error(&storage, geometry.as_ref()),
        DeformationAuthoringSemanticError::InstanceSkinOutOfRange {
            instance: 0,
            skin: 1,
            skin_count: 1,
        }
    ));

    let instances = [MeshInstanceDeformationAuthoring::new(
        Presence::Present(SkinLocalId::new(0)),
        Presence::Present(&[0.5]),
    )];
    let storage = write(
        DeformationAuthoringBatch::new(&skins, &[], &[], &[], &instances),
        geometry.as_ref(),
    );
    assert!(matches!(
        relation_error(&storage, geometry.as_ref()),
        DeformationAuthoringSemanticError::InstanceMorphWidth {
            instance: 0,
            expected: 0,
            actual: 1,
        }
    ));
}

#[test]
fn nested_descriptors_use_actual_requirements_and_release_each_interrupted_prefix() {
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 3),
    )];
    let attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &[],
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            3,
            &[],
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Tangent,
            AttributeDomain::Vertex,
            4,
            &[],
            Presence::Absent,
        ),
    ];
    let geometry = geometry(GeometryAuthoringBatch::new(
        &meshes,
        &primitives,
        &attributes,
        &[],
    ));
    let definitions = [0, 1, 2].map(|identity| {
        MorphTargetDefinitionAuthoring::new(MorphTargetIdentity::new(identity), Presence::Absent)
    });
    let logical = [LogicalMorphAuthoring::new(
        AuthoringRange::new(0, 3),
        &[0.0; 3],
    )];
    let deltas = [
        MorphDeltaSemantic::Position,
        MorphDeltaSemantic::Normal,
        MorphDeltaSemantic::Tangent,
    ]
    .map(|semantic| {
        MorphDeltaAuthoring::new(semantic, MorphDeltaPayloadAuthoring::Dense { values: &[] })
    });
    let targets = [PrimitiveMorphTargetAuthoring::new(&deltas); 3];
    let deformation = [PrimitiveDeformationAuthoring::new(
        Presence::Absent,
        &targets,
    )];
    let input = DeformationAuthoringBatch::new(&[], &definitions, &logical, &deformation, &[]);
    let expected = (std::mem::size_of::<DeformationStorage>()
        + std::mem::size_of::<StoredLogicalMorph>()
        + 3 * std::mem::size_of::<StoredMorphDefinition>()
        + std::mem::size_of::<StoredPrimitiveDeformation>()
        + 3 * std::mem::size_of::<StoredMorphTarget>()
        + 9 * std::mem::size_of::<StoredMorphDelta>()
        + 3 * std::mem::size_of::<f32>()) as u64;
    let limits = SceneValidationLimits::default().with_max_canonical_bytes(expected);
    let mut baseline = TestControl::default();
    let construction =
        DeformationConstruction::measure(input, geometry.as_ref(), &[1], limits, &mut baseline)
            .unwrap();
    assert_eq!(construction.canonical_bytes(), expected);
    assert_eq!(construction.entity_count(), 15);
    assert_eq!(construction.semantic_cell_count(), 3);
    assert_eq!(construction.scratch_bytes(), 0);
    assert_eq!(baseline.reserves, 0);
    assert_eq!(baseline.resizes, 0);
    let declared_work = construction.construction_work();
    let mut writer = WriteControl::default();
    let (storage, _, _) = construction.build(&mut writer).unwrap();
    assert_eq!(declared_work, baseline.work + writer.completed);
    assert_eq!(storage.morph_targets.len(), 3);
    assert_eq!(storage.morph_deltas.len(), 9);

    let mut sizing = RelationControl::default();
    let requirements = storage
        .relation_requirements(&mut sizing, u64::MAX)
        .unwrap()
        .unwrap();
    assert_eq!(requirements.palette_maxima, 0);
    assert_eq!(requirements.uniqueness_marks, 3);
    assert_eq!(requirements.sizing_work, sizing.completed);
    let mut palette = vec![None; requirements.palette_maxima];
    let mut marks = vec![0; requirements.uniqueness_marks];
    let mut scratch = DeformationRelationScratch::new(&mut palette, &mut marks);
    let mut relations = RelationControl::default();
    assert!(initialize(&mut scratch, &mut relations).unwrap());
    let initialization = relations.completed;
    assert_eq!(
        requirements.initialization_work_units(),
        Some(initialization)
    );
    assert!(
        storage
            .validate_relations(&mut relations, &nodes(), geometry.as_ref(), &mut scratch)
            .unwrap()
            .unwrap()
    );
    assert_eq!(
        requirements.relation_work(),
        relations.completed - initialization
    );
    let mut short_sizing = RelationControl::default();
    let shortfall = storage
        .relation_requirements(&mut short_sizing, requirements.sizing_work - 1)
        .unwrap()
        .unwrap_err()
        .into_authoring()
        .unwrap();
    assert!(matches!(
        shortfall,
        DeformationAuthoringSemanticError::LimitExceeded {
            limit: DeformationAuthoringLimit::Work, actual, maximum,
        } if actual == requirements.sizing_work && maximum == requirements.sizing_work - 1
    ));
    assert_eq!(short_sizing.completed, requirements.sizing_work - 1);

    for allowed_work in 0..baseline.work {
        let mut control = TestControl {
            reject_work_after: Some(allowed_work),
            ..TestControl::default()
        };
        assert!(matches!(
            DeformationConstruction::measure(input, geometry.as_ref(), &[1], limits, &mut control),
            Err(DeformationAuthoringFailure::Control(
                TestControlError::WorkRejected
            ))
        ));
        assert_eq!(control.work, allowed_work);
        assert_eq!(control.live.get(), 0);
        assert_eq!(control.current_bytes.get(), 0);
    }
    for poll in 1..=baseline.polls {
        let mut control = TestControl {
            cancel_on_poll: Some(poll),
            ..TestControl::default()
        };
        assert!(matches!(
            DeformationConstruction::measure(input, geometry.as_ref(), &[1], limits, &mut control),
            Err(DeformationAuthoringFailure::Control(
                TestControlError::Cancelled
            ))
        ));
        assert_eq!(control.live.get(), 0);
        assert_eq!(control.current_bytes.get(), 0);
    }
    for prefix in 0..writer.completed {
        for unwind in [false, true] {
            let construction = DeformationConstruction::measure(
                input,
                geometry.as_ref(),
                &[1],
                limits,
                &mut TestControl::default(),
            )
            .unwrap();
            let mut control = WriteControl {
                reject_before: (!unwind).then_some(prefix),
                panic_before: unwind.then_some(prefix),
                ..WriteControl::default()
            };
            let allocations = allocation_counter::measure(|| {
                let result = catch_unwind(AssertUnwindSafe(|| construction.build(&mut control)));
                if unwind {
                    let payload = match result {
                        Err(payload) => payload,
                        Ok(_) => panic!("the writer must unwind before the interrupted action"),
                    };
                    assert_eq!(
                        *payload.downcast::<Interrupted>().unwrap(),
                        Interrupted(prefix)
                    );
                } else {
                    assert!(matches!(
                        result.unwrap(),
                        Err(DeformationStorageBuildError::Storage(
                            TypedStorageBuildError::Control(Interrupted(at))
                        )) if at == prefix
                    ));
                }
            });
            assert_eq!(control.completed, prefix);
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);
        }
    }
    for prefix in 0..sizing.completed {
        let mut control = RelationControl {
            reject_before: Some(prefix),
            ..RelationControl::default()
        };
        assert!(matches!(
            storage.relation_requirements(&mut control, u64::MAX),
            Err(Interrupted(at)) if at == prefix
        ));
        assert_eq!(control.completed, prefix);
    }
    for prefix in 0..relations.completed {
        let mut palette = vec![None; requirements.palette_maxima];
        let mut marks = vec![0; requirements.uniqueness_marks];
        let mut scratch = DeformationRelationScratch::new(&mut palette, &mut marks);
        let mut control = RelationControl {
            stop_before: Some(prefix),
            ..RelationControl::default()
        };
        let completed = initialize(&mut scratch, &mut control).unwrap()
            && storage
                .validate_relations(&mut control, &nodes(), geometry.as_ref(), &mut scratch)
                .unwrap()
                .unwrap();
        assert!(!completed);
        assert_eq!(control.completed, prefix);
    }
    for maximum in [declared_work, declared_work - 1] {
        let result = DeformationConstruction::measure(
            input,
            geometry.as_ref(),
            &[1],
            limits.with_max_work(maximum),
            &mut TestControl::default(),
        );
        if maximum == declared_work {
            assert!(result.is_ok());
        } else {
            assert!(matches!(
                result,
                Err(DeformationAuthoringFailure::Semantic(
                    DeformationAuthoringSemanticError::LimitExceeded {
                        limit: DeformationAuthoringLimit::Work, actual, maximum: reported,
                    }
                )) if actual == declared_work && reported == maximum
            ));
        }
    }
    assert!(matches!(
        DeformationConstruction::measure(
            input, geometry.as_ref(), &[1], limits.with_max_canonical_bytes(expected - 1),
            &mut TestControl::default(),
        ),
        Err(DeformationAuthoringFailure::Semantic(
            DeformationAuthoringSemanticError::LimitExceeded {
                limit: DeformationAuthoringLimit::CanonicalBytes, actual, maximum,
            }
        )) if actual == expected && maximum == expected - 1
    ));
}

#[test]
fn borrowed_deformation_names_are_checked_at_writes_and_retained_verbatim() {
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 0),
    )];
    let geometry = geometry(GeometryAuthoringBatch::new(&meshes, &primitives, &[], &[]));
    let logical = [LogicalMorphAuthoring::new(
        AuthoringRange::new(0, 1),
        &[0.0],
    )];
    let long = "x".repeat(crate::entity::MAX_ENTITY_NAME_BYTES + 1);
    for name in ["", "骨架 α", "bad\nname", long.as_str()] {
        for skin_name in [true, false] {
            let skins = [SkinAuthoring::new(
                if skin_name {
                    Presence::Present(name)
                } else {
                    Presence::Absent
                },
                &[],
                &[],
                Presence::Absent,
                SkinMatrixSpaces::canonical(),
            )];
            let definitions = [MorphTargetDefinitionAuthoring::new(
                MorphTargetIdentity::new(0),
                if skin_name {
                    Presence::Absent
                } else {
                    Presence::Present(name)
                },
            )];
            let construction = DeformationConstruction::measure(
                DeformationAuthoringBatch::new(&skins, &definitions, &logical, &[], &[]),
                geometry.as_ref(),
                &[1],
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            )
            .expect("measurement records name length without qualifying its contents");
            let result = construction.build(&mut WriteControl::default());
            if let Err(expected) = crate::entity::validate_entity_name_str(name) {
                match result {
                    Err(DeformationStorageBuildError::Semantic(
                        DeformationAuthoringSemanticError::InvalidSkinName { skin: 0, source },
                    )) if skin_name => assert_eq!(source, expected),
                    Err(DeformationStorageBuildError::Semantic(
                        DeformationAuthoringSemanticError::InvalidMorphTargetName {
                            logical_mesh: 0,
                            target: 0,
                            source,
                        },
                    )) if !skin_name => assert_eq!(source, expected),
                    _ => panic!("checked writes must preserve the bounded name error"),
                }
            } else {
                let storage = result.unwrap().0;
                assert_eq!(storage.names, name.as_bytes());
                let stored_name = if skin_name {
                    storage.skins[0].name
                } else {
                    storage.morph_definitions[0].name
                };
                assert_eq!(stored_name.unwrap().get(&storage.names), Some(name));
            }
        }
    }
}

#[test]
fn omitted_tables_write_independent_final_defaults_and_nonempty_wrong_lengths_fail() {
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 0),
    )];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let geometry = geometry(GeometryAuthoringBatch::new(
        &meshes,
        &primitives,
        &[],
        &instances,
    ));
    let logical = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[]); 2];
    let deformation = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[]); 2];
    let instances = [MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent); 2];
    for explicit in 0..8 {
        let storage = write(
            DeformationAuthoringBatch::new(
                &[],
                &[],
                if explicit & 1 == 0 {
                    &[]
                } else {
                    &logical[..1]
                },
                if explicit & 2 == 0 {
                    &[]
                } else {
                    &deformation[..1]
                },
                if explicit & 4 == 0 {
                    &[]
                } else {
                    &instances[..1]
                },
            ),
            geometry.as_ref(),
        );
        let physical_count = usize::from(explicit != 0);
        assert_eq!(storage.logical_morphs.len(), physical_count);
        assert_eq!(storage.primitives.len(), physical_count);
        assert_eq!(storage.mesh_instances.len(), physical_count);
        assert_eq!(storage.is_implicit_default(), explicit == 0);
        let logical = storage.logical_morph(geometry.as_ref(), 0).unwrap();
        assert!(logical.definitions.is_empty());
        assert!(logical.default_weights.is_empty());
        let primitive = storage.primitive(geometry.as_ref(), 0).unwrap();
        assert!(primitive.influences.is_none());
        assert!(primitive.morph_targets.is_empty());
        let instance = storage.mesh_instance(geometry.as_ref(), 0).unwrap();
        assert!(instance.skin.is_none());
        assert!(instance.morph_weights.is_none());
        assert!(storage.logical_morph(geometry.as_ref(), 1).is_none());
        assert!(storage.primitive(geometry.as_ref(), 1).is_none());
        assert!(storage.mesh_instance(geometry.as_ref(), 1).is_none());
    }
    for input in [
        DeformationAuthoringBatch::new(&[], &[], &logical, &[], &[]),
        DeformationAuthoringBatch::new(&[], &[], &[], &deformation, &[]),
        DeformationAuthoringBatch::new(&[], &[], &[], &[], &instances),
    ] {
        assert!(matches!(
            DeformationConstruction::measure(
                input,
                geometry.as_ref(),
                &[1],
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            ),
            Err(DeformationAuthoringFailure::Semantic(
                DeformationAuthoringSemanticError::GeometryTableCardinality {
                    expected: 1,
                    actual: 2,
                    ..
                }
            ))
        ));
    }
    let instances = [MeshInstanceDeformationAuthoring::new(
        Presence::Absent,
        Presence::Present(&[]),
    )];
    let storage = write(
        DeformationAuthoringBatch::new(&[], &[], &[], &[], &instances),
        geometry.as_ref(),
    );
    assert!(storage.mesh_instances[0].morph_weights.unwrap().is_empty());
    let deformation = [PrimitiveDeformationAuthoring::new(
        Presence::Present(InfluenceRowsAuthoring::new(&[0], &[])),
        &[],
    )];
    let storage = write(
        DeformationAuthoringBatch::new(&[], &[], &[], &deformation, &[]),
        geometry.as_ref(),
    );
    let influences = storage.primitives[0].influences.unwrap();
    assert!(influences.influences.is_empty());
    assert_eq!(
        influences
            .vertex_offsets
            .get(&storage.influence_vertex_offsets),
        Some(&[0][..])
    );

    let definitions = [MorphTargetDefinitionAuthoring::new(
        MorphTargetIdentity::new(0),
        Presence::Absent,
    )];
    let logical = [LogicalMorphAuthoring::new(
        AuthoringRange::new(0, 1),
        &[0.0],
    )];
    let deltas = [MorphDeltaAuthoring::new(
        MorphDeltaSemantic::Position,
        MorphDeltaPayloadAuthoring::Sparse {
            logical_count: 0,
            indices: &[],
            values: &[],
        },
    )];
    let targets = [PrimitiveMorphTargetAuthoring::new(&deltas)];
    let deformation = [PrimitiveDeformationAuthoring::new(
        Presence::Absent,
        &targets,
    )];
    let storage = write(
        DeformationAuthoringBatch::new(&[], &definitions, &logical, &deformation, &[]),
        geometry.as_ref(),
    );
    assert!(matches!(
        storage.morph_deltas[0].payload,
        StoredMorphDeltaPayload::Sparse { logical_count: 0, indices, values }
            if indices.is_empty() && values.is_empty()
    ));
    assert!(matches!(
        relation_error(&storage, geometry.as_ref()),
        DeformationAuthoringSemanticError::MorphBaseAttributeMissing {
            primitive: 0,
            target: 0,
            delta: 0,
            semantic: MorphDeltaSemantic::Position,
        }
    ));
    let instances = [MeshInstanceDeformationAuthoring::new(
        Presence::Present(SkinLocalId::new(0)),
        Presence::Absent,
    )];
    let storage = write(
        DeformationAuthoringBatch::new(&[], &[], &[], &[], &instances),
        geometry.as_ref(),
    );
    assert!(matches!(
        relation_error(&storage, geometry.as_ref()),
        DeformationAuthoringSemanticError::InstanceSkinOutOfRange {
            instance: 0,
            skin: 0,
            skin_count: 0,
        }
    ));
}

#[test]
fn unselected_definitions_and_overrides_keep_their_writer_and_relation_obligations() {
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 0),
    )];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let geometry = geometry(GeometryAuthoringBatch::new(
        &meshes,
        &primitives,
        &[],
        &instances,
    ));
    let definitions = [0, 0].map(|identity| {
        MorphTargetDefinitionAuthoring::new(MorphTargetIdentity::new(identity), Presence::Absent)
    });
    let logical = [LogicalMorphAuthoring::new(
        AuthoringRange::new(0, 2),
        &[0.0; 2],
    )];
    let storage = write(
        DeformationAuthoringBatch::new(&[], &definitions, &logical, &[], &[]),
        geometry.as_ref(),
    );
    assert!(matches!(
        relation_error(&storage, geometry.as_ref()),
        DeformationAuthoringSemanticError::DuplicateMorphTargetIdentity {
            logical_mesh: 0,
            target: 1,
            identity: 0,
        }
    ));
    let construction = DeformationConstruction::measure(
        DeformationAuthoringBatch::new(&[], &definitions, &[], &[], &[]),
        geometry.as_ref(),
        &[1],
        SceneValidationLimits::default(),
        &mut TestControl::default(),
    )
    .unwrap();
    assert!(matches!(
        construction.build(&mut WriteControl::default()),
        Err(DeformationStorageBuildError::Semantic(
            DeformationAuthoringSemanticError::UnownedMorphDefinitions {
                owned: 0,
                definition_count: 2
            }
        ))
    ));
    let instances = [MeshInstanceDeformationAuthoring::new(
        Presence::Absent,
        Presence::Present(&[f32::NAN]),
    )];
    let construction = DeformationConstruction::measure(
        DeformationAuthoringBatch::new(&[], &[], &[], &[], &instances),
        geometry.as_ref(),
        &[1],
        SceneValidationLimits::default(),
        &mut TestControl::default(),
    )
    .unwrap();
    assert!(matches!(
        construction.build(&mut WriteControl::default()),
        Err(DeformationStorageBuildError::Semantic(
            DeformationAuthoringSemanticError::NonFiniteInstanceMorphWeight {
                instance: 0,
                target: 0
            }
        ))
    ));
}

type DeformationOperation = DirectStoreOperation<
    SceneConstructionOwner,
    SceneConstructionPhase,
    SceneConstructionUnit,
    TestDimension,
>;

#[allow(
    clippy::result_large_err,
    reason = "the physical harness preserves the bounded original construction rejection inline"
)]
fn with_direct_execution<R>(
    factory: &PhysicalStorageAccountFactory,
    maximum: u64,
    action: impl FnOnce(
        &mut DeformationOperation,
    ) -> Result<R, SceneConstructionRejection<TestDimension>>,
) -> Result<R, SceneConstructionRejection<TestDimension>> {
    let dimension: usize = 0;
    let limits = LedgerLimits::new(
        u64::MAX,
        [(
            TestDimension::SceneOutput,
            DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX),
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
    let mut operation = DeformationOperation::try_new(
        OperationControl::default(),
        limits,
        physical_account(factory, maximum),
        RetainedStoreSharePlan::new(dimension, dimension),
        policy,
    )
    .unwrap();
    let baseline = operation.account().snapshot();
    let result = action(&mut operation);
    // Every test releases the actual deformation owners before closing the operation.
    let released = operation.account().snapshot();
    assert!(!released.poisoned());
    assert_eq!(
        released.live_retained_bytes(),
        baseline.live_retained_bytes()
    );
    assert_eq!(
        released.live_retained_allocations(),
        baseline.live_retained_allocations(),
    );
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
    assert_eq!(finished.snapshot.as_ref().active_reservations(), 0);
    assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
    assert_eq!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(_)),
        requested.is_some(),
    );
    assert_eq!(factory.snapshot().live_accounts(), 1);
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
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

#[test]
#[allow(
    clippy::result_large_err,
    reason = "real retained-owner failures preserve the original construction rejection inline"
)]
fn actual_retained_deformation_outlives_source_and_releases_its_complete_backing() {
    let factory = PhysicalStorageAccountFactory::try_new(
        PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
    )
    .unwrap();
    with_direct_execution(&factory, 256, |operation| {
        let baseline = operation.account().snapshot();
        let retained = {
            let geometry = geometry(GeometryAuthoringBatch::empty());
            let name = String::from("骨架");
            let joints = vec![NodeLocalId::new(0)];
            let matrices = vec![Mat4::IDENTITY];
            let skins = vec![SkinAuthoring::new(
                Presence::Present(name.as_str()),
                &joints,
                &matrices,
                Presence::Present(NodeLocalId::new(0)),
                SkinMatrixSpaces::canonical(),
            )];
            let map = vec![1];
            let construction = DeformationConstruction::measure(
                DeformationAuthoringBatch::new(&skins, &[], &[], &[], &[]),
                geometry.as_ref(),
                &map,
                SceneValidationLimits::default(),
                &mut TestControl::default(),
            )
            .unwrap();
            operation
                .with_output_execution(|execution| retain_deformation(execution, construction))?
        };
        assert_eq!(retained.as_ref().skins.len(), 1);
        assert_eq!(retained.as_ref().names, "骨架".as_bytes());
        assert_eq!(retained.as_ref().joints, [StoredNodeIndex(1)]);
        assert_eq!(retained.as_ref().inverse_bind_matrices, [Mat4::IDENTITY]);
        let complete = operation.account().snapshot();
        assert!(complete.live_retained_bytes() > baseline.live_retained_bytes());
        // Four backing buffers and the actual shared owner header remain live together.
        assert_eq!(
            complete.live_retained_allocations() - baseline.live_retained_allocations(),
            5,
        );
        drop(retained);
        assert_eq!(
            operation.account().snapshot().live_retained_bytes(),
            baseline.live_retained_bytes()
        );
        assert_eq!(
            operation.account().snapshot().live_retained_allocations(),
            baseline.live_retained_allocations(),
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
#[allow(
    clippy::result_large_err,
    reason = "real retained-owner failures preserve the original construction rejection inline"
)]
fn rejected_actual_skin_write_releases_the_real_retained_reservation_and_buffers() {
    let factory = PhysicalStorageAccountFactory::try_new(
        PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
    )
    .unwrap();
    let result: Result<(), _> = with_direct_execution(&factory, 256, |operation| {
        let baseline = operation.account().snapshot();
        let geometry = geometry(GeometryAuthoringBatch::empty());
        let joints = [NodeLocalId::new(0)];
        let matrices = [Mat4 {
            cols: [[f32::NAN; 4]; 4],
        }];
        let skins = [SkinAuthoring::new(
            Presence::Present("骨架"),
            &joints,
            &matrices,
            Presence::Absent,
            SkinMatrixSpaces::canonical(),
        )];
        let construction = DeformationConstruction::measure(
            DeformationAuthoringBatch::new(&skins, &[], &[], &[], &[]),
            geometry.as_ref(),
            &[1],
            SceneValidationLimits::default(),
            &mut TestControl::default(),
        )
        .unwrap();
        let result = operation
            .with_output_execution(|execution| retain_deformation(execution, construction));
        let rejection = result.err().expect("the actual matrix write rejects NaN");
        assert!(matches!(
            rejection.scene_validation_error(),
            Some(crate::SceneValidationError::NonFiniteInverseBind { skin: 0, joint: 0 })
        ));
        assert!(!rejection.is_draft_built());
        assert_eq!(
            operation.account().snapshot().live_retained_bytes(),
            baseline.live_retained_bytes()
        );
        assert_eq!(
            operation.account().snapshot().live_retained_allocations(),
            baseline.live_retained_allocations(),
        );
        assert!(
            operation
                .account()
                .snapshot()
                .total_admitted_retained_allocations()
                > baseline.total_admitted_retained_allocations()
        );
        Err(rejection)
    });
    assert!(result.is_err());
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
