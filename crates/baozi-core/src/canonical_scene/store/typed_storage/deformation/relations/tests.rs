use super::*;
use crate::attribute::AttributeDomain;
use crate::canonical_scene::store::production::input::deformation::MorphTargetIdentity;
use crate::canonical_scene::store::typed_storage::finite::FiniteScalarPool;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    GeometryFixtureData, GeometryFixtures,
};
use crate::canonical_scene::store::typed_storage::{
    StoredAttribute, StoredAttributePayload, StoredAttributeSemantic, StoredLogicalMesh,
    StoredLogicalMeshIndex, StoredMeshInstance, StoredNode, StoredTangentConventions,
    StoredTransform, TextRange,
};
use crate::deform::{SkinMatrixCorrection, SkinMatrixSpace, SkinMatrixSpaces};
use crate::entity::AuthoredTransform;
use crate::geometry::TopologyKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interrupted(u64);

#[derive(Default)]
struct Control {
    completed: u64,
    reject_before: Option<u64>,
    omit_before: Option<u64>,
}

impl TypedStorageValidationControl for Control {
    type Error = Interrupted;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
        if self.reject_before == Some(self.completed) {
            return Err(Interrupted(self.completed));
        }
        if self.omit_before == Some(self.completed) {
            return Ok(None);
        }
        let result = action();
        self.completed += 1;
        Ok(Some(result))
    }
}

struct Fixture {
    storage: DeformationStorage,
    nodes: NodeStorage,
    geometry: GeometryStorage,
}

impl Fixture {
    fn validate(
        &self,
        control: &mut Control,
    ) -> Result<Result<bool, DeformationRelationError>, Interrupted> {
        let requirements = match self.storage.relation_requirements(control, u64::MAX)? {
            Ok(requirements) => requirements,
            Err(error) => return Ok(Err(error)),
        };
        let mut palette = [None; 2];
        let mut marks = [0; 2];
        let mut scratch = DeformationRelationScratch::new(
            &mut palette[..requirements.palette_maxima],
            &mut marks[..requirements.uniqueness_marks],
        );
        if !scratch.initialize(control)? {
            return Ok(Ok(false));
        }
        self.storage
            .validate_relations(control, &self.nodes, &self.geometry, &mut scratch)
    }
}

fn fixture() -> Fixture {
    fixture_with_geometry(|_| {})
}

fn fixture_with_geometry(change: impl FnOnce(&mut GeometryFixtureData)) -> Fixture {
    fixture_with_geometry_and_fields(change, |_, _| {})
}

