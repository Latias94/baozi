use crate::canonical_scene::store::production::{
    CameraLocalId, CanonicalAuthoringControl, LightLocalId, NodeAuthoringBatch, NodeAuthoringNode,
    NodeLocalId, NodeParent, Presence, SpatialAuthoringBatch, SpatialAuthoringSemanticError,
    SpatialConstruction, remaining_limits_after, spatial_metrics,
};
use crate::canonical_scene::store::typed_storage::node::build::{
    NodeStorageBuildError, build_nodes,
};
use crate::canonical_scene::store::typed_storage::spatial::relations::validate_placement_relations;
use crate::canonical_scene::store::typed_storage::spatial::{SpatialRelationError, SpatialStorage};
use crate::entity::{
    AuthoredTransform, CameraProjection, LightDefinition, LightEmission, LightKind,
};
use crate::math::Color;
use crate::scene_space::SceneSpace;
use crate::{LocalAxes, SceneValidationLimits};

use super::{TestControl, measure_node_shape, parent};

fn camera() -> CameraProjection {
    CameraProjection::perspective(LocalAxes::STANDARD, 1.0, Some(16.0 / 9.0), 0.1, Some(100.0))
        .expect("test perspective projection")
}

fn emission() -> LightEmission {
    LightEmission::try_from_scaled_linear_srgb(Color::WHITE, 10.0)
        .expect("test canonical light emission")
}

fn node(
    parent: Presence<NodeParent>,
    camera: Presence<CameraLocalId>,
    light: Presence<LightLocalId>,
) -> NodeAuthoringNode<'static> {
    NodeAuthoringNode::new(parent, AuthoredTransform::identity_trs(), camera, light)
}

fn build_spatial(input: SpatialAuthoringBatch<'_>, control: &mut TestControl) -> SpatialStorage {
    SpatialConstruction::measure(input, SceneValidationLimits::default(), control)
        .expect("spatial definitions must be measurable")
        .build(control)
        .expect("actual spatial definitions must build")
        .0
}

fn initialize_placements(cameras: &mut [u32], lights: &mut [u32], control: &mut TestControl) {
    for count in cameras.iter_mut().chain(lights.iter_mut()) {
        CanonicalAuthoringControl::run_unit(control, || *count = 0)
            .expect("placement initialization must use the original control");
    }
}

