use super::*;
use crate::attribute::AttributeDomain;
use crate::canonical_scene::store::construction::TestDimension;
use crate::canonical_scene::store::typed_storage::deformation::{
    DeformationStorage, StoredMorphDelta, StoredMorphDeltaPayload, StoredMorphTarget,
    StoredMorphTargetIndex, StoredPrimitiveDeformation,
};
use crate::canonical_scene::store::typed_storage::finite::FiniteScalarPool;
use crate::canonical_scene::store::typed_storage::{
    GeometryStorage, StoredLogicalMesh, StoredPrimitive, StoredPrimitiveView, TableRange,
};
use crate::deform::MorphDeltaSemantic;

#[derive(Default)]
struct Control {
    completed: u64,
    reject: bool,
}

impl TypedStorageBuildControl for Control {
    type Error = StoreRuntimeError<TestDimension>;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        if self.reject {
            return Err(StoreRuntimeError::ConstructionInvariantUnverified);
        }
        self.completed += 1;
        Ok(action())
    }

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        TypedStorageBuildControl::run_unit(self, action)
    }
}

impl crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl
    for Control
{
    type Error = StoreRuntimeError<TestDimension>;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
        TypedStorageBuildControl::run_unit(self, action).map(Some)
    }
}

fn source() -> (GeometryStorage, DeformationStorage) {
    let primitive: StoredPrimitive = StoredPrimitiveView {
        topology: crate::geometry::TopologyKind::TriangleList,
        vertex_count: 3,
        corner_count: 3,
        face_count: 1,
        polygon_boundaries: None,
        indices: None,
        material: crate::MaterialAssignment::Unspecified,
        attributes: TableRange::new(0, 0),
    }
    .into();
    let geometry = GeometryStorage {
        logical_meshes: vec![StoredLogicalMesh {
            primitives: TableRange::new(0, 2),
            name: None,
        }],
        primitives: vec![primitive; 2].into(),
        attributes: Vec::new(),
        mesh_instances: Vec::new(),
        names: Vec::new(),
        f32_values: FiniteScalarPool::fixture(&[]),
        f64_values: FiniteScalarPool::fixture(&[]),
        u32_values: Vec::new().into(),
        i32_values: Vec::new(),
    };
    let deformation = DeformationStorage {
        skins: Vec::new(),
        logical_morphs: Vec::new(),
        morph_definitions: Vec::new(),
        primitives: vec![
            StoredPrimitiveDeformation {
                influences: None,
                morph_targets: TableRange::new(0, 0),
            },
            StoredPrimitiveDeformation {
                influences: None,
                morph_targets: TableRange::new(0, 1),
            },
        ],
        morph_targets: vec![StoredMorphTarget {
            primitive: 1,
            target_ordinal: 0,
            deltas: TableRange::new(0, 1),
        }],
        morph_deltas: vec![StoredMorphDelta {
            target: StoredMorphTargetIndex(0),
            semantic: MorphDeltaSemantic::Position,
            payload: StoredMorphDeltaPayload::Sparse {
                logical_count: 3,
                indices: TableRange::new(0, 0),
                values: TableRange::new(0, 0),
            },
        }],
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
    };
    (geometry, deformation)
}

#[test]
fn tangent_preflight_rejects_every_geometric_morph_delta_only_on_the_selected_target() {
    let (geometry, mut source) = source();
    for semantic in [
        MorphDeltaSemantic::Position,
        MorphDeltaSemantic::Normal,
        MorphDeltaSemantic::Tangent,
    ] {
        source.morph_deltas[0].semantic = semantic;
        assert!(
            check_morph_dependencies(&source, &geometry, 0, |_| true, &mut Control::default())
                .is_ok()
        );
        assert!(matches!(
            check_morph_dependencies(&source, &geometry, 1, |_| true, &mut Control::default()),
            Err(SceneEditRejection::MorphDependency { semantic: actual }) if actual == semantic
        ));
        assert_eq!(source.morph_deltas.len(), 1);
        assert!(source.morph_values.is_empty());
    }
    source.morph_targets[0].deltas = TableRange::new(0, 0);
    let mut control = Control::default();
    assert!(check_morph_dependencies(&source, &geometry, 1, |_| true, &mut control).is_ok());
    assert_eq!(control.completed, 2);
    let mut control = Control {
        reject: true,
        ..Control::default()
    };
    assert!(matches!(
        check_morph_dependencies(&source, &geometry, 1, |_| true, &mut control),
        Err(SceneEditRejection::Runtime(_))
    ));
    assert_eq!(control.completed, 0);
}

