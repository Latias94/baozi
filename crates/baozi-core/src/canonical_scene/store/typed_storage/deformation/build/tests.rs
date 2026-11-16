use std::convert::Infallible;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::SceneValidationLimits;
use crate::attribute::{AttributeDomain, AttributeSemantic};
use crate::canonical_scene::store::production::{
    AuthoringRange, CanonicalAuthoringControl, DeformationAuthoringBatch,
    GeometryAttributeAuthoring, GeometryAuthoringBatch, GeometryLogicalMeshAuthoring,
    GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
    InfluenceAuthoring, InfluenceRowsAuthoring, LogicalMeshLocalId, LogicalMorphAuthoring,
    MeshInstanceDeformationAuthoring, MorphDeltaAuthoring, MorphTargetDefinitionAuthoring,
    NodeLocalId, PrimitiveDeformationAuthoring, PrimitiveMorphTargetAuthoring,
    ScopedAuthoringControl, SkinLocalId,
};
use crate::canonical_scene::store::typed_storage::GeometryStorage;
use crate::canonical_scene::store::typed_storage::geometry::build::GeometryConstruction;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    finish_output, fixture_operation,
};
use crate::deform::{SkinMatrixCorrection, SkinMatrixSpace};

use super::super::error::{DeformationAuthoringFailure, DeformationStorageBuildError};
use super::*;

#[derive(Default)]
struct AuthoringControl {
    completed: usize,
}

impl CanonicalAuthoringControl for AuthoringControl {
    type Error = Infallible;
    type Reservation = u64;

