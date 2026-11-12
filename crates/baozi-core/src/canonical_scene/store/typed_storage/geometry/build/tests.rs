use super::*;

#[derive(Default)]
struct Control {
    completed: u64,
    deny_before: Option<u64>,
    panic_before: Option<u64>,
}

impl TypedStorageBuildControl for Control {
    type Error = u64;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        if self.deny_before == Some(self.completed) {
            return Err(self.completed);
        }
        assert_ne!(
            self.panic_before,
            Some(self.completed),
            "injected action panic"
        );
        let value = action();
        self.completed += 1;
        Ok(value)
    }

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        self.run_unit(action)
    }
}

#[test]
fn nonfinite_write_returns_source_coordinates_and_completes_its_attempt() {
    let plan = capacity::<f32>(3).unwrap();
    let mut pool = FiniteScalarPool::allocate::<u64>(plan).unwrap();
    let mut control = Control::default();
    assert!(matches!(
        append_finite(&mut pool, plan, &[1.0, f32::NAN, 2.0], 7, 6, &mut control),
        Err(GeometryStorageBuildError::Semantic(
            GeometryAuthoringSemanticError::NonFiniteAttributeValue {
                attribute: 7,
                scalar: 7,
            }
        )),
    ));
    assert_eq!(&*pool, &[1.0]);
    assert_eq!(control.completed, 2);
}

#[test]
fn denial_before_nonfinite_observation_preserves_the_control_cause() {
    let plan = capacity::<f64>(3).unwrap();
    let mut pool = FiniteScalarPool::allocate::<u64>(plan).unwrap();
    let mut control = Control {
        deny_before: Some(1),
        ..Control::default()
    };
    assert!(matches!(
        append_finite(
            &mut pool,
            plan,
            &[1.0, f64::INFINITY, 2.0],
            2,
            0,
            &mut control
        ),
        Err(GeometryStorageBuildError::Storage(
            TypedStorageBuildError::Control(1)
        )),
    ));
    assert_eq!(&*pool, &[1.0]);
    assert_eq!(control.completed, 1);
}

#[test]
fn interrupted_write_preserves_only_the_completed_prefix() {
    let plan = capacity::<f32>(3).unwrap();
    let mut pool = FiniteScalarPool::allocate::<u64>(plan).unwrap();
    let mut control = Control {
        panic_before: Some(1),
        ..Control::default()
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        append_finite(&mut pool, plan, &[1.0, 2.0, 3.0], 0, 0, &mut control)
    }));
    assert!(result.is_err());
    assert_eq!(&*pool, &[1.0]);
    assert_eq!(control.completed, 1);
}

#[test]
fn sparse_selectors_check_bounds_and_strict_order_in_the_append_action() {
    for (indices, out_of_range) in [([0, 0], false), ([2, 1], false), ([0, 3], true)] {
        let plan = capacity::<u32>(2).unwrap();
        let mut pool = GeometryU32Pool::allocate::<u64>(plan).unwrap();
        let mut control = Control::default();
        let error = append_sparse_indices(&mut pool, plan, 7, 3, &indices, &mut control);
        if out_of_range {
            assert!(matches!(
                error,
                Err(GeometryStorageBuildError::Semantic(
                    GeometryAuthoringSemanticError::SparseIndexOutOfRange {
                        attribute: 7,
                        element: 1,
                        index: 3,
                        logical_count: 3,
                    }
                ))
            ));
        } else {
            assert!(matches!(
                error,
                Err(GeometryStorageBuildError::Semantic(
                    GeometryAuthoringSemanticError::SparseIndexOrder {
                        attribute: 7,
                        element: 1
                    }
                ))
            ));
        }
        assert_eq!(pool.as_slice(), &indices[..1]);
        assert_eq!(control.completed, 2);

        let mut pool = GeometryU32Pool::allocate::<u64>(plan).unwrap();
        let mut denied = Control {
            deny_before: Some(1),
            ..Control::default()
        };
        assert!(matches!(
            append_sparse_indices(&mut pool, plan, 7, 3, &indices, &mut denied),
            Err(GeometryStorageBuildError::Storage(
                TypedStorageBuildError::Control(1)
            ))
        ));
        assert_eq!(pool.as_slice(), &indices[..1]);
        assert_eq!(denied.completed, 1);
    }
}

