use super::*;
use crate::canonical_scene::store::typed_storage::deformation::{
    StoredMorphDelta, StoredMorphDeltaPayload, StoredMorphTarget, StoredMorphTargetIndex,
    StoredPrimitiveDeformation,
};

fn source() -> (GeometryStorage, DeformationStorage) {
    let primitive = StoredPrimitiveView {
        topology: TopologyKind::TriangleList,
        vertex_count: 3,
        corner_count: 3,
        face_count: 1,
        material: crate::MaterialAssignment::Unspecified,
    };
    let geometry = GeometryFixtureData {
        logical_meshes: vec![StoredLogicalMesh {
            primitives: TableRange::new(0, 2),
            name: None,
        }],
        primitives: (0..2).map(|_| primitive.into()).collect(),
        mesh_instances: Vec::new(),
        names: Vec::new(),
    };
    let deformation = DeformationStorage {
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
        ..EMPTY_DEFORMATION
    };
    (GeometryFixtures::new().finish(geometry).data, deformation)
}

#[test]
fn morph_dependency_predicate_checks_only_the_selected_target() {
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
            Err(GeometrySelectionPlanError::MorphDependency { semantic: actual })
                if actual == semantic
        ));
        assert_eq!(source.morph_deltas.len(), 1);
        assert!(source.morph_values.is_empty());
    }
    source.morph_targets[0].deltas = TableRange::new(0, 0);
    let mut control = Control::default();
    assert!(check_morph_dependencies(&source, &geometry, 1, |_| true, &mut control).is_ok());
    assert_eq!(control.completed, 2);
    let mut control = Control {
        stop: Some(0),
        ..Control::default()
    };
    assert!(matches!(
        check_morph_dependencies(&source, &geometry, 1, |_| true, &mut control),
        Err(GeometrySelectionPlanError::Build(
            TypedStorageBuildError::Control(0)
        ))
    ));
    assert_eq!(control.completed, 0);
}

#[test]
fn implicit_morph_dependencies_keep_geometry_bounds_and_controlled_inspection() {
    let (geometry, mut deformation) = source();
    deformation.primitives.clear();
    deformation.morph_targets.clear();
    deformation.morph_deltas.clear();
    for target in 0..geometry.primitives().len() {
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
            geometry.primitives().len(),
            |_| true,
            &mut Control::default(),
        ),
        Err(GeometrySelectionPlanError::InvalidSource)
    ));
    let mut control = Control {
        stop: Some(0),
        ..Control::default()
    };
    assert!(matches!(
        check_morph_dependencies(&deformation, &geometry, 0, |_| true, &mut control),
        Err(GeometrySelectionPlanError::Build(
            TypedStorageBuildError::Control(0)
        ))
    ));
    assert_eq!(control.completed, 0);
}