    fn poll(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn run_unit<R>(&mut self, mut action: impl FnMut() -> R) -> Result<R, Self::Error> {
        let result = action();
        self.completed += 1;
        Ok(result)
    }

    fn reserve_scratch(&mut self, bytes: u64) -> Result<Self::Reservation, Self::Error> {
        panic!("deformation measurement must not reserve scratch: {bytes}")
    }

    fn validate_scratch(&mut self, _reservation: &Self::Reservation) -> Result<(), Self::Error> {
        panic!("deformation measurement has no scratch reservation")
    }

    fn resize_scratch(
        &mut self,
        reservation: &mut Self::Reservation,
        required_bytes: u64,
    ) -> Result<(), Self::Error> {
        let _ = (reservation, required_bytes);
        panic!("deformation measurement must not resize scratch")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interrupted(usize);

#[derive(Default)]
struct Control {
    completed: usize,
    string_completed: usize,
    reject_before: Option<usize>,
    panic_before: Option<usize>,
}

impl Control {
    fn execute<R>(&mut self, string: bool, action: impl FnOnce() -> R) -> Result<R, Interrupted> {
        if self.reject_before == Some(self.completed) {
            return Err(Interrupted(self.completed));
        }
        if self.panic_before == Some(self.completed) {
            // Bypass the global panic hook so the allocation probe measures the build
            // buffers and the caught payload, without test-output capture allocations.
            std::panic::resume_unwind(Box::new(Interrupted(self.completed)));
        }
        let result = action();
        self.completed += 1;
        self.string_completed += usize::from(string);
        Ok(result)
    }
}

impl TypedStorageBuildControl for Control {
    type Error = Interrupted;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        self.execute(false, action)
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
            self.execute(true, || ())?;
        }
        self.execute(true, action)
    }
}

fn retain_geometry(
    input: GeometryAuthoringBatch<'_>,
    authored_node_count: usize,
    limits: SceneValidationLimits,
) -> GeometryStorage {
    let mut operation = fixture_operation();
    let geometry = operation
        .with_output_execution(|execution| {
            let construction = GeometryConstruction::measure(
                input,
                limits,
                &mut ScopedAuthoringControl::new(execution),
            )
            .unwrap();
            execution
                .with_output_storage(|storage| construction.retain(storage, authored_node_count))
        })
        .unwrap();
    finish_output(operation, geometry)
}

fn with_fixture<T>(
    action: impl FnOnce(&GeometryStorage, usize, DeformationAuthoringBatch<'_>) -> T,
) -> T {
    let limits = SceneValidationLimits::default();
    let authored_node_count = 3;
    let geometry = {
        let meshes = [
            GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2)),
            GeometryLogicalMeshAuthoring::new(AuthoringRange::new(2, 1)),
        ];
        let positions = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let attributes = [GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        )];
        let geometry_primitives = [
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleList,
                Presence::Absent,
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(0, 1),
            ),
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::Points,
                Presence::Absent,
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(1, 0),
            ),
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::Points,
                Presence::Absent,
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(1, 0),
            ),
        ];
        let geometry_instances = [
            GeometryMeshInstanceAuthoring::new(NodeLocalId::new(2), LogicalMeshLocalId::new(0)),
            GeometryMeshInstanceAuthoring::new(NodeLocalId::new(1), LogicalMeshLocalId::new(0)),
            GeometryMeshInstanceAuthoring::new(NodeLocalId::new(2), LogicalMeshLocalId::new(1)),
            GeometryMeshInstanceAuthoring::new(NodeLocalId::new(1), LogicalMeshLocalId::new(1)),
        ];
        retain_geometry(
            GeometryAuthoringBatch::new(
                &meshes,
                &geometry_primitives,
                &attributes,
                &geometry_instances,
            ),
            authored_node_count,
            limits,
        )
    };

    let joints = [NodeLocalId::new(0), NodeLocalId::new(2)];
    let mut second_inverse_bind = Mat4::IDENTITY;
    second_inverse_bind.cols[0][1] = f32::from_bits(1);
    second_inverse_bind.cols[2][3] = -0.0;
    let inverse_bind_matrices = [Mat4::IDENTITY, second_inverse_bind];
    let mut correction_matrix = Mat4::IDENTITY;
    correction_matrix.cols[3][0] = -0.0;
    let correction = SkinMatrixCorrection::new(
        SkinMatrixSpace::LogicalMeshLocalBind,
        SkinMatrixSpace::MeshInstanceLocal,
        correction_matrix,
    )
    .unwrap();
    let skins = [
        SkinAuthoring::new(
            Presence::Present("骨架"),
            &joints,
            &inverse_bind_matrices,
            Presence::Present(NodeLocalId::new(2)),
            SkinMatrixSpaces::canonical().with_correction(correction),
        ),
        SkinAuthoring::new(
            Presence::Present(""),
            &[],
            &[],
            Presence::Absent,
            SkinMatrixSpaces::canonical(),
        ),
        SkinAuthoring::new(
            Presence::Absent,
            &[],
            &[],
            Presence::Absent,
            SkinMatrixSpaces::canonical(),
        ),
    ];
    let definitions = [
        MorphTargetDefinitionAuthoring::new(MorphTargetIdentity::new(1), Presence::Present("")),
        MorphTargetDefinitionAuthoring::new(MorphTargetIdentity::new(0), Presence::Present("眉")),
    ];
    let defaults = [-0.0, 0.75];
    let logical_morphs = [
        LogicalMorphAuthoring::new(AuthoringRange::new(0, 2), &defaults),
        LogicalMorphAuthoring::new(AuthoringRange::new(2, 0), &[]),
    ];
    let dense = [f32::from_bits(1), -0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let sparse_indices = [1];
    let sparse_values = [-0.0, 0.0, 0.0];
    let first_deltas = [
        MorphDeltaAuthoring::new(
            MorphDeltaSemantic::Position,
            MorphDeltaPayloadAuthoring::Dense { values: &dense },
        ),
        MorphDeltaAuthoring::new(
            MorphDeltaSemantic::Normal,
            MorphDeltaPayloadAuthoring::Sparse {
                logical_count: 3,
                indices: &sparse_indices,
                values: &sparse_values,
            },
        ),
    ];
    let empty_tangent = [MorphDeltaAuthoring::new(
        MorphDeltaSemantic::Tangent,
        MorphDeltaPayloadAuthoring::Sparse {
            logical_count: 3,
            indices: &[],
            values: &[],
        },
    )];
    let empty_position = [MorphDeltaAuthoring::new(
        MorphDeltaSemantic::Position,
        MorphDeltaPayloadAuthoring::Sparse {
            logical_count: 0,
            indices: &[],
            values: &[],
        },
    )];
    let first_targets = [
        PrimitiveMorphTargetAuthoring::new(&first_deltas),
        PrimitiveMorphTargetAuthoring::new(&empty_tangent),
    ];
    let second_targets = [
        PrimitiveMorphTargetAuthoring::new(&empty_position),
        PrimitiveMorphTargetAuthoring::new(&[]),
    ];
    let influence_offsets = [0, 2, 2, 3];
    let influences = [
        InfluenceAuthoring::new(1, 0.25, 1),
        InfluenceAuthoring::new(0, -0.0, 0),
        InfluenceAuthoring::new(1, 2.0, 0),
    ];
    let primitives = [
        PrimitiveDeformationAuthoring::new(
            Presence::Present(InfluenceRowsAuthoring::new(&influence_offsets, &influences)),
            &first_targets,
        ),
        PrimitiveDeformationAuthoring::new(
            Presence::Present(InfluenceRowsAuthoring::new(&[0], &[])),
            &second_targets,
        ),
        PrimitiveDeformationAuthoring::new(Presence::Absent, &[]),
    ];
    let overrides = [4.0, -0.0];
    let instances = [
        MeshInstanceDeformationAuthoring::new(
            Presence::Present(SkinLocalId::new(0)),
            Presence::Present(&overrides),
        ),
        MeshInstanceDeformationAuthoring::new(
            Presence::Present(SkinLocalId::new(0)),
            Presence::Absent,
        ),
        MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Present(&[])),
        MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent),
    ];
    let input = DeformationAuthoringBatch::new(
        &skins,
        &definitions,
        &logical_morphs,
        &primitives,
        &instances,
    );
    action(&geometry, authored_node_count, input)
}