#[test]
fn multiple_node_placements_are_preserved_for_each_actual_spatial_object() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [
        node(
            Presence::Absent,
            Presence::Present(CameraLocalId::new(0)),
            Presence::Present(LightLocalId::new(0)),
        ),
        node(
            parent(0, 0),
            Presence::Present(CameraLocalId::new(0)),
            Presence::Present(LightLocalId::new(0)),
        ),
    ];
    let cameras = [camera()];
    let lights = [LightDefinition::new(
        LightKind::point(Some(25.0)).expect("test point light"),
        LocalAxes::STANDARD,
        emission(),
    )];
    let mut control = TestControl::default();
    let spatial = SpatialConstruction::measure(
        SpatialAuthoringBatch::new(&SceneSpace::STANDARD_TARGET, &cameras, &lights),
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("spatial measurement depends only on definitions");
    assert_eq!(spatial.camera_count(), 1);
    assert_eq!(spatial.light_count(), 1);
    assert_eq!(spatial.edge_count(), 0);
    assert_eq!(spatial.reference_count(), 0);
    assert_eq!(spatial.semantic_cell_count(), 8 + 9 + 10);
    assert_eq!(control.reserves, 0);
    let spatial = spatial
        .build(&mut control)
        .expect("spatial definitions must build")
        .0;
    let construction = measure_node_shape(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("multiple placements must be measurable without deduplication");
    assert_eq!(construction.edge_count(), 2 + 4);
    assert_eq!(construction.reference_count(), 2 + 4);
    assert_eq!(construction.semantic_cell_count(), 20 + 2 * 2 + 4);
    let actual = build_nodes(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        construction,
        &spatial,
        &mut control,
    )
    .expect("all camera and light references address actual definitions")
    .0;
    assert_eq!(control.live.get(), 0);
    assert_eq!(spatial.cameras, cameras);
    assert_eq!(spatial.lights, lights);
    for row in &actual.nodes[1..] {
        assert_eq!(row.camera, Some(0));
        assert_eq!(row.light, Some(0));
    }

    let mut camera_placements = [u32::MAX];
    let mut light_placements = [u32::MAX];
    let before_relations = control.work;
    initialize_placements(&mut camera_placements, &mut light_placements, &mut control);
    assert_eq!(
        validate_placement_relations(
            &actual,
            &spatial,
            &mut camera_placements,
            &mut light_placements,
            &mut control,
        )
        .expect("placement actions must succeed"),
        Ok(true)
    );
    assert_eq!(camera_placements, [2]);
    assert_eq!(light_placements, [2]);
    assert_eq!(control.work - before_relations, 2 + 4);
}

#[test]
fn spatial_measurement_preserves_the_full_later_node_graph_scratch_allowance() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [node(
        Presence::Absent,
        Presence::Present(CameraLocalId::new(0)),
        Presence::Absent,
    )];
    let cameras = [camera()];
    let defaults = SceneValidationLimits::default();
    let mut baseline_control = TestControl::default();
    let baseline = measure_node_shape(
        Presence::Present(&roots),
        &nodes,
        defaults,
        &mut baseline_control,
    )
    .expect("the real graph scratch peak must be measurable");
    let node_peak = baseline_control.peak_bytes();
    assert!(node_peak > 0);
    assert_eq!(baseline.scratch_bytes(), 0);
    assert_eq!(baseline_control.live.get(), 0);
    assert_eq!(baseline_control.current_bytes.get(), 0);

    let mut control = TestControl::default();
    let spatial = SpatialConstruction::measure(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &cameras, &[]),
        defaults.with_max_scratch_bytes(0),
        &mut control,
    )
    .expect("spatial descriptors need no placement scratch or zero-byte reservation");
    assert_eq!(spatial.scratch_bytes(), 0);
    assert_eq!(control.reserves, 0);
    assert_eq!(control.resizes, 0);
    assert_eq!(control.live.get(), 0);
    let node_limits = remaining_limits_after(
        spatial_metrics(&spatial),
        defaults.with_max_scratch_bytes(node_peak),
    )
    .expect("spatial numeric facts fit the shared Scene limits");
    assert_eq!(node_limits.max_scratch_bytes(), node_peak);
    let spatial = spatial
        .build(&mut control)
        .expect("actual camera storage must build")
        .0;
    assert_eq!(control.reserves, 0);
    let construction =
        measure_node_shape(Presence::Present(&roots), &nodes, node_limits, &mut control)
            .expect("the full original scratch allowance must remain available to the graph");
    assert_eq!(construction.scratch_bytes(), 0);
    assert_eq!(control.peak_bytes(), node_peak);
    assert_eq!(control.live.get(), 0);
    assert_eq!(control.current_bytes.get(), 0);
    let actual = build_nodes(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        construction,
        &spatial,
        &mut control,
    )
    .expect("the measured camera placement must build against actual definitions")
    .0;
    assert_eq!(actual.nodes[1].camera, Some(0));
    assert_eq!(control.live.get(), 0);
    assert_eq!(control.current_bytes.get(), 0);
}