fn fixture_with_geometry_and_fields(
    change: impl FnOnce(&mut GeometryFixtureData),
    mut change_fields: impl FnMut(usize, &mut Vec<StoredAttribute>),
) -> Fixture {
    let nodes = NodeStorage {
        nodes: vec![
            StoredNode {
                children: TableRange::new(0, 1),
                transform: StoredTransform::Synthetic,
                name: None,
                camera: None,
                light: None,
            },
            StoredNode {
                children: TableRange::new(1, 1),
                transform: StoredTransform::from_authored(AuthoredTransform::identity_trs()),
                name: None,
                camera: None,
                light: None,
            },
            StoredNode {
                children: TableRange::new(2, 0),
                transform: StoredTransform::from_authored(AuthoredTransform::identity_trs()),
                name: None,
                camera: None,
                light: None,
            },
        ],
        children: vec![StoredNodeIndex(1), StoredNodeIndex(2)],
        names: Vec::new(),
    };
    let mut fixtures = GeometryFixtures::new();
    let mut geometry = empty_geometry();
    for (index, vertices) in [3, 0, 1].into_iter().enumerate() {
        let mut attributes = vec![StoredAttribute {
            source_origin: None,
            semantic: StoredAttributeSemantic::Position,
            tangent_conventions: None,
            domain: AttributeDomain::Vertex,
            lanes: 3,
            element_count: vertices,
            payload: fixtures.field(StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(
                &[0.0; 9][..vertices as usize * 3],
            ))),
        }];
        if index == 0 {
            attributes.extend([
                StoredAttribute {
                    source_origin: None,
                    semantic: StoredAttributeSemantic::Normal,
                    tangent_conventions: None,
                    domain: AttributeDomain::Vertex,
                    lanes: 3,
                    element_count: vertices,
                    payload: fixtures.field(StoredAttributePayload::DenseF32(
                        FiniteScalarPool::fixture(&[0.0; 9]),
                    )),
                },
                StoredAttribute {
                    source_origin: None,
                    semantic: StoredAttributeSemantic::Tangent,
                    tangent_conventions: Some(StoredTangentConventions::UNKNOWN),
                    domain: AttributeDomain::Vertex,
                    lanes: 4,
                    element_count: vertices,
                    payload: fixtures.field(StoredAttributePayload::DenseF32(
                        FiniteScalarPool::fixture(&[0.0; 12]),
                    )),
                },
            ]);
        }
        change_fields(index, &mut attributes);
        geometry.primitives.push(fixtures.primitive(
            crate::canonical_scene::store::typed_storage::StoredPrimitiveView {
                topology: if index == 2 {
                    TopologyKind::Points
                } else {
                    TopologyKind::TriangleList
                },
                vertex_count: vertices,
                corner_count: vertices,
                face_count: u32::from(vertices != 0),
                material: crate::MaterialAssignment::Unspecified,
            },
            None,
            None,
            attributes,
            Vec::new(),
        ));
    }
    geometry.logical_meshes = vec![
        StoredLogicalMesh {
            primitives: TableRange::new(0, 2),
            name: None,
        },
        StoredLogicalMesh {
            primitives: TableRange::new(2, 1),
            name: None,
        },
    ];
    geometry.mesh_instances = vec![
        StoredMeshInstance {
            owner_node: StoredNodeIndex(1),
            logical_mesh: StoredLogicalMeshIndex(0),
        },
        StoredMeshInstance {
            owner_node: StoredNodeIndex(2),
            logical_mesh: StoredLogicalMeshIndex(0),
        },
        StoredMeshInstance {
            owner_node: StoredNodeIndex(1),
            logical_mesh: StoredLogicalMeshIndex(1),
        },
    ];
    let mut bind = Mat4::IDENTITY;
    bind.cols[0][0] = 0.0;
    bind.cols[1][0] = 0.5;
    bind.cols[3][1] = -0.0;
    let correction = SkinMatrixCorrection::new(
        SkinMatrixSpace::LogicalMeshLocalBind,
        SkinMatrixSpace::MeshInstanceLocal,
        bind,
    )
    .unwrap();
    let mut storage = empty_storage();
    storage.skins.push(StoredSkin {
        name: Some(TextRange(TableRange::new(0, 3))),
        joints: TableRange::new(0, 2),
        inverse_bind_matrices: TableRange::new(0, 2),
        skeleton_root: Some(StoredNodeIndex(1)),
        matrix_spaces: SkinMatrixSpaces::canonical().with_correction(correction),
    });
    storage.joints = vec![StoredNodeIndex(2), StoredNodeIndex(1)];
    storage.inverse_bind_matrices = vec![bind, Mat4::IDENTITY];
    storage.names = "rigλ".as_bytes().to_vec();
    storage.logical_morphs = vec![
        StoredLogicalMorph {
            definitions: TableRange::new(0, 2),
            default_weights: TableRange::new(0, 2),
        },
        StoredLogicalMorph {
            definitions: TableRange::new(2, 0),
            default_weights: TableRange::new(2, 0),
        },
    ];
    storage.morph_definitions = vec![
        StoredMorphDefinition {
            logical_mesh: StoredLogicalMeshIndex(0),
            target_ordinal: 0,
            stable_identity: MorphTargetIdentity::new(1),
            name: Some(TextRange(TableRange::new(3, 2))),
        },
        StoredMorphDefinition {
            logical_mesh: StoredLogicalMeshIndex(0),
            target_ordinal: 1,
            stable_identity: MorphTargetIdentity::new(0),
            name: Some(TextRange(TableRange::new(5, 0))),
        },
    ];
    storage.primitives = vec![
        StoredPrimitiveDeformation {
            influences: Some(StoredInfluenceRows {
                vertex_offsets: TableRange::new(0, 4),
                influences: TableRange::new(0, 3),
            }),
            morph_targets: TableRange::new(0, 2),
        },
        StoredPrimitiveDeformation {
            influences: Some(StoredInfluenceRows {
                vertex_offsets: TableRange::new(4, 1),
                influences: TableRange::new(3, 0),
            }),
            morph_targets: TableRange::new(2, 2),
        },
        StoredPrimitiveDeformation {
            influences: None,
            morph_targets: TableRange::new(4, 0),
        },
    ];
    storage.influence_vertex_offsets = vec![0, 2, 2, 3, 0];
    storage.influence_joints = vec![1, 0, 0];
    storage.influence_weights = vec![2.0, -0.0, 0.25];
    storage.influence_source_orders = vec![1, 0, 0];
    storage.morph_targets = vec![
        StoredMorphTarget {
            primitive: 0,
            target_ordinal: 0,
            deltas: TableRange::new(0, 3),
        },
        StoredMorphTarget {
            primitive: 0,
            target_ordinal: 1,
            deltas: TableRange::new(3, 0),
        },
        StoredMorphTarget {
            primitive: 1,
            target_ordinal: 0,
            deltas: TableRange::new(3, 1),
        },
        StoredMorphTarget {
            primitive: 1,
            target_ordinal: 1,
            deltas: TableRange::new(4, 0),
        },
    ];
    storage.morph_deltas = vec![
        StoredMorphDelta {
            target: StoredMorphTargetIndex(0),
            semantic: MorphDeltaSemantic::Position,
            payload: StoredMorphDeltaPayload::Dense(TableRange::new(0, 9)),
        },
        StoredMorphDelta {
            target: StoredMorphTargetIndex(0),
            semantic: MorphDeltaSemantic::Normal,
            payload: StoredMorphDeltaPayload::Sparse {
                logical_count: 3,
                indices: TableRange::new(0, 2),
                values: TableRange::new(9, 6),
            },
        },
        StoredMorphDelta {
            target: StoredMorphTargetIndex(0),
            semantic: MorphDeltaSemantic::Tangent,
            payload: StoredMorphDeltaPayload::Sparse {
                logical_count: 3,
                indices: TableRange::new(2, 0),
                values: TableRange::new(15, 0),
            },
        },
        StoredMorphDelta {
            target: StoredMorphTargetIndex(2),
            semantic: MorphDeltaSemantic::Position,
            payload: StoredMorphDeltaPayload::Dense(TableRange::new(15, 0)),
        },
    ];
    storage.morph_values = vec![
        -0.0, 0.0, 1.0, 2.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, -0.0, 0.0, 0.0,
    ];
    storage.morph_sparse_indices = vec![0, 2];
    storage.morph_weights = vec![-0.0, 2.0, -1.5, 0.5];
    storage.mesh_instances = vec![
        StoredMeshInstanceDeformation {
            skin: Some(StoredSkinIndex(0)),
            morph_weights: Some(TableRange::new(2, 2)),
        },
        StoredMeshInstanceDeformation {
            skin: None,
            morph_weights: None,
        },
        StoredMeshInstanceDeformation {
            skin: None,
            morph_weights: Some(TableRange::new(4, 0)),
        },
    ];
    change(&mut geometry);
    Fixture {
        storage,
        nodes,
        geometry: fixtures.finish(geometry).data,
    }
}