#[test]
fn implicit_morph_dependencies_keep_geometry_bounds_and_controlled_inspection() {
    let (geometry, mut deformation) = source();
    deformation.primitives.clear();
    deformation.morph_targets.clear();
    deformation.morph_deltas.clear();
    for target in 0..geometry.primitives.len() {
        let mut control = Control::default();
        assert!(
            check_morph_dependencies(&deformation, &geometry, target, |_| true, &mut control)
                .is_ok()
        );
        assert_eq!(control.completed, 1);
    }
    assert!(matches!(
        check_morph_dependencies(
            &deformation,
            &geometry,
            geometry.primitives.len(),
            |_| true,
            &mut Control::default(),
        ),
        Err(SceneEditRejection::Compile(
            SceneEditCompileError::InvalidSource
        ))
    ));
    let mut control = Control {
        reject: true,
        ..Control::default()
    };
    assert!(matches!(
        check_morph_dependencies(&deformation, &geometry, 0, |_| true, &mut control),
        Err(SceneEditRejection::Runtime(_))
    ));
    assert_eq!(control.completed, 0);
}

fn precision_source(
    account: baozi_operation::PhysicalStorageAccount,
    wide: Option<crate::attribute::AttributeSemanticKind>,
    sparse: bool,
) -> crate::canonical_scene::store::construction::node_scene::NodeSceneSuccessParts {
    use crate::attribute::AttributeSemantic;
    use crate::canonical_scene::store::construction::node_scene::NodeSceneTestTransaction;
    use crate::canonical_scene::store::construction::node_scene::tests::{
        profile_fixture, single_trs_batch, successful_parts, test_limits,
    };
    use crate::canonical_scene::store::production::*;

    let positions = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let normals = [0.0_f32, 0.0, 1.0].repeat(3);
    let tangents = [1.0_f32, 0.0, 0.0, 1.0].repeat(3);
    let uvs = [0.0_f32; 6];
    let positions64 = positions.map(f64::from);
    let normals64 = [0.0_f64, 0.0, 1.0].repeat(3);
    let tangents64 = [1.0_f64, 0.0, 0.0, 1.0].repeat(3);
    let uvs64 = [0.0_f64; 6];
    let mut attributes = Vec::new();
    for (semantic, lanes, values32, values64) in [
        (
            AttributeSemantic::Position,
            3,
            positions.as_slice(),
            positions64.as_slice(),
        ),
        (
            AttributeSemantic::Normal,
            3,
            normals.as_slice(),
            normals64.as_slice(),
        ),
        (
            AttributeSemantic::Tangent,
            4,
            tangents.as_slice(),
            tangents64.as_slice(),
        ),
        (
            AttributeSemantic::Texcoord(7),
            2,
            uvs.as_slice(),
            uvs64.as_slice(),
        ),
    ] {
        attributes.push(if wide == Some(semantic.kind()) {
            if sparse {
                GeometryAttributeAuthoring::sparse_f64(
                    semantic,
                    AttributeDomain::Vertex,
                    lanes,
                    3,
                    &[0, 1, 2],
                    values64,
                    &values64[..usize::from(lanes)],
                )
            } else {
                GeometryAttributeAuthoring::f64(semantic, AttributeDomain::Vertex, lanes, values64)
            }
        } else {
            GeometryAttributeAuthoring::f32(
                semantic,
                AttributeDomain::Vertex,
                lanes,
                values32,
                Presence::Absent,
            )
        });
    }
    // An unrelated wider UV set must not force the selected dependencies to widen.
    attributes.push(GeometryAttributeAuthoring::f64(
        AttributeSemantic::Texcoord(8),
        AttributeDomain::Vertex,
        2,
        &uvs64,
    ));
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, attributes.len() as u32),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let geometry = GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]);
    let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
    let deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[])];
    let deformation = DeformationAuthoringBatch::new(&[], &[], &logical_morphs, &deformations, &[]);
    let spatial = SpatialAuthoringBatch::new(&crate::SceneSpace::STANDARD_TARGET, &[], &[]);
    let appearance = AppearanceAuthoringBatch::empty();
    let animation = AnimationAuthoringBatch::empty();
    let profile = profile_fixture(
        spatial,
        single_trs_batch(),
        appearance,
        geometry,
        deformation,
        animation,
    );
    let input = SceneAuthoringBatch::new(
        spatial,
        single_trs_batch(),
        appearance,
        geometry,
        deformation,
        animation,
        profile.batch(),
    );
    let draft = NodeSceneTestTransaction::with_account(
        account,
        test_limits(),
        input,
        SceneValidationLimits::default(),
    )
    .unwrap()
    .finish_draft()
    .unwrap();
    successful_parts(
        draft
            .complete_with_generation_source_for_test(SceneGenerationId::reserve)
            .unwrap(),
    )
}