#[test]
fn polygon_boundaries_reject_the_first_small_face_or_overflow_before_appending_it() {
    for boundaries in [[3, 2], [u32::MAX, 3]] {
        let plan = capacity::<u32>(2).unwrap();
        let mut pool = GeometryU32Pool::allocate::<u64>(plan).unwrap();
        let mut control = Control::default();
        let result = append_boundaries(&mut pool, plan, 4, &boundaries, &mut control);
        if boundaries[1] == 2 {
            assert!(matches!(
                result,
                Err(GeometryStorageBuildError::Semantic(
                    GeometryAuthoringSemanticError::PolygonFaceTooSmall {
                        primitive: 4,
                        face: 1,
                        corner_count: 2
                    }
                ))
            ));
        } else {
            assert!(matches!(
                result,
                Err(GeometryStorageBuildError::Semantic(
                    GeometryAuthoringSemanticError::PolygonCornerCountOverflow {
                        primitive: 4,
                        face: 1
                    }
                ))
            ));
        }
        assert_eq!(pool.as_slice(), &boundaries[..1]);
        assert_eq!(control.completed, 2);

        let mut pool = GeometryU32Pool::allocate::<u64>(plan).unwrap();
        let mut denied = Control {
            deny_before: Some(1),
            ..Control::default()
        };
        assert!(matches!(
            append_boundaries(&mut pool, plan, 4, &boundaries, &mut denied),
            Err(GeometryStorageBuildError::Storage(
                TypedStorageBuildError::Control(1)
            ))
        ));
        assert_eq!(pool.as_slice(), &boundaries[..1]);
        assert_eq!(denied.completed, 1);
    }
}

#[test]
fn complete_projection_source_qualification_is_cancellable_before_observing_discarded_nan() {
    let plans = geometry_capacities([0, 0, 0, 0, 0, 3, 0, 0, 0]).unwrap();
    let mut storage = GeometryStorage {
        logical_meshes: allocate::<_, u64>(plans[MESHES]).unwrap(),
        primitives: allocate::<_, u64>(plans[PRIMITIVES]).unwrap().into(),
        attributes: allocate::<_, u64>(plans[ATTRIBUTES]).unwrap(),
        mesh_instances: allocate::<_, u64>(plans[INSTANCES]).unwrap(),
        names: allocate::<_, u64>(plans[NAMES]).unwrap(),
        f32_values: FiniteScalarPool::allocate::<u64>(plans[F32]).unwrap(),
        f64_values: FiniteScalarPool::allocate::<u64>(plans[F64]).unwrap(),
        u32_values: GeometryU32Pool::allocate::<u64>(plans[U32]).unwrap(),
        i32_values: allocate::<_, u64>(plans[I32]).unwrap(),
    };
    let mut values = [1.0_f32; 258];
    values[257] = f32::NAN;
    for selectors in [&[0_u32][..], &[][..]] {
        let payload = GeometryAttributePayloadAuthoring::DenseF32 {
            lanes: 3,
            source_values: &values,
            source_indices: Presence::Present(selectors),
        };
        let mut control = Control {
            deny_before: Some(8),
            ..Control::default()
        };
        assert!(matches!(
            append_payload(&mut storage, plans, payload, 8, &mut control),
            Err(GeometryStorageBuildError::Storage(
                TypedStorageBuildError::Control(8)
            ))
        ));
        assert_eq!(control.completed, 8);
        assert!(storage.f32_values.is_empty());
        let mut observed = Control::default();
        assert!(matches!(
            append_payload(&mut storage, plans, payload, 8, &mut observed),
            Err(GeometryStorageBuildError::Semantic(
                GeometryAuthoringSemanticError::NonFiniteAttributeValue {
                    attribute: 8,
                    scalar: 257,
                }
            ))
        ));
        assert_eq!(observed.completed, 9);
        assert!(storage.f32_values.is_empty());
    }
}