fn empty_storage() -> DeformationStorage {
    DeformationStorage {
        skins: Vec::new(),
        logical_morphs: Vec::new(),
        morph_definitions: Vec::new(),
        primitives: Vec::new(),
        morph_targets: Vec::new(),
        morph_deltas: Vec::new(),
        mesh_instances: Vec::new(),
        joints: Vec::new(),
        inverse_bind_matrices: Vec::new(),
        names: Vec::new(),
        influence_vertex_offsets: Vec::new(),
        influence_joints: Vec::new(),
        influence_weights: Vec::new(),
        influence_source_orders: Vec::new(),
        morph_weights: Vec::new(),
        morph_values: Vec::new(),
        morph_sparse_indices: Vec::new(),
    }
}

fn empty_geometry() -> GeometryFixtureData {
    GeometryFixtureData {
        logical_meshes: Vec::new(),
        primitives: Vec::new(),
        mesh_instances: Vec::new(),
        names: Vec::new(),
    }
}

fn semantic(fixture: &Fixture) -> DeformationAuthoringSemanticError {
    match fixture.validate(&mut Control::default()).unwrap() {
        Err(DeformationRelationError::Semantic(error)) => error,
        other => panic!("expected a typed source error, got {other:?}"),
    }
}

#[test]
fn actual_relations_use_only_exact_algorithm_scratch_and_preserve_payload_bits() {
    let fixture = fixture();
    let mut sizing = Control::default();
    let requirements = fixture
        .storage
        .relation_requirements(&mut sizing, 8)
        .unwrap()
        .unwrap();
    assert_eq!(requirements.palette_maxima, 2);
    assert_eq!(requirements.uniqueness_marks, 2); // Largest group, not the three-influence pool.
    assert_eq!(requirements.sizing_work, 8); // 2 logical + 3 primitive + 3 CSR groups.
    assert_eq!(sizing.completed, 8);
    assert_eq!(requirements.initialization_work_units(), Some(4));
    assert_eq!(requirements.relation_work(), 27);
    let mut control = Control::default();
    let allocations = allocation_counter::measure(|| {
        assert!(matches!(fixture.validate(&mut control), Ok(Ok(true))));
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
    assert_eq!(control.completed, 39); // Ws=8, Wi=4, Wr=27.
    assert_eq!(fixture.storage.influence_weights[0], 2.0);
    assert_eq!(
        fixture.storage.influence_weights[1].to_bits(),
        (-0.0_f32).to_bits()
    );
    assert_eq!(fixture.storage.morph_weights[2], -1.5);
    assert_eq!(
        fixture.storage.morph_values[0].to_bits(),
        (-0.0_f32).to_bits()
    );
    assert_eq!(fixture.storage.morph_sparse_indices, [0, 2]);
    assert_eq!(fixture.storage.inverse_bind_matrices[0].cols[0][0], 0.0);
    assert_eq!(fixture.storage.inverse_bind_matrices[0].cols[1][0], 0.5);
    assert_eq!(
        fixture.storage.inverse_bind_matrices[0].cols[3][1].to_bits(),
        (-0.0_f32).to_bits()
    );
    assert_eq!(
        fixture.storage.morph_definitions[0].stable_identity.value(),
        1
    );
    assert!(matches!(fixture.storage.morph_deltas[2].payload,
        StoredMorphDeltaPayload::Sparse { indices, values, .. }
            if indices.is_empty() && values.is_empty()));
    assert!(fixture.storage.primitives[1].influences.is_some());
    assert!(fixture.storage.primitives[2].influences.is_none());
    assert!(
        fixture.storage.mesh_instances[2]
            .morph_weights
            .unwrap()
            .is_empty()
    );
    assert!(fixture.storage.mesh_instances[1].morph_weights.is_none());
}

#[test]
fn sizing_checks_the_same_remaining_work_before_each_actual_action() {
    let fixture = fixture();
    for remaining in 0..8 {
        let mut control = Control::default();
        assert!(matches!(
            fixture.storage.relation_requirements(&mut control, remaining),
            Ok(Err(DeformationRelationError::Semantic(
                DeformationAuthoringSemanticError::LimitExceeded {
                    limit: DeformationAuthoringLimit::Work,
                    actual,
                    maximum,
                }
            ))) if actual == remaining + 1 && maximum == remaining
        ));
        assert_eq!(control.completed, remaining);
    }
    let mut exact = Control::default();
    assert_eq!(
        fixture
            .storage
            .relation_requirements(&mut exact, 8)
            .unwrap()
            .unwrap()
            .sizing_work,
        8
    );
    assert_eq!(exact.completed, 8);
}

#[test]
fn every_sizing_initialization_and_relation_action_is_interruptible() {
    let fixture = fixture();
    for prefix in 0..39 {
        let mut rejected = Control {
            reject_before: Some(prefix),
            ..Control::default()
        };
        assert!(matches!(fixture.validate(&mut rejected), Err(Interrupted(at)) if at == prefix));
        assert_eq!(rejected.completed, prefix);
        let mut omitted = Control {
            omit_before: Some(prefix),
            ..Control::default()
        };
        assert!(matches!(
            fixture.validate(&mut omitted),
            Ok(Err(DeformationRelationError::Invariant)) | Ok(Ok(false))
        ));
        assert_eq!(omitted.completed, prefix);
    }
    let mut exact = Control {
        reject_before: Some(39),
        ..Control::default()
    };
    assert!(matches!(fixture.validate(&mut exact), Ok(Ok(true))));
    assert_eq!(exact.completed, 39);
}

#[test]
fn identity_and_source_order_permutations_keep_original_group_coordinates() {
    let mut duplicate = fixture();
    duplicate.storage.morph_definitions[1].stable_identity = MorphTargetIdentity::new(1);
    assert!(matches!(
        semantic(&duplicate),
        DeformationAuthoringSemanticError::DuplicateMorphTargetIdentity {
            logical_mesh: 0,
            target: 1,
            identity: 1,
        }
    ));
    let mut outside = fixture();
    outside.storage.morph_definitions[0].stable_identity = MorphTargetIdentity::new(2);
    assert!(matches!(
        semantic(&outside),
        DeformationAuthoringSemanticError::MorphTargetIdentityOutOfRange {
            logical_mesh: 0,
            target: 0,
            identity: 2,
            target_count: 2,
        }
    ));
    let mut duplicate = fixture();
    duplicate.storage.influence_source_orders[1] = 1;
    assert!(matches!(
        semantic(&duplicate),
        DeformationAuthoringSemanticError::DuplicateInfluenceSourceOrder {
            primitive: 0,
            vertex: 0,
            source_order: 1,
        }
    ));
    let mut outside = fixture();
    outside.storage.influence_source_orders[2] = 1;
    assert!(matches!(
        semantic(&outside),
        DeformationAuthoringSemanticError::InfluenceSourceOrderOutOfRange {
            primitive: 0,
            vertex: 2,
            influence: 2,
            source_order: 1,
            row_width: 1,
        }
    ));
    // The valid fixture reuses identities 0/1 in definitions and several separate vertex groups.
    assert!(matches!(
        fixture().validate(&mut Control::default()),
        Ok(Ok(true))
    ));
}

#[test]
fn skin_relations_check_actual_nonsynthetic_nodes_with_skin_local_coordinates() {
    for bad in [0, 3, u32::MAX] {
        let mut fixture = fixture();
        fixture.storage.joints[1] = StoredNodeIndex(bad);
        assert!(matches!(semantic(&fixture),
            DeformationAuthoringSemanticError::JointNodeOutOfRange {
                skin: 0, joint: 1, node, node_count: 2,
            } if node == bad));
        fixture.storage.joints[1] = StoredNodeIndex(1);
        fixture.storage.skins[0].skeleton_root = Some(StoredNodeIndex(bad));
        assert!(matches!(semantic(&fixture),
            DeformationAuthoringSemanticError::SkeletonRootOutOfRange {
                skin: 0, node, node_count: 2,
            } if node == bad));
    }
}

#[test]
fn actual_geometry_widths_and_instance_widths_produce_typed_errors() {
    let mismatch = fixture_with_geometry(|geometry| {
        geometry.mesh_instances.pop();
    });
    assert!(matches!(
        semantic(&mismatch),
        DeformationAuthoringSemanticError::GeometryTableCardinality {
            expected: 2,
            actual: 3,
            ..
        }
    ));
    let mut mismatch = fixture();
    mismatch.storage.primitives[1].morph_targets = TableRange::new(2, 1);
    assert!(matches!(
        semantic(&mismatch),
        DeformationAuthoringSemanticError::PrimitiveMorphTargetCountMismatch {
            primitive: 1,
            expected: 2,
            actual: 1,
        }
    ));
    let mismatch = fixture_with_geometry(|geometry| geometry.primitives[0].vertex_count = 4);
    assert!(matches!(
        semantic(&mismatch),
        DeformationAuthoringSemanticError::InfluenceOffsetCountMismatch {
            primitive: 0,
            expected: 5,
            actual: 4,
        }
    ));
    let mut mismatch = fixture();
    mismatch.storage.morph_deltas[0].payload =
        StoredMorphDeltaPayload::Dense(TableRange::new(0, 6));
    assert!(matches!(
        semantic(&mismatch),
        DeformationAuthoringSemanticError::DenseMorphScalarCount {
            primitive: 0,
            target: 0,
            semantic: MorphDeltaSemantic::Position,
            expected: 9,
            actual: 6,
        }
    ));
    let mut mismatch = fixture();
    if let StoredMorphDeltaPayload::Sparse { logical_count, .. } =
        &mut mismatch.storage.morph_deltas[1].payload
    {
        *logical_count = 2;
    }
    assert!(matches!(
        semantic(&mismatch),
        DeformationAuthoringSemanticError::SparseMorphLogicalCount {
            primitive: 0,
            target: 0,
            semantic: MorphDeltaSemantic::Normal,
            expected: 3,
            actual: 2,
        }
    ));
    let mut mismatch = fixture();
    mismatch.storage.mesh_instances[2].morph_weights = Some(TableRange::new(2, 1));
    assert!(matches!(
        semantic(&mismatch),
        DeformationAuthoringSemanticError::InstanceMorphWidth {
            instance: 2,
            expected: 0,
            actual: 1,
        }
    ));
}

#[test]
fn each_delta_requires_its_base_semantic_even_for_an_empty_sparse_stream() {
    let missing = fixture_with_geometry_and_fields(
        |_| {},
        |primitive, attributes| {
            if primitive == 0 {
                attributes[1].semantic = StoredAttributeSemantic::Texcoord(0);
            }
        },
    );
    assert!(matches!(
        semantic(&missing),
        DeformationAuthoringSemanticError::MorphBaseAttributeMissing {
            primitive: 0,
            target: 0,
            delta: 1,
            semantic: MorphDeltaSemantic::Normal,
        }
    ));
    let missing = fixture_with_geometry_and_fields(
        |_| {},
        |primitive, attributes| {
            if primitive == 0 {
                attributes[2].semantic = StoredAttributeSemantic::Texcoord(0);
            }
        },
    );
    assert!(matches!(missing.storage.morph_deltas[2].payload,
        StoredMorphDeltaPayload::Sparse { indices, values, .. }
            if indices.is_empty() && values.is_empty()));
    assert!(matches!(
        semantic(&missing),
        DeformationAuthoringSemanticError::MorphBaseAttributeMissing {
            primitive: 0,
            target: 0,
            delta: 2,
            semantic: MorphDeltaSemantic::Tangent,
        }
    ));
}

#[test]
fn every_instance_checks_its_own_skin_against_the_shared_palette_maximum() {
    let mut fixture = fixture();
    fixture.storage.skins.push(StoredSkin {
        name: None,
        joints: TableRange::new(2, 1),
        inverse_bind_matrices: TableRange::new(2, 1),
        skeleton_root: None,
        matrix_spaces: SkinMatrixSpaces::canonical(),
    });
    fixture.storage.joints.push(StoredNodeIndex(1));
    fixture.storage.inverse_bind_matrices.push(Mat4::IDENTITY);
    fixture.storage.mesh_instances[1].skin = Some(StoredSkinIndex(1));
    assert!(matches!(
        semantic(&fixture),
        DeformationAuthoringSemanticError::PaletteJointOutOfRange {
            instance: 1,
            logical_mesh: 0,
            skin: 1,
            joint_count: 1,
            primitive: 0,
            influence: 0,
            palette_joint: 1,
        }
    ));
    fixture.storage.skins[1].joints = TableRange::new(2, 2);
    fixture.storage.skins[1].inverse_bind_matrices = TableRange::new(2, 2);
    fixture.storage.joints.push(StoredNodeIndex(2));
    fixture.storage.inverse_bind_matrices.push(Mat4::IDENTITY);
    assert!(matches!(
        fixture.validate(&mut Control::default()),
        Ok(Ok(true))
    ));
    fixture.storage.mesh_instances[1].skin = Some(StoredSkinIndex(2));
    assert!(matches!(
        semantic(&fixture),
        DeformationAuthoringSemanticError::InstanceSkinOutOfRange {
            instance: 1,
            skin: 2,
            skin_count: 2,
        }
    ));
}

#[test]
fn zero_weight_palette_maxima_keep_primitive_local_locations_and_first_equal_values() {
    let mut invalid = fixture();
    invalid.storage.influence_weights[2] = 0.0;
    invalid.storage.influence_joints[2] = 2;
    assert!(matches!(
        semantic(&invalid),
        DeformationAuthoringSemanticError::PaletteJointOutOfRange {
            instance: 0,
            logical_mesh: 0,
            skin: 0,
            joint_count: 2,
            primitive: 0,
            influence: 2,
            palette_joint: 2,
        }
    ));
    invalid.storage.influence_joints[0] = 2;
    assert!(matches!(
        semantic(&invalid),
        DeformationAuthoringSemanticError::PaletteJointOutOfRange {
            primitive: 0,
            influence: 0,
            palette_joint: 2,
            ..
        }
    ));
    let mut invalid = fixture();
    invalid.storage.primitives[2].influences = Some(StoredInfluenceRows {
        vertex_offsets: TableRange::new(5, 2),
        influences: TableRange::new(3, 1),
    });
    invalid
        .storage
        .influence_vertex_offsets
        .extend_from_slice(&[0, 1]);
    invalid.storage.influence_joints.push(2);
    invalid.storage.influence_weights.push(0.0);
    invalid.storage.influence_source_orders.push(0);
    invalid.storage.mesh_instances[2].skin = Some(StoredSkinIndex(0));
    assert!(matches!(
        semantic(&invalid),
        DeformationAuthoringSemanticError::PaletteJointOutOfRange {
            instance: 2,
            logical_mesh: 1,
            skin: 0,
            joint_count: 2,
            primitive: 2,
            influence: 0,
            palette_joint: 2,
        }
    ));
    // Unskinned influences still require their source-order permutation, but select no palette.
    invalid.storage.mesh_instances[2].skin = None;
    invalid.storage.influence_joints[3] = u32::MAX;
    assert!(matches!(
        invalid.validate(&mut Control::default()),
        Ok(Ok(true))
    ));
}

#[test]
fn no_influence_payload_needs_no_palette_slots_but_still_checks_instance_skins() {
    for present in [false, true] {
        let mut fixture = fixture();
        if present {
            fixture.storage.primitives[0]
                .influences
                .as_mut()
                .unwrap()
                .influences = TableRange::new(0, 0);
            fixture.storage.primitives[1]
                .influences
                .as_mut()
                .unwrap()
                .influences = TableRange::new(0, 0);
            fixture.storage.influence_vertex_offsets.fill(0);
        } else {
            for primitive in &mut fixture.storage.primitives {
                primitive.influences = None;
            }
            fixture.storage.influence_vertex_offsets.clear();
        }
        fixture.storage.influence_joints.clear();
        fixture.storage.influence_weights.clear();
        fixture.storage.influence_source_orders.clear();
        let requirements = fixture
            .storage
            .relation_requirements(&mut Control::default(), 8)
            .unwrap()
            .unwrap();
        assert_eq!(requirements.palette_maxima, 0);
        assert_eq!(requirements.uniqueness_marks, 2);
        assert_eq!(requirements.sizing_work, if present { 8 } else { 5 });
        assert_eq!(requirements.initialization_work_units(), Some(2));
        assert_eq!(requirements.relation_work(), if present { 24 } else { 21 });
        assert!(matches!(
            fixture.validate(&mut Control::default()),
            Ok(Ok(true))
        ));
        fixture.storage.mesh_instances[1].skin = Some(StoredSkinIndex(1));
        assert!(matches!(
            semantic(&fixture),
            DeformationAuthoringSemanticError::InstanceSkinOutOfRange { instance: 1, .. }
        ));
    }
}

#[test]
fn scratch_shortages_and_private_bad_ranges_are_distinct_from_source_errors() {
    let fixture = fixture();
    let mut palette = [Some(PaletteJointLocation {
        primitive: u32::MAX,
        influence: u32::MAX,
        palette_joint: u32::MAX,
    }); 2];
    let mut marks = [u64::MAX; 2];
    let mut scratch = DeformationRelationScratch::new(&mut palette, &mut marks);
    let mut control = Control::default();
    assert!(scratch.initialize(&mut control).unwrap());
    assert_eq!(control.completed, 4);
    assert_eq!(scratch.palette_maxima, &[None, None]);
    assert_eq!(scratch.uniqueness_marks, &[0, 0]);
    let mut short = DeformationRelationScratch::new(&mut palette, &mut marks[..1]);
    assert!(matches!(
        fixture.storage.validate_relations(
            &mut Control::default(),
            &fixture.nodes,
            &fixture.geometry,
            &mut short,
        ),
        Ok(Err(DeformationRelationError::Invariant))
    ));
    let mut short = DeformationRelationScratch::new(&mut palette[..1], &mut marks);
    assert!(matches!(
        fixture.storage.validate_relations(
            &mut Control::default(),
            &fixture.nodes,
            &fixture.geometry,
            &mut short,
        ),
        Ok(Err(DeformationRelationError::Invariant))
    ));
    let mut invalid = fixture;
    invalid.storage.logical_morphs[0].definitions = TableRange::new(usize::MAX, 2);
    let mut control = Control::default();
    let error = invalid
        .storage
        .relation_requirements(&mut control, 1)
        .unwrap()
        .unwrap_err();
    assert!(matches!(error, DeformationRelationError::Invariant));
    assert!(error.into_authoring().is_none());
    assert_eq!(control.completed, 1); // The failing checked range action did execute.
    let source_error = DeformationRelationError::Semantic(
        DeformationAuthoringSemanticError::InstanceSkinOutOfRange {
            instance: 2,
            skin: 3,
            skin_count: 1,
        },
    );
    assert!(matches!(
        source_error.into_authoring(),
        Some(DeformationAuthoringSemanticError::InstanceSkinOutOfRange {
            instance: 2,
            skin: 3,
            skin_count: 1,
        })
    ));
}

#[test]
fn empty_actual_domain_has_zero_sizing_initialization_relations_and_allocations() {
    let storage = empty_storage();
    let geometry = GeometryFixtures::new().finish(empty_geometry()).data;
    let nodes = fixture().nodes;
    let mut control = Control::default();
    let allocations = allocation_counter::measure(|| {
        let requirements = storage
            .relation_requirements(&mut control, 0)
            .unwrap()
            .unwrap();
        assert_eq!(requirements.palette_maxima, 0);
        assert_eq!(requirements.uniqueness_marks, 0);
        assert_eq!(requirements.sizing_work, 0);
        assert_eq!(requirements.initialization_work_units(), Some(0));
        assert_eq!(requirements.relation_work(), 0);
        let mut scratch = DeformationRelationScratch::new(&mut [], &mut []);
        assert!(scratch.initialize(&mut control).unwrap());
        assert!(matches!(
            storage.validate_relations(&mut control, &nodes, &geometry, &mut scratch),
            Ok(Ok(true))
        ));
    });
    assert_eq!(control.completed, 0);
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
}

#[test]
fn empty_vertex_groups_and_morph_groups_need_no_uniqueness_or_palette_slots() {
    let mut fixture = fixture();
    for logical in &mut fixture.storage.logical_morphs {
        logical.definitions = TableRange::new(0, 0);
        logical.default_weights = TableRange::new(0, 0);
    }
    fixture.storage.morph_definitions.clear();
    fixture.storage.names.truncate(3); // Only the skin name remains owned.
    fixture.storage.morph_targets.clear();
    fixture.storage.morph_deltas.clear();
    fixture.storage.morph_values.clear();
    fixture.storage.morph_sparse_indices.clear();
    fixture.storage.morph_weights.clear();
    for primitive in &mut fixture.storage.primitives {
        primitive.morph_targets = TableRange::new(0, 0);
        if let Some(rows) = &mut primitive.influences {
            rows.influences = TableRange::new(0, 0);
        }
    }
    fixture.storage.influence_vertex_offsets.fill(0);
    fixture.storage.influence_joints.clear();
    fixture.storage.influence_weights.clear();
    fixture.storage.influence_source_orders.clear();
    for instance in &mut fixture.storage.mesh_instances {
        if instance.morph_weights.is_some() {
            instance.morph_weights = Some(TableRange::new(0, 0));
        }
    }
    let requirements = fixture
        .storage
        .relation_requirements(&mut Control::default(), 8)
        .unwrap()
        .unwrap();
    assert_eq!(requirements.palette_maxima, 0);
    assert_eq!(requirements.uniqueness_marks, 0);
    assert_eq!(requirements.initialization_work_units(), Some(0));
    assert_eq!(requirements.sizing_work, 8);
    assert_eq!(requirements.relation_work(), 14);
    assert!(matches!(
        fixture.validate(&mut Control::default()),
        Ok(Ok(true))
    ));
}

#[test]
fn implicit_defaults_need_no_physical_deformation_actions_on_nonempty_geometry() {
    let mut fixture = fixture();
    fixture.storage = empty_storage();
    assert!(!fixture.geometry.logical_meshes().is_empty());
    assert!(!fixture.geometry.primitives().is_empty());
    assert!(!fixture.geometry.mesh_instances().is_empty());
    let mut control = Control::default();
    let requirements = fixture
        .storage
        .relation_requirements(&mut control, 0)
        .unwrap()
        .unwrap();
    assert_eq!(requirements.palette_maxima, 0);
    assert_eq!(requirements.uniqueness_marks, 0);
    assert_eq!(requirements.sizing_work, 0);
    assert_eq!(requirements.initialization_work_units(), Some(0));
    assert_eq!(requirements.relation_work(), 0);
    assert!(matches!(fixture.validate(&mut control), Ok(Ok(true))));
    assert_eq!(control.completed, 0);

    // One explicit aligned row is an explicit store, not implicit absence for missing rows.
    fixture
        .storage
        .mesh_instances
        .push(StoredMeshInstanceDeformation {
            skin: None,
            morph_weights: None,
        });
    assert!(matches!(
        semantic(&fixture),
        DeformationAuthoringSemanticError::GeometryTableCardinality {
            table: "logical morphs",
            expected: 2,
            actual: 0,
        }
    ));
}