#[test]
fn build_owns_exact_source_bits_presence_order_and_seventeen_compact_buffers() {
    let (mut storage, plan, control) = with_fixture(|geometry, authored_node_count, input| {
        let mut authoring = AuthoringControl::default();
        let construction = DeformationConstruction::measure(
            input,
            geometry,
            authored_node_count,
            SceneValidationLimits::default(),
            &mut authoring,
        )
        .unwrap();
        let plan = construction.shape;
        assert_eq!(plan.row_counts(), [3, 2, 2, 3, 4, 4, 4]);
        assert_eq!(plan.payload_counts(), [2, 2, 9, 5, 3, 3, 3, 4, 12, 1]);
        assert_eq!(plan.work().unwrap(), 66);
        let mut control = Control::default();
        assert_eq!(authoring.completed, 22);
        assert_eq!(construction.entity_count(), 13);
        assert_eq!(construction.edge_count(), 15);
        assert_eq!(construction.reference_count(), 15);
        assert_eq!(construction.semantic_cell_count(), 90);
        assert_eq!(construction.scratch_bytes(), 0);
        let storage = construction.build(&mut control).unwrap().0;
        (storage, plan, control)
    });
    // Original authoring buffers and construction borrows have left scope. All following slices
    // borrow the new owner, including the three separate contiguous influence columns.
    assert_eq!(control.completed, 66);
    assert_eq!(control.string_completed, plan.name_bytes());
    assert_eq!(plan.name_bytes(), 9);
    assert_eq!(storage.names, "骨架眉".as_bytes());
    assert_eq!(
        storage.skins[0].name.unwrap().get(&storage.names),
        Some("骨架")
    );
    assert_eq!(storage.skins[1].name.unwrap().get(&storage.names), Some(""));
    assert!(storage.skins[2].name.is_none());
    assert_eq!(storage.skins[0].skeleton_root, Some(StoredNodeIndex(3)));
    assert_eq!(storage.joints, [StoredNodeIndex(1), StoredNodeIndex(3)]);
    assert_eq!(storage.inverse_bind_matrices[1].cols[0][1].to_bits(), 1);
    assert_eq!(
        storage.inverse_bind_matrices[1].cols[2][3].to_bits(),
        (-0.0_f32).to_bits()
    );
    assert_eq!(
        storage.skins[0]
            .matrix_spaces
            .correction()
            .unwrap()
            .matrix()
            .cols[3][0]
            .to_bits(),
        (-0.0_f32).to_bits(),
    );
    assert_eq!(storage.morph_definitions[0].stable_identity.value(), 1);
    assert_eq!(storage.morph_definitions[1].stable_identity.value(), 0);
    assert_eq!(storage.morph_definitions[0].target_ordinal, 0);
    assert_eq!(storage.morph_definitions[1].target_ordinal, 1);
    assert_eq!(
        storage.morph_definitions[0]
            .name
            .unwrap()
            .get(&storage.names),
        Some("")
    );
    assert_eq!(
        storage.morph_definitions[1]
            .name
            .unwrap()
            .get(&storage.names),
        Some("眉")
    );
    assert_eq!(storage.logical_morphs[0].definitions, TableRange::new(0, 2));
    assert_eq!(storage.logical_morphs[1].definitions, TableRange::new(2, 0));

    let rows = storage.primitives[0].influences.unwrap();
    assert_eq!(
        rows.vertex_offsets
            .get(&storage.influence_vertex_offsets)
            .unwrap(),
        [0, 2, 2, 3]
    );
    assert_eq!(
        rows.influences.get(&storage.influence_joints).unwrap(),
        [1, 0, 1]
    );
    let borrowed_weights = TableRange::<f32>::new(rows.influences.start(), rows.influences.len())
        .get(&storage.influence_weights)
        .unwrap();
    assert_eq!(borrowed_weights[1].to_bits(), (-0.0_f32).to_bits());
    assert_eq!(borrowed_weights[2], 2.0);
    assert_eq!(
        rows.influences
            .get(&storage.influence_source_orders)
            .unwrap(),
        [1, 0, 0]
    );
    let empty_rows = storage.primitives[1].influences.unwrap();
    assert_eq!(
        empty_rows
            .vertex_offsets
            .get(&storage.influence_vertex_offsets)
            .unwrap(),
        [0]
    );
    assert!(empty_rows.influences.is_empty());
    assert!(storage.primitives[2].influences.is_none());

    assert_eq!(storage.morph_deltas[0].target, StoredMorphTargetIndex(0));
    assert!(matches!(
        storage.morph_deltas[0].payload,
        StoredMorphDeltaPayload::Dense(_)
    ));
    assert_eq!(storage.morph_values[0].to_bits(), 1);
    assert_eq!(storage.morph_values[1].to_bits(), (-0.0_f32).to_bits());
    let StoredMorphDeltaPayload::Sparse {
        logical_count,
        indices,
        values,
    } = storage.morph_deltas[1].payload
    else {
        panic!("explicit sparse zero must stay sparse");
    };
    assert_eq!(logical_count, 3);
    assert_eq!(indices.get(&storage.morph_sparse_indices).unwrap(), [1]);
    assert_eq!(
        values.get(&storage.morph_values).unwrap()[0].to_bits(),
        (-0.0_f32).to_bits()
    );
    let StoredMorphDeltaPayload::Sparse {
        logical_count,
        indices,
        values,
    } = storage.morph_deltas[2].payload
    else {
        panic!("an empty sparse stream must stay present");
    };
    assert_eq!(logical_count, 3);
    assert!(indices.is_empty() && values.is_empty());
    assert!(storage.morph_targets[3].deltas.is_empty());
    assert_eq!(storage.morph_targets[2].primitive, 1);
    assert_eq!(storage.morph_targets[2].target_ordinal, 0);

    assert_eq!(
        storage.logical_morphs[0].default_weights,
        TableRange::new(0, 2)
    );
    assert_eq!(
        storage.mesh_instances[0].morph_weights,
        Some(TableRange::new(2, 2))
    );
    assert_eq!(storage.mesh_instances[0].skin, Some(StoredSkinIndex(0)));
    assert!(storage.mesh_instances[1].morph_weights.is_none());
    assert_eq!(
        storage.mesh_instances[2].morph_weights,
        Some(TableRange::new(4, 0))
    );
    assert!(storage.mesh_instances[3].morph_weights.is_none());
    assert_eq!(storage.morph_weights[0].to_bits(), (-0.0_f32).to_bits());
    assert_eq!(storage.morph_weights[3].to_bits(), (-0.0_f32).to_bits());
    assert_eq!(
        DeformationStorageShape::for_storage(&storage).unwrap(),
        plan
    );

    // Increasing allocator capacity cannot increase the initialized canonical footprint.
    let canonical_bytes = plan.canonical_bytes().unwrap();
    storage.skins.reserve(20);
    storage.morph_values.reserve(100);
    assert_eq!(
        DeformationStorageShape::for_storage(&storage)
            .unwrap()
            .canonical_bytes()
            .unwrap(),
        canonical_bytes
    );
}

