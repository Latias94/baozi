//! Direct edits retain unchanged backing, independent evidence and actual shared payload aliases.

use super::super::super::tests::{
    PublishedEdit, build_populated_spatial_scene, direct_scene_edit_operation,
    publish_selected_edit, publish_space_edit, try_build_geometry_scene,
    try_build_single_trs_scene,
};
use super::*;
use crate::ValidatedScene;
use crate::canonical_scene::store::construction::{TestDimension, final_progress};
use crate::canonical_scene::store::typed_storage::StoredAttributePayload;
use crate::canonical_scene::store::typed_storage::edit::VectorValues;
use crate::{Axis, FrontFaceWinding, Handedness};
use baozi_operation::{OperationControl, StoreRuntimeError};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::AtomicU64;

fn target(units: f64, winding: FrontFaceWinding) -> TargetSpace {
    TargetSpace::try_new(
        Handedness::Right,
        Axis::PositiveY,
        Axis::NegativeZ,
        units,
        winding,
    )
    .unwrap()
}

#[derive(Debug, PartialEq, Eq)]
struct ProfileFacts {
    sources: usize,
    origins: usize,
    metadata: usize,
    source_rows: usize,
    metadata_bytes: usize,
}

fn profile_facts(scene: &ValidatedScene) -> ProfileFacts {
    let profile = &scene.as_node_scene().tables.profile;
    ProfileFacts {
        sources: profile.sources.as_ref().sources.len(),
        origins: profile.state.as_ref().source_origins.len(),
        metadata: profile.state.as_ref().metadata_entries.len(),
        source_rows: profile.sources.as_ref().sources.as_ptr() as usize,
        metadata_bytes: profile.metadata.as_ref().bytes.as_ptr() as usize,
    }
}

#[test]
fn chained_space_edits_preserve_source_records_and_invalidate_old_generation_handles() {
    let original = try_build_single_trs_scene(SceneGenerationId::reserve).unwrap();
    let mut scene = ValidatedScene::from_node_scene(original.scene);
    let before = scene.metadata_owner();
    let facts = profile_facts(&scene);
    let first = publish_space_edit(
        &mut scene,
        TargetSpace::STANDARD,
        Some(TargetSpace::STANDARD),
    );
    assert_eq!(profile_facts(&scene), facts);
    assert_eq!(first.evidence.output_generation(), scene.generation());
    let first_generation = scene.generation();
    let second = publish_space_edit(
        &mut scene,
        target(0.5, FrontFaceWinding::CounterClockwise),
        None,
    );
    assert_eq!(profile_facts(&scene), facts);
    assert_eq!(second.evidence.input_generation(), first_generation);
    assert_ne!(first_generation, scene.generation());
    assert!(matches!(
        scene.source_origin(before),
        Err(crate::SourceOriginLookupError::GenerationMismatch { .. })
    ));
    assert_eq!(scene.nodes().len(), 1);
    drop(scene);
    drop(original.report);
    drop(first);
    assert_eq!(second.evidence.source(), TargetSpace::STANDARD);
    assert_eq!(
        second.evidence.target(),
        target(0.5, FrontFaceWinding::CounterClockwise)
    );
}