#[test]
fn orphan_camera_is_rejected_after_actual_tables_are_built() {
    let cameras = [camera(), camera()];
    let roots = [NodeLocalId::new(0)];
    let nodes = [node(
        Presence::Absent,
        Presence::Present(CameraLocalId::new(0)),
        Presence::Absent,
    )];
    let mut control = TestControl::default();
    let spatial = build_spatial(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &cameras, &[]),
        &mut control,
    );
    let construction = measure_node_shape(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("the placed node must be measurable before coverage closes");
    let actual = build_nodes(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        construction,
        &spatial,
        &mut control,
    )
    .expect("the valid node reference must build even with an orphan definition")
    .0;
    assert_eq!(spatial.cameras, cameras);
    let mut camera_placements = [u32::MAX; 2];
    initialize_placements(&mut camera_placements, &mut [], &mut control);
    assert!(matches!(
        validate_placement_relations(
            &actual,
            &spatial,
            &mut camera_placements,
            &mut [],
            &mut control,
        )
        .expect("late camera coverage is a semantic result"),
        Err(SpatialRelationError::OrphanCamera { camera: 1 })
    ));
    assert_eq!(camera_placements, [1, 0]);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn orphan_light_is_rejected_after_actual_tables_are_built() {
    let light = LightDefinition::new(LightKind::directional(), LocalAxes::STANDARD, emission());
    let lights = [light, light];
    let roots = [NodeLocalId::new(0)];
    let nodes = [node(
        Presence::Absent,
        Presence::Absent,
        Presence::Present(LightLocalId::new(0)),
    )];
    let mut control = TestControl::default();
    let spatial = build_spatial(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &lights),
        &mut control,
    );
    let construction = measure_node_shape(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("the placed node must be measurable before coverage closes");
    let actual = build_nodes(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        construction,
        &spatial,
        &mut control,
    )
    .expect("the valid node reference must build even with an orphan definition")
    .0;
    assert_eq!(spatial.lights, lights);
    let mut light_placements = [u32::MAX; 2];
    initialize_placements(&mut [], &mut light_placements, &mut control);
    assert!(matches!(
        validate_placement_relations(
            &actual,
            &spatial,
            &mut [],
            &mut light_placements,
            &mut control,
        )
        .expect("late light coverage is a semantic result"),
        Err(SpatialRelationError::OrphanLight { light: 1 })
    ));
    assert_eq!(light_placements, [1, 0]);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn out_of_range_camera_attachment_keeps_the_original_node_coordinate() {
    let roots = [NodeLocalId::new(2)];
    let nodes = [
        node(
            parent(2, 1),
            Presence::Present(CameraLocalId::new(1)),
            Presence::Absent,
        ),
        node(parent(2, 0), Presence::Absent, Presence::Absent),
        node(Presence::Absent, Presence::Absent, Presence::Absent),
    ];
    let cameras = [camera()];
    let mut control = TestControl::default();
    let spatial = build_spatial(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &cameras, &[]),
        &mut control,
    );
    let construction = measure_node_shape(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("graph measurement does not qualify camera references");
    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            build_nodes(
                NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
                construction,
                &spatial,
                &mut control,
            ),
            Err(NodeStorageBuildError::Spatial(
                SpatialAuthoringSemanticError::CameraOutOfRange {
                    node: 0,
                    camera: 1,
                    camera_count: 1,
                }
            ))
        ));
    });
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn out_of_range_light_attachment_keeps_the_original_node_coordinate() {
    let roots = [NodeLocalId::new(2)];
    let nodes = [
        node(
            parent(2, 1),
            Presence::Absent,
            Presence::Present(LightLocalId::new(1)),
        ),
        node(parent(2, 0), Presence::Absent, Presence::Absent),
        node(Presence::Absent, Presence::Absent, Presence::Absent),
    ];
    let lights = [LightDefinition::new(
        LightKind::directional(),
        LocalAxes::STANDARD,
        emission(),
    )];
    let mut control = TestControl::default();
    let spatial = build_spatial(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &lights),
        &mut control,
    );
    let construction = measure_node_shape(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("graph measurement does not qualify light references");
    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            build_nodes(
                NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
                construction,
                &spatial,
                &mut control,
            ),
            Err(NodeStorageBuildError::Spatial(
                SpatialAuthoringSemanticError::LightOutOfRange {
                    node: 0,
                    light: 1,
                    light_count: 1,
                }
            ))
        ));
    });
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
    assert_eq!(control.live.get(), 0);
}