#[test]
fn actual_geometry_rows_define_deformation_table_cardinality() {
    with_fixture(|geometry, authored_node_count, input| {
        for (logical, primitives, instances, table, expected, actual) in [
            (
                &input.logical_meshes()[..1],
                input.primitives(),
                input.mesh_instances(),
                "logical morphs",
                2,
                1,
            ),
            (
                input.logical_meshes(),
                &input.primitives()[..2],
                input.mesh_instances(),
                "primitive deformation",
                3,
                2,
            ),
            (
                input.logical_meshes(),
                input.primitives(),
                &input.mesh_instances()[..3],
                "mesh instance deformation",
                4,
                3,
            ),
        ] {
            let result = DeformationConstruction::measure(
                DeformationAuthoringBatch::new(
                    input.skins(),
                    input.morph_target_definitions(),
                    logical,
                    primitives,
                    instances,
                ),
                geometry,
                authored_node_count,
                SceneValidationLimits::default(),
                &mut AuthoringControl::default(),
            );
            assert!(matches!(
                result,
                Err(DeformationAuthoringFailure::Semantic(
                    DeformationAuthoringSemanticError::GeometryTableCardinality {
                        table: actual_table,
                        expected: actual_expected,
                        actual: actual_count,
                    }
                )) if actual_table == table && actual_expected == expected && actual_count == actual
            ));
        }
    });
}

#[test]
fn every_materialization_action_releases_partial_buffers_on_control_failure_and_unwind() {
    with_fixture(|geometry, authored_node_count, input| {
        let measure = || {
            DeformationConstruction::measure(
                input,
                geometry,
                authored_node_count,
                SceneValidationLimits::default(),
                &mut AuthoringControl::default(),
            )
            .unwrap()
        };
        for before in 0..66 {
            let construction = measure();
            let mut control = Control {
                reject_before: Some(before),
                ..Control::default()
            };
            let allocations = allocation_counter::measure(|| {
                assert!(matches!(construction.build(&mut control),
                    Err(DeformationStorageBuildError::Storage(TypedStorageBuildError::Control(Interrupted(completed))))
                    if completed == before));
            });
            assert_eq!(control.completed, before);
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);

            let construction = measure();
            let mut control = Control {
                panic_before: Some(before),
                ..Control::default()
            };
            let allocations = allocation_counter::measure(|| {
                let unwind = catch_unwind(AssertUnwindSafe(|| construction.build(&mut control)));
                assert!(unwind.is_err());
                drop(unwind);
            });
            assert_eq!(control.completed, before);
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);
        }
    });
}

#[test]
fn affine_bind_and_inline_correction_preserve_shear_reflection_and_singular_bits() {
    let joints = [NodeLocalId::new(1)];
    let mut inverse = Mat4::IDENTITY;
    inverse.cols[0][0] = -2.0;
    inverse.cols[1][0] = 0.5;
    inverse.cols[2][2] = 0.0;
    inverse.cols[0][3] = -0.0;
    inverse.cols[1][2] = -0.0;
    let matrices = [inverse];
    let mut correction_matrix = Mat4::IDENTITY;
    correction_matrix.cols[1][0] = -0.75;
    correction_matrix.cols[2][2] = -3.0;
    correction_matrix.cols[3][0] = f32::from_bits(1);
    let correction = SkinMatrixCorrection::new(
        SkinMatrixSpace::LogicalMeshLocalBind,
        SkinMatrixSpace::MeshInstanceLocal,
        correction_matrix,
    )
    .unwrap();
    let skin = SkinAuthoring::new(
        Presence::Present(""),
        &joints,
        &matrices,
        Presence::Present(NodeLocalId::new(0)),
        SkinMatrixSpaces::canonical().with_correction(correction),
    );
    let mut authoring = AuthoringControl::default();
    let limits = SceneValidationLimits::default();
    let authored_node_count = 2;
    let geometry = retain_geometry(GeometryAuthoringBatch::empty(), authored_node_count, limits);
    let skins = [skin];
    let construction = DeformationConstruction::measure(
        DeformationAuthoringBatch::new(&skins, &[], &[], &[], &[]),
        &geometry,
        authored_node_count,
        limits,
        &mut authoring,
    )
    .unwrap();
    assert_eq!(construction.semantic_cell_count(), 33);
    assert_eq!(construction.work().unwrap(), 3);
    let mut control = Control::default();
    let storage = construction.build(&mut control).unwrap().0;
    assert_eq!(control.completed, 3);
    assert_eq!(control.string_completed, 0);
    assert_eq!(storage.skins[0].name.unwrap().get(&storage.names), Some(""));
    assert_eq!(storage.skins[0].skeleton_root, Some(StoredNodeIndex(1)));
    assert_eq!(storage.joints, [StoredNodeIndex(2)]);
    for (actual, expected) in storage.inverse_bind_matrices[0]
        .cols
        .into_iter()
        .flatten()
        .zip(inverse.cols.into_iter().flatten())
    {
        assert_eq!(actual.to_bits(), expected.to_bits());
    }
    let actual_correction = storage.skins[0]
        .matrix_spaces
        .correction()
        .unwrap()
        .matrix();
    for (actual, expected) in actual_correction
        .cols
        .into_iter()
        .flatten()
        .zip(correction_matrix.cols.into_iter().flatten())
    {
        assert_eq!(actual.to_bits(), expected.to_bits());
    }
}