#[test]
fn actual_candidate_width_rejects_each_f64_dependency_without_changing_the_source() {
    use crate::attribute::AttributeSemanticKind as K;
    use crate::canonical_scene::store::construction::node_scene::edit::tests::try_publish_selected_edit;
    use crate::canonical_scene::store::construction::node_scene::tests::{
        test_account, test_factory,
    };
    use crate::canonical_scene::store::typed_storage::{
        StoredAttributePayload, StoredAttributeSemantic,
    };

    let normals32 = [[0.0_f32, 0.0, 1.0]; 3];
    let normals64 = [[0.0_f64, 0.0, 1.0]; 3];
    let tangents32 = [[1.0_f32, 0.0, 0.0, 1.0]; 3];
    let tangents64 = [[1.0_f64, 0.0, 0.0, 1.0]; 3];
    for sparse in [false, true] {
        for (tangent, wide) in [
            (false, K::Position),
            (false, K::Normal),
            (true, K::Position),
            (true, K::Normal),
            (true, K::Texcoord),
            (true, K::Tangent),
        ] {
            let factory = test_factory();
            let account = test_account(&factory, 512);
            let source = precision_source(account, Some(wide), sparse);
            let scene = ValidatedScene::from_node_scene(source.scene);
            let target = scene
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .id();
            let generation = scene.generation();
            let geometry = scene.as_node_scene().read_geometry();
            let bits: Vec<_> = geometry
                .f64_values
                .iter()
                .map(|value| value.to_bits())
                .collect();
            let baseline = scene.as_node_scene().lineage().account().snapshot();
            for is_f64 in [false, true] {
                let mut replacement = SceneGeometryReplacement::new(target);
                if tangent {
                    replacement.tangents = Some(if is_f64 {
                        VectorValues::F64(&tangents64)
                    } else {
                        VectorValues::F32(&tangents32)
                    });
                    replacement.normal_domain = AttributeDomain::Vertex;
                    replacement.uv_set = 7;
                    replacement.uv_domain = AttributeDomain::Vertex;
                } else {
                    replacement.normals = Some(if is_f64 {
                        VectorValues::F64(&normals64)
                    } else {
                        VectorValues::F32(&normals32)
                    });
                    replacement.remove_tangents = true;
                }
                let result = try_publish_selected_edit(
                    &scene,
                    &[replacement],
                    OptionsDigest::sha256([0; 32]),
                );
                if is_f64 {
                    let output = result.unwrap_or_else(|cause| {
                        panic!("the F64 candidate must retain {wide:?} precision: {cause:?}")
                    });
                    let geometry = output.output().geometry.as_ref();
                    let semantic = if tangent {
                        StoredAttributeSemantic::Tangent
                    } else {
                        StoredAttributeSemantic::Normal
                    };
                    let attribute = geometry
                        .attributes
                        .iter()
                        .find(|a| a.semantic == semantic)
                        .unwrap();
                    let StoredAttributePayload::DenseF64(range) = attribute.payload else {
                        panic!("generated vectors retain F64 width")
                    };
                    assert_eq!(
                        range
                            .get(&geometry.f64_values)
                            .unwrap()
                            .iter()
                            .map(|v| v.to_bits())
                            .collect::<Vec<_>>(),
                        if tangent {
                            tangents64.as_flattened()
                        } else {
                            normals64.as_flattened()
                        }
                        .iter()
                        .map(|v| v.to_bits())
                        .collect::<Vec<_>>(),
                    );
                    let SceneEditEvidence::Selection(evidence) = &output.evidence else {
                        panic!("real selected evidence")
                    };
                    assert_eq!(evidence.target(0).unwrap().input_target(), target);
                    assert_eq!(evidence.output_generation(), output.scene.generation());
                    drop(output);
                } else {
                    assert!(
                        matches!(result, Err(SceneEditRejection::PrecisionLoss { semantic }) if semantic == wide)
                    );
                }
                assert_eq!(scene.generation(), generation);
                assert_eq!(
                    scene.primitive(target).unwrap().topology(),
                    crate::geometry::TopologyKind::TriangleList
                );
                assert_eq!(
                    geometry
                        .f64_values
                        .iter()
                        .map(|value| value.to_bits())
                        .collect::<Vec<_>>(),
                    bits
                );
                assert_eq!(
                    scene
                        .as_node_scene()
                        .lineage()
                        .account()
                        .snapshot()
                        .live_retained_bytes(),
                    baseline.live_retained_bytes()
                );
                assert_eq!(
                    scene
                        .as_node_scene()
                        .lineage()
                        .account()
                        .snapshot()
                        .live_retained_allocations(),
                    baseline.live_retained_allocations()
                );
            }
            drop(scene);
            drop(source.report);
            assert_eq!(factory.snapshot().live_accounts(), 0);
        }
    }
}

