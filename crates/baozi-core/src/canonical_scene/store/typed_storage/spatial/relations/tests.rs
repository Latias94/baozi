use super::*;
use crate::canonical_scene::store::typed_storage::{StoredNode, StoredNodeIndex, TableRange};
use crate::entity::{AuthoredTransform, CameraProjection, LightDefinition, LightKind};
use crate::{Color, LocalAxes, Mat4, SceneSpace};

#[derive(Default)]
struct Control {
    work: u64,
    stop: Option<u64>,
    omit: Option<u64>,
}

impl TypedStorageValidationControl for Control {
    type Error = u64;

    fn run_unit<T>(&mut self, action: impl FnOnce() -> T) -> Result<Option<T>, Self::Error> {
        if self.stop == Some(self.work) {
            return Err(self.work);
        }
        if self.omit == Some(self.work) {
            return Ok(None);
        }
        let result = action();
        self.work += 1;
        Ok(Some(result))
    }
}

fn spatial(cameras: usize, lights: usize) -> SpatialStorage {
    SpatialStorage {
        space: SceneSpace::STANDARD_TARGET,
        cameras: vec![
            CameraProjection::perspective(LocalAxes::STANDARD, 1.0, None, 0.1, None)
                .unwrap();
            cameras
        ],
        lights: vec![
            LightDefinition::try_from_scaled_linear_srgb(
                LightKind::directional(),
                LocalAxes::STANDARD,
                Color::WHITE,
                1.0
            )
            .unwrap();
            lights
        ],
    }
}

fn nodes(placements: &[(Option<u32>, Option<u32>)]) -> NodeStorage {
    let root_count = placements.len();
    let nodes = placements
        .iter()
        .map(|&(camera, light)| StoredNode {
            children: TableRange::new(root_count, 0),
            parent: StoredNodeIndex(0),
            transform: AuthoredTransform::try_matrix(Mat4::IDENTITY).unwrap(),
            name: None,
            camera,
            light,
        })
        .collect();
    NodeStorage {
        nodes,
        root_count,
        children: (1..=root_count)
            .map(|index| StoredNodeIndex(u32::try_from(index).unwrap()))
            .collect(),
        names: Vec::new(),
    }
}

#[test]
fn multiple_placements_visit_only_authored_nodes_and_each_declaration_once() {
    let spatial = spatial(1, 1);
    let nodes = nodes(&[(Some(0), Some(0)), (Some(0), Some(0)), (None, None)]);
    let mut cameras = [0];
    let mut lights = [0];
    let mut control = Control::default();
    let allocations = allocation_counter::measure(|| {
        assert_eq!(
            validate_placement_relations(&nodes, &spatial, &mut cameras, &mut lights, &mut control),
            Ok(Ok(true))
        );
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(control.work, 3 + 1 + 1);
    assert_eq!(cameras, [2]);
    assert_eq!(lights, [2]);
}

#[test]
fn empty_forest_needs_no_node_actions_and_reports_typed_orphans() {
    let nodes = nodes(&[]);
    let mut control = Control::default();
    assert_eq!(
        validate_placement_relations(&nodes, &spatial(0, 0), &mut [], &mut [], &mut control),
        Ok(Ok(true))
    );
    assert_eq!(control.work, 0);
    assert_eq!(
        validate_placement_relations(&nodes, &spatial(1, 1), &mut [0], &mut [0], &mut control),
        Ok(Err(SpatialRelationError::OrphanCamera { camera: 0 }))
    );
    assert_eq!(control.work, 1);
    assert_eq!(
        validate_placement_relations(&nodes, &spatial(0, 1), &mut [], &mut [0], &mut control),
        Ok(Err(SpatialRelationError::OrphanLight { light: 0 }))
    );
    assert_eq!(control.work, 2);
}

#[test]
fn orphan_failures_keep_original_camera_and_light_definition_indices() {
    let placed = nodes(&[(Some(0), Some(0))]);
    let spatial = spatial(2, 2);
    let mut control = Control::default();
    assert_eq!(
        validate_placement_relations(&placed, &spatial, &mut [0, 0], &mut [0, 0], &mut control),
        Ok(Err(SpatialRelationError::OrphanCamera { camera: 1 }))
    );
    assert_eq!(control.work, 3);
    let placed = nodes(&[(Some(1), Some(0)), (Some(0), None)]);
    let mut control = Control::default();
    assert_eq!(
        validate_placement_relations(&placed, &spatial, &mut [0, 0], &mut [0, 0], &mut control),
        Ok(Err(SpatialRelationError::OrphanLight { light: 1 }))
    );
    assert_eq!(control.work, 6);
    assert!(matches!(
        SpatialRelationError::OrphanCamera { camera: 1 }.into_authoring(),
        super::super::SpatialAuthoringSemanticError::OrphanCamera { camera: 1 }
    ));
}

#[test]
fn private_reference_and_counter_failures_are_invariants_instead_of_producer_errors() {
    let spatial = spatial(1, 1);
    for placements in [[(Some(1), None)], [(None, Some(1))]] {
        let mut control = Control::default();
        assert_eq!(
            validate_placement_relations(
                &nodes(&placements),
                &spatial,
                &mut [0],
                &mut [0],
                &mut control
            ),
            Ok(Ok(false))
        );
        assert_eq!(control.work, 1);
    }
    let nodes = nodes(&[(Some(0), Some(0))]);
    let mut control = Control::default();
    assert_eq!(
        validate_placement_relations(&nodes, &spatial, &mut [u32::MAX], &mut [0], &mut control),
        Ok(Ok(false))
    );
    assert_eq!(control.work, 1);
    let mut control = Control::default();
    assert_eq!(
        validate_placement_relations(&nodes, &spatial, &mut [], &mut [0], &mut control),
        Ok(Ok(false))
    );
    assert_eq!(control.work, 0);
}

#[test]
fn every_relation_action_uses_the_supplied_original_control() {
    let nodes = nodes(&[(Some(0), Some(0)), (Some(0), None)]);
    let spatial = spatial(1, 1);
    for stop in 0..4 {
        let mut control = Control {
            stop: Some(stop),
            ..Control::default()
        };
        assert_eq!(
            validate_placement_relations(&nodes, &spatial, &mut [0], &mut [0], &mut control),
            Err(stop)
        );
        assert_eq!(control.work, stop);
        let mut control = Control {
            omit: Some(stop),
            ..Control::default()
        };
        assert_eq!(
            validate_placement_relations(&nodes, &spatial, &mut [0], &mut [0], &mut control),
            Ok(Ok(false))
        );
        assert_eq!(control.work, stop);
    }
}