#[test]
fn empty_deformation_has_seventeen_empty_capacities_and_only_its_initialized_header() {
    let limits = SceneValidationLimits::default();
    let authored_node_count = 0;
    let geometry = retain_geometry(GeometryAuthoringBatch::empty(), authored_node_count, limits);
    fn check(geometry: &GeometryStorage, authored_node_count: usize) {
        let limits = SceneValidationLimits::default();
        let mut authoring = AuthoringControl::default();
        let construction = DeformationConstruction::measure(
            DeformationAuthoringBatch::empty(),
            geometry,
            authored_node_count,
            limits,
            &mut authoring,
        )
        .unwrap();
        let plan = construction.shape;
        assert_eq!(
            plan.capacities()
                .unwrap()
                .map(|capacity| capacity.desired_capacity()),
            [0; 17]
        );
        assert_eq!(plan.work().unwrap(), 0);
        assert_eq!(
            plan.canonical_bytes().unwrap(),
            std::mem::size_of::<DeformationStorage>() as u64
        );
        let mut control = Control::default();
        let (storage, backing) = construction.build(&mut control).unwrap();
        assert!(storage.is_implicit_default());
        assert_eq!(backing, 0);
        assert_eq!(control.completed, 0);
        assert_eq!(
            DeformationStorageShape::for_storage(&storage).unwrap(),
            plan
        );
    }
    check(&geometry, authored_node_count);
    with_fixture(|geometry, authored_node_count, _| check(geometry, authored_node_count));
}

#[test]
fn checked_shapes_reject_unrepresentable_rows_and_capacity_overflow() {
    assert!(
        std::mem::size_of::<DeformationStorageShape>() < std::mem::size_of::<[CapacityPlan; 17]>()
    );
    assert!(
        DeformationStorageShape::for_shape([u64::from(u32::MAX) + 1, 0, 0, 0, 0, 0, 0], [0; 10])
            .is_err()
    );
    assert!(DeformationStorageShape::for_shape([0; 7], [u64::MAX; 10]).is_err());
    assert!(matches!(
        DeformationStorageShape::canonical_bytes_for_shape([u64::MAX; 7], [u64::MAX; 10]),
        Err(StorePlanError::SizeOverflow)
    ));
}

fn write_input(
    geometry: &GeometryStorage,
    authored_node_count: usize,
    input: DeformationAuthoringBatch<'_>,
) -> DeformationBuildResult<DeformationStorage, Interrupted> {
    DeformationConstruction::measure(
        input,
        geometry,
        authored_node_count,
        SceneValidationLimits::default(),
        &mut AuthoringControl::default(),
    )
    .unwrap()
    .build(&mut Control::default())
    .map(|result| result.0)
}

fn writer_error(
    geometry: &GeometryStorage,
    authored_node_count: usize,
    input: DeformationAuthoringBatch<'_>,
) -> Semantic {
    match write_input(geometry, authored_node_count, input) {
        Err(DeformationStorageBuildError::Semantic(error)) => error,
        Err(error) => panic!("expected typed authoring failure, got {error:?}"),
        Ok(_) => panic!("malformed local input was accepted by the writer"),
    }
}

#[test]
fn aligned_tables_default_independently_without_erasing_explicit_presence() {
    with_fixture(|geometry, authored_node_count, input| {
        let logical = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[]); 2];
        let primitives = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[]); 3];
        let instances =
            [MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent); 4];
        for mask in 0..8 {
            let storage = write_input(
                geometry,
                authored_node_count,
                DeformationAuthoringBatch::new(
                    input.skins(),
                    &[],
                    if mask & 1 == 0 { &[] } else { &logical },
                    if mask & 2 == 0 { &[] } else { &primitives },
                    if mask & 4 == 0 { &[] } else { &instances },
                ),
            )
            .unwrap();
            assert_eq!(storage.logical_morphs.len(), 2);
            assert_eq!(storage.primitives.len(), 3);
            assert_eq!(storage.mesh_instances.len(), 4);
            assert!(
                storage
                    .logical_morphs
                    .iter()
                    .all(|row| row.definitions.is_empty() && row.default_weights.is_empty())
            );
            assert!(
                storage
                    .primitives
                    .iter()
                    .all(|row| row.influences.is_none() && row.morph_targets.is_empty())
            );
            assert!(
                storage
                    .mesh_instances
                    .iter()
                    .all(|row| row.skin.is_none() && row.morph_weights.is_none())
            );
            assert_eq!(storage.skins.len(), 3);
        }
        let explicit_primitives = [
            primitives[0],
            PrimitiveDeformationAuthoring::new(
                Presence::Present(InfluenceRowsAuthoring::new(&[0], &[])),
                &[],
            ),
            primitives[2],
        ];
        let explicit_instances = [
            MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Present(&[])),
            instances[1],
            instances[2],
            instances[3],
        ];
        let storage = write_input(
            geometry,
            authored_node_count,
            DeformationAuthoringBatch::new(
                &[],
                &[],
                &[],
                &explicit_primitives,
                &explicit_instances,
            ),
        )
        .unwrap();
        assert!(storage.primitives[1].influences.is_some());
        assert_eq!(storage.influence_vertex_offsets, [0]);
        assert!(storage.mesh_instances[0].morph_weights.is_some());
        assert!(storage.mesh_instances[0].morph_weights.unwrap().is_empty());
        assert!(storage.mesh_instances[1].morph_weights.is_none());

        let invalid_instances = [
            instances[0],
            instances[1],
            MeshInstanceDeformationAuthoring::new(
                Presence::Present(SkinLocalId::new(0)),
                Presence::Absent,
            ),
            instances[3],
        ];
        let storage = write_input(
            geometry,
            authored_node_count,
            DeformationAuthoringBatch::new(&[], &[], &[], &[], &invalid_instances),
        )
        .unwrap();
        // Skin existence is an actual-table relation. The writer preserves the original ID
        // so a late typed rejection can identify the authored instance after DraftBuilt.
        assert!(storage.skins.is_empty());
        assert_eq!(storage.mesh_instances[2].skin, Some(StoredSkinIndex(0)));
    });
}