#[test]
fn unrelated_f64_uv_set_does_not_reject_f32_normal_or_tangent_candidates() {
    use crate::canonical_scene::store::construction::node_scene::edit::tests::publish_selected_edit;
    use crate::canonical_scene::store::construction::node_scene::tests::{
        test_account, test_factory,
    };
    use crate::canonical_scene::store::typed_storage::{
        StoredAttributePayload, StoredAttributeSemantic,
    };

    let factory = test_factory();
    let account = test_account(&factory, 512);
    let source = precision_source(account, None, false);
    let scene = ValidatedScene::from_node_scene(source.scene);
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let normals = [[0.0_f32, 0.0, 1.0]; 3];
    let tangents = [[1.0_f32, 0.0, 0.0, 1.0]; 3];
    for tangent in [false, true] {
        let mut replacement = SceneGeometryReplacement::new(target);
        if tangent {
            replacement.tangents = Some(VectorValues::F32(&tangents));
            replacement.normal_domain = AttributeDomain::Vertex;
            replacement.uv_set = 7;
            replacement.uv_domain = AttributeDomain::Vertex;
        } else {
            replacement.normals = Some(VectorValues::F32(&normals));
            replacement.remove_tangents = true;
        }
        let output = publish_selected_edit(&scene, &[replacement], OptionsDigest::sha256([0; 32]));
        let geometry = output.output().geometry.as_ref();
        let semantic = if tangent {
            StoredAttributeSemantic::Tangent
        } else {
            StoredAttributeSemantic::Normal
        };
        let attribute = geometry
            .attributes
            .iter()
            .find(|a| a.semantic == semantic)
            .unwrap();
        assert!(matches!(
            attribute.payload,
            StoredAttributePayload::DenseF32(_)
        ));
        let unrelated = geometry
            .attributes
            .iter()
            .find(|a| a.semantic == StoredAttributeSemantic::Texcoord(8))
            .unwrap();
        assert!(matches!(
            unrelated.payload,
            StoredAttributePayload::DenseF64(_)
        ));
        drop(output);
    }
    drop(scene);
    drop(source.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