#[test]
fn scene_and_report_release_orders_preserve_spatial_values_and_independent_facts() {
    for scene_first in [true, false] {
        let original = build_populated_spatial_scene(&AtomicU64::new(1000));
        let mut scene = ValidatedScene::from_node_scene(original.scene);
        let node_backing = scene.as_node_scene().read_nodes().nodes.as_ptr();
        let target = target(1.0, FrontFaceWinding::Clockwise);
        let PublishedEdit { evidence, snapshot } = publish_space_edit(&mut scene, target, None);
        assert_eq!(
            scene.as_node_scene().read_nodes().nodes.as_ptr(),
            node_backing
        );
        let assert_spatial = |scene: &ValidatedScene| {
            let spatial = scene.as_node_scene().tables.spatial.as_ref();
            assert_eq!(spatial.cameras.len(), 1);
            assert_eq!(spatial.lights.len(), 1);
            assert_eq!(spatial.lights[0].kind().range(), Some(50.0));
            assert_eq!(spatial.lights[0].intensity().to_bits(), 10.0_f32.to_bits());
            assert_eq!(scene.as_node_scene().read_nodes().nodes.len(), 2);
        };
        assert_spatial(&scene);
        assert!(
            snapshot
                .as_ref()
                .dimension(TestDimension::Work as usize)
                .is_some_and(|dimension| dimension.consumed() > 0)
        );
        if scene_first {
            drop(scene);
            drop(original.report);
            drop(snapshot);
            assert_eq!(evidence.target(), target);
            assert_eq!(evidence.triangle_corner_order(), [0, 2, 1]);
            assert_ne!(evidence.input_generation(), evidence.output_generation());
        } else {
            assert_eq!(evidence.target(), target);
            assert_eq!(evidence.triangle_corner_order(), [0, 2, 1]);
            drop(snapshot);
            assert_spatial(&scene);
            drop(scene);
            drop(original.report);
        }
    }
}

#[test]
fn actual_numeric_and_topology_aliases_outlive_the_edited_scene_and_reports() {
    let original = try_build_geometry_scene(SceneGenerationId::reserve).unwrap();
    let mut scene = ValidatedScene::from_node_scene(original.scene);
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let (mut operation, _, _) =
        direct_scene_edit_operation(&mut scene, OperationControl::default());
    let input = &*operation.input;
    let (positions, topology) = operation
        .operation
        .with_output_execution(|execution| {
            let geometry = input.as_node_scene().read_geometry();
            Ok::<_, StoreRuntimeError<TestDimension>>((
                execution.try_share_storage(&geometry.primitives()[0].attributes()[0].payload)?,
                execution
                    .try_share_storage(geometry.primitives()[0].topology_payload().unwrap())?,
            ))
        })
        .unwrap();
    drop(
        operation
            .finish_without_output(None, final_progress())
            .unwrap(),
    );
    let normals = [[0.0_f64, 0.0, 1.0]; 3];
    let report = publish_selected_edit(
        &mut scene,
        &[super::super::SceneGeometryReplacement {
            normals: Some(VectorValues::F64(&normals)),
            ..super::super::SceneGeometryReplacement::new(target)
        }],
    );
    let geometry = scene.as_node_scene().read_geometry();
    assert!(std::ptr::eq(
        positions.as_ref(),
        geometry.primitives()[0].attributes()[0].payload.as_ref()
    ));
    assert!(std::ptr::eq(
        topology.as_ref(),
        geometry.primitives()[0]
            .topology_payload()
            .unwrap()
            .as_ref()
    ));
    drop(scene);
    drop(original.report);
    drop(report);
    let StoredAttributePayload::DenseF64(values) = positions.as_ref() else {
        panic!("the final position alias retains its actual F64 payload");
    };
    assert_eq!(values[0].to_bits(), (-0.0_f64).to_bits());
    assert_eq!(&values[3..6], &[1.0, 0.0, 0.0]);
    drop(topology);
    assert_eq!(values.len(), 9);
    drop(positions);
}

#[test]
fn host_unwind_after_completion_keeps_the_committed_scene_readable() {
    let original = try_build_single_trs_scene(SceneGenerationId::reserve).unwrap();
    let mut scene = ValidatedScene::from_node_scene(original.scene);
    let generation = scene.generation();
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _published = publish_space_edit(
            &mut scene,
            TargetSpace::STANDARD,
            Some(TargetSpace::STANDARD),
        );
        panic!("host after actual edit publication")
    }));
    assert!(panic.is_err());
    drop(panic);
    assert_ne!(scene.generation(), generation);
    assert_eq!(
        scene.as_node_scene().tables.spatial.as_ref().space,
        crate::SceneSpace::STANDARD_TARGET
    );
    assert_eq!(scene.as_node_scene().read_nodes().nodes.len(), 2);
}