#[test]
fn omitted_logical_rows_still_reject_unowned_definitions() {
    with_fixture(|geometry, authored_node_count, input| {
        assert!(matches!(
            writer_error(
                geometry,
                authored_node_count,
                DeformationAuthoringBatch::new(
                    &[],
                    input.morph_target_definitions(),
                    &[],
                    &[],
                    &[],
                )
            ),
            Semantic::UnownedMorphDefinitions {
                owned: 0,
                definition_count: 2
            }
        ));
        let empty_geometry = retain_geometry(
            GeometryAuthoringBatch::empty(),
            authored_node_count,
            SceneValidationLimits::default(),
        );
        assert!(matches!(
            writer_error(
                &empty_geometry,
                authored_node_count,
                DeformationAuthoringBatch::new(
                    &[],
                    input.morph_target_definitions(),
                    &[],
                    &[],
                    &[],
                )
            ),
            Semantic::UnownedMorphDefinitions {
                owned: 0,
                definition_count: 2
            }
        ));
    });
}

#[test]
fn skin_writes_reject_original_local_ids_bind_shape_and_numeric_values() {
    with_fixture(|geometry, authored_node_count, _| {
        let matrix = [Mat4::IDENTITY];
        let joint = [NodeLocalId::new(0)];
        let error = |joints: &[NodeLocalId], binds: &[Mat4], root| {
            let skins = [SkinAuthoring::new(
                Presence::Absent,
                joints,
                binds,
                root,
                SkinMatrixSpaces::canonical(),
            )];
            writer_error(
                geometry,
                authored_node_count,
                DeformationAuthoringBatch::new(&skins, &[], &[], &[], &[]),
            )
        };
        for node in [3, u32::MAX] {
            let invalid_joint = [NodeLocalId::new(node)];
            assert!(matches!(
                error(&invalid_joint, &matrix, Presence::Absent),
                Semantic::JointNodeOutOfRange {
                    skin: 0,
                    joint: 0,
                    node: actual,
                    node_count: 3,
                } if actual == node
            ));
            assert!(matches!(
                error(&joint, &matrix, Presence::Present(NodeLocalId::new(node))),
                Semantic::SkeletonRootOutOfRange {
                    skin: 0,
                    node: actual,
                    node_count: 3,
                } if actual == node
            ));
        }
        assert!(matches!(
            error(&joint, &[], Presence::Absent),
            Semantic::InverseBindCountMismatch {
                skin: 0,
                joint_count: 1,
                inverse_bind_count: 0
            }
        ));
        let mut bad = Mat4::IDENTITY;
        bad.cols[1][2] = f32::INFINITY;
        assert!(matches!(
            error(&joint, &[bad], Presence::Absent),
            Semantic::NonFiniteInverseBind { skin: 0, joint: 0 }
        ));
        bad = Mat4::IDENTITY;
        bad.cols[0][3] = f32::from_bits(1);
        assert!(matches!(
            error(&joint, &[bad], Presence::Absent),
            Semantic::NonAffineInverseBind { skin: 0, joint: 0 }
        ));
    });
}

#[test]
fn correction_write_checks_spaces_finiteness_and_exact_affinity() {
    with_fixture(|geometry, authored_node_count, _| {
        let error = |correction| {
            let skins = [SkinAuthoring::new(
                Presence::Absent,
                &[],
                &[],
                Presence::Absent,
                SkinMatrixSpaces::canonical().with_correction(correction),
            )];
            writer_error(
                geometry,
                authored_node_count,
                DeformationAuthoringBatch::new(&skins, &[], &[], &[], &[]),
            )
        };
        let correction = SkinMatrixCorrection::new(
            SkinMatrixSpace::Scene,
            SkinMatrixSpace::JointLocal,
            Mat4::IDENTITY,
        )
        .unwrap();
        assert!(matches!(
            error(correction),
            Semantic::ContradictorySkinCorrectionSpaces {
                skin: 0,
                from: SkinMatrixSpace::Scene,
                to: SkinMatrixSpace::JointLocal,
                expected_from: SkinMatrixSpace::LogicalMeshLocalBind,
                expected_to: SkinMatrixSpace::MeshInstanceLocal,
            }
        ));
        let mut correction = SkinMatrixCorrection::new(
            SkinMatrixSpace::LogicalMeshLocalBind,
            SkinMatrixSpace::MeshInstanceLocal,
            Mat4::IDENTITY,
        )
        .unwrap();
        let mut bad = Mat4::IDENTITY;
        bad.cols[3][1] = f32::NAN;
        correction.corrupt_matrix_for_test(bad);
        assert!(matches!(
            error(correction),
            Semantic::NonFiniteSkinCorrection { skin: 0 }
        ));
        bad = Mat4::IDENTITY;
        bad.cols[2][3] = 1.0;
        correction.corrupt_matrix_for_test(bad);
        assert!(matches!(
            error(correction),
            Semantic::NonAffineSkinCorrection { skin: 0 }
        ));
    });
}

#[test]
fn names_fail_at_the_original_utf8_byte_and_owner_coordinates() {
    with_fixture(|geometry, authored_node_count, _| {
        let skins = [SkinAuthoring::new(
            Presence::Present("骨\u{85}"),
            &[],
            &[],
            Presence::Absent,
            SkinMatrixSpaces::canonical(),
        )];
        assert!(matches!(
            writer_error(
                geometry,
                authored_node_count,
                DeformationAuthoringBatch::new(&skins, &[], &[], &[], &[],)
            ),
            Semantic::InvalidSkinName {
                skin: 0,
                source: EntityNameError::ControlCharacter { offset: 3 }
            }
        ));
        let definitions = [MorphTargetDefinitionAuthoring::new(
            MorphTargetIdentity::new(0),
            Presence::Present("眉\n"),
        )];
        let logical = [
            LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[]),
            LogicalMorphAuthoring::new(AuthoringRange::new(0, 1), &[0.0]),
        ];
        assert!(matches!(
            writer_error(
                geometry,
                authored_node_count,
                DeformationAuthoringBatch::new(&[], &definitions, &logical, &[], &[],)
            ),
            Semantic::InvalidMorphTargetName {
                logical_mesh: 1,
                target: 0,
                source: EntityNameError::ControlCharacter { offset: 3 }
            }
        ));
        let name = "x".repeat(MAX_ENTITY_NAME_BYTES + 1);
        let skins = [SkinAuthoring::new(
            Presence::Present(&name),
            &[],
            &[],
            Presence::Absent,
            SkinMatrixSpaces::canonical(),
        )];
        assert!(matches!(
            writer_error(
                geometry,
                authored_node_count,
                DeformationAuthoringBatch::new(&skins, &[], &[], &[], &[],)
            ),
            Semantic::InvalidSkinName {
                skin: 0,
                source: EntityNameError::TooLong {
                    actual: 1025,
                    maximum: 1024
                }
            }
        ));
    });
}

#[test]
fn logical_writes_close_ranges_ownership_width_and_every_default_weight() {
    with_fixture(|geometry, authored_node_count, input| {
        let error = |logical: &[LogicalMorphAuthoring<'_>]| {
            writer_error(
                geometry,
                authored_node_count,
                DeformationAuthoringBatch::new(
                    &[],
                    input.morph_target_definitions(),
                    logical,
                    &[],
                    &[],
                ),
            )
        };
        let mut logical = [input.logical_meshes()[0], input.logical_meshes()[1]];
        logical[0] = LogicalMorphAuthoring::new(AuthoringRange::new(1, 1), &[0.0]);
        assert!(matches!(
            error(&logical),
            Semantic::MorphDefinitionRangeOrder {
                logical_mesh: 0,
                expected: 0,
                actual: 1
            }
        ));
        logical[0] = LogicalMorphAuthoring::new(AuthoringRange::new(0, 3), &[0.0; 3]);
        assert!(matches!(
            error(&logical),
            Semantic::MorphDefinitionRangeOutOfRange {
                logical_mesh: 0,
                offset: 0,
                end: 3,
                definition_count: 2
            }
        ));
        logical[0] = LogicalMorphAuthoring::new(AuthoringRange::new(0, 2), &[0.0]);
        assert!(matches!(
            error(&logical),
            Semantic::LogicalMorphWidthMismatch {
                logical_mesh: 0,
                definition_count: 2,
                default_count: 1
            }
        ));
        logical[0] = LogicalMorphAuthoring::new(AuthoringRange::new(0, 2), &[0.0, f32::NAN]);
        assert!(matches!(
            error(&logical),
            Semantic::NonFiniteDefaultMorphWeight {
                logical_mesh: 0,
                target: 1
            }
        ));
    });
}

#[test]
fn csr_writes_check_boundaries_and_all_unskinned_influence_weights() {
    with_fixture(|geometry, authored_node_count, _| {
        let influences = [
            InfluenceAuthoring::new(0, 0.0, 0),
            InfluenceAuthoring::new(0, 1.0, 1),
        ];
        let error = |offsets, influences| {
            let primitives = [
                PrimitiveDeformationAuthoring::new(Presence::Absent, &[]),
                PrimitiveDeformationAuthoring::new(
                    Presence::Present(InfluenceRowsAuthoring::new(offsets, influences)),
                    &[],
                ),
                PrimitiveDeformationAuthoring::new(Presence::Absent, &[]),
            ];
            writer_error(
                geometry,
                authored_node_count,
                DeformationAuthoringBatch::new(&[], &[], &[], &primitives, &[]),
            )
        };
        assert!(matches!(
            error(&[1, 2], &influences),
            Semantic::InfluenceFirstOffset {
                primitive: 1,
                actual: 1
            }
        ));
        assert!(matches!(
            error(&[0, 1, 3], &influences),
            Semantic::InfluenceOffsetOutOfRange {
                primitive: 1,
                position: 2,
                offset: 3,
                influence_count: 2
            }
        ));
        assert!(matches!(
            error(&[0, 2, 1, 2], &influences),
            Semantic::InfluenceOffsetOrder {
                primitive: 1,
                position: 2,
                previous: 2,
                current: 1
            }
        ));
        assert!(matches!(
            error(&[0, 1], &influences),
            Semantic::InfluenceFinalOffset {
                primitive: 1,
                expected: 2,
                actual: 1
            }
        ));
        let bad = [influences[0], InfluenceAuthoring::new(0, f32::NAN, 1)];
        assert!(matches!(
            error(&[0, 2], &bad),
            Semantic::NonFiniteInfluenceWeight {
                primitive: 1,
                influence: 1
            }
        ));
        let bad = [influences[0], InfluenceAuthoring::new(0, -1.0, 1)];
        assert!(matches!(
            error(&[0, 2], &bad),
            Semantic::NegativeInfluenceWeight {
                primitive: 1,
                influence: 1
            }
        ));
    });
}

#[test]
fn morph_writes_check_sparse_shape_indices_semantic_order_and_unselected_values() {
    with_fixture(|geometry, authored_node_count, _| {
        let error = |deltas: &[MorphDeltaAuthoring<'_>]| {
            let targets = [
                PrimitiveMorphTargetAuthoring::new(&[]),
                PrimitiveMorphTargetAuthoring::new(deltas),
            ];
            let primitives = [
                PrimitiveDeformationAuthoring::new(Presence::Absent, &[]),
                PrimitiveDeformationAuthoring::new(Presence::Absent, &targets),
                PrimitiveDeformationAuthoring::new(Presence::Absent, &[]),
            ];
            writer_error(
                geometry,
                authored_node_count,
                DeformationAuthoringBatch::new(&[], &[], &[], &primitives, &[]),
            )
        };
        fn sparse<'a>(indices: &'a [u32], values: &'a [f32]) -> MorphDeltaAuthoring<'a> {
            MorphDeltaAuthoring::new(
                MorphDeltaSemantic::Normal,
                MorphDeltaPayloadAuthoring::Sparse {
                    logical_count: 3,
                    indices,
                    values,
                },
            )
        }
        assert!(matches!(
            error(&[sparse(&[0], &[0.0; 2])]),
            Semantic::SparseMorphScalarCount {
                primitive: 1,
                target: 1,
                semantic: MorphDeltaSemantic::Normal,
                index_count: 1,
                actual: 2
            }
        ));
        assert!(matches!(
            error(&[sparse(&[3], &[0.0; 3])]),
            Semantic::SparseMorphIndexOutOfRange {
                primitive: 1,
                target: 1,
                semantic: MorphDeltaSemantic::Normal,
                element: 0,
                index: 3,
                logical_count: 3
            }
        ));
        assert!(matches!(
            error(&[sparse(&[1, 1], &[0.0; 6])]),
            Semantic::SparseMorphIndexOrder {
                primitive: 1,
                target: 1,
                semantic: MorphDeltaSemantic::Normal,
                element: 1
            }
        ));
        assert!(matches!(
            error(&[sparse(&[0], &[0.0, 0.0, f32::INFINITY])]),
            Semantic::NonFiniteMorphDelta {
                primitive: 1,
                target: 1,
                semantic: MorphDeltaSemantic::Normal,
                scalar: 2
            }
        ));
        assert!(matches!(
            error(&[sparse(&[], &[]), sparse(&[], &[])]),
            Semantic::DuplicateMorphSemantic {
                primitive: 1,
                target: 1,
                delta: 1,
                semantic: MorphDeltaSemantic::Normal
            }
        ));
        let position = MorphDeltaAuthoring::new(
            MorphDeltaSemantic::Position,
            MorphDeltaPayloadAuthoring::Sparse {
                logical_count: 3,
                indices: &[],
                values: &[],
            },
        );
        assert!(matches!(
            error(&[sparse(&[], &[]), position]),
            Semantic::MorphSemanticOrder {
                primitive: 1,
                target: 1,
                delta: 1
            }
        ));
        let dense = MorphDeltaAuthoring::new(
            MorphDeltaSemantic::Position,
            MorphDeltaPayloadAuthoring::Dense {
                values: &[0.0, f32::NAN, 0.0],
            },
        );
        assert!(matches!(
            error(&[dense]),
            Semantic::NonFiniteMorphDelta {
                primitive: 1,
                target: 1,
                semantic: MorphDeltaSemantic::Position,
                scalar: 1
            }
        ));
    });
}

#[test]
fn unskinned_overrides_check_all_explicit_weights() {
    with_fixture(|geometry, authored_node_count, _| {
        let instances = [
            MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent),
            MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent),
            MeshInstanceDeformationAuthoring::new(
                Presence::Absent,
                Presence::Present(&[0.0, f32::NAN]),
            ),
            MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent),
        ];
        assert!(matches!(
            writer_error(
                geometry,
                authored_node_count,
                DeformationAuthoringBatch::new(&[], &[], &[], &[], &instances,)
            ),
            Semantic::NonFiniteInstanceMorphWeight {
                instance: 2,
                target: 1
            }
        ));
    });
}

#[test]
fn semantic_name_rejection_consumes_its_completed_action_and_releases_partial_buffers() {
    with_fixture(|geometry, authored_node_count, _| {
        let skins = [SkinAuthoring::new(
            Presence::Present("骨\n"),
            &[],
            &[],
            Presence::Absent,
            SkinMatrixSpaces::canonical(),
        )];
        let construction = DeformationConstruction::measure(
            DeformationAuthoringBatch::new(&skins, &[], &[], &[], &[]),
            geometry,
            authored_node_count,
            SceneValidationLimits::default(),
            &mut AuthoringControl::default(),
        )
        .unwrap();
        let mut control = Control::default();
        let observed = allocation_counter::measure(|| {
            assert!(matches!(
                construction.build(&mut control),
                Err(DeformationStorageBuildError::Semantic(
                    Semantic::InvalidSkinName {
                        skin: 0,
                        source: EntityNameError::ControlCharacter { offset: 3 },
                    }
                ))
            ));
        });
        // One skin row, three copied UTF-8 bytes, then the completed rejecting string action.
        assert_eq!(control.completed, 5);
        assert_eq!(control.string_completed, 4);
        assert_eq!(observed.count_current, 0);
        assert_eq!(observed.bytes_current, 0);
    });
}
