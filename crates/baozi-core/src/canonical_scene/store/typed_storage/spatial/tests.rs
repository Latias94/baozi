use super::build::{SpatialStorageBuildError, SpatialStorageShape};
use super::construction::SpatialConstruction;
use super::*;
use crate::LocalAxes;
use crate::canonical_scene::store::production::CanonicalAuthoringControl;
use crate::canonical_scene::store::production::input::spatial::SpatialAuthoringBatch;
use crate::canonical_scene::store::typed_storage::build::{
    TypedStorageBuildControl, TypedStorageBuildError,
};
use crate::entity::{CameraProjection, LightDefinition, LightEmission, LightKind};
use crate::math::Color;
use crate::scene_space::{Axis, SceneSpace, SceneSpaceValidationError};
use crate::{SceneValidationLimits, SceneValidationWork};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("interrupted at {0}")]
struct Interrupted(u64);

#[derive(Default)]
struct Control {
    work: u64,
    polls: u64,
    stop: Option<u64>,
    stop_poll: Option<u64>,
}

impl Control {
    fn run<T>(&mut self, action: impl FnOnce() -> T) -> Result<T, Interrupted> {
        if self.stop == Some(self.work) {
            return Err(Interrupted(self.work));
        }
        let result = action();
        self.work += 1;
        Ok(result)
    }
}

impl CanonicalAuthoringControl for Control {
    type Error = Interrupted;
    type Reservation = ();

    fn poll(&mut self) -> Result<(), Self::Error> {
        self.polls += 1;
        if self.stop_poll == Some(self.polls) {
            return Err(Interrupted(self.work));
        }
        Ok(())
    }

    fn run_unit<T>(
        &mut self,
        _: SceneValidationWork,
        action: impl FnMut() -> T,
    ) -> Result<T, Self::Error> {
        self.run(action)
    }

    fn reserve_scratch(&mut self, _: u64) -> Result<(), Self::Error> {
        panic!("spatial descriptor measurement must not reserve scratch")
    }

    fn validate_scratch(&mut self, _: &()) -> Result<(), Self::Error> {
        panic!("spatial descriptor measurement has no scratch owner")
    }

    fn resize_scratch(&mut self, _: &mut (), _: u64) -> Result<(), Self::Error> {
        panic!("spatial descriptor measurement must not retain a zero-byte reservation")
    }
}

impl TypedStorageBuildControl for Control {
    type Error = Interrupted;

    fn run_unit<T>(&mut self, action: impl FnOnce() -> T) -> Result<T, Self::Error> {
        self.run(action)
    }

    fn run_string_unit<T>(&mut self, _: impl FnOnce() -> T) -> Result<T, Self::Error> {
        panic!("spatial definitions do not contain text")
    }
}

fn storage() -> SpatialStorage {
    let white =
        |intensity| LightEmission::try_from_scaled_linear_srgb(Color::WHITE, intensity).unwrap();
    SpatialStorage {
        space: SceneSpace::STANDARD_TARGET,
        cameras: vec![
            CameraProjection::perspective(LocalAxes::STANDARD, 1.0, None, f32::from_bits(1), None)
                .unwrap(),
            CameraProjection::orthographic(
                LocalAxes::STANDARD,
                f32::from_bits(1),
                f32::MAX,
                -0.0,
                f32::MAX,
            )
            .unwrap(),
        ],
        lights: vec![
            LightDefinition::new(LightKind::directional(), LocalAxes::STANDARD, white(0.0)),
            LightDefinition::new(
                LightKind::point(Some(f32::from_bits(1))).unwrap(),
                LocalAxes::STANDARD,
                white(f32::from_bits(1)),
            ),
            LightDefinition::new(
                LightKind::spot(None, -0.0, std::f32::consts::FRAC_PI_2).unwrap(),
                LocalAxes::STANDARD,
                white(f32::MAX),
            ),
        ],
    }
}

fn input(source: &SpatialStorage) -> SpatialAuthoringBatch<'_> {
    SpatialAuthoringBatch::new(&source.space, &source.cameras, &source.lights)
}

#[test]
fn measured_definitions_have_no_placement_input_or_scratch_and_keep_exact_work() {
    let source = storage();
    let mut measurement = Control::default();
    let mut construction = None;
    let allocations = allocation_counter::measure(|| {
        construction = Some(
            SpatialConstruction::measure(
                input(&source),
                SceneValidationLimits::default(),
                &mut measurement,
            )
            .unwrap(),
        );
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
    let construction = construction.unwrap();
    assert_eq!(construction.entity_count(), 5);
    assert_eq!(construction.edge_count(), 0);
    assert_eq!(construction.reference_count(), 0);
    // Space 8, cameras 7 + 9, lights 9 + 10 + 11; node attachment cells live elsewhere.
    assert_eq!(construction.semantic_cell_count(), 54);
    assert_eq!(construction.scratch_bytes(), 0);
    assert_eq!(construction.measurement_work(), 5);
    assert_eq!(measurement.work, 5);
    assert_eq!(construction.build_work(), 6);
    assert_eq!(construction.construction_work(), 11);
    let shape = construction.storage_shape();
    assert_eq!(
        shape.capacities().map(|plan| plan.desired_capacity()),
        [2, 3]
    );
    assert_eq!(
        construction.canonical_bytes(),
        (std::mem::size_of::<SpatialStorage>()
            + 2 * std::mem::size_of::<CameraProjection>()
            + 3 * std::mem::size_of::<LightDefinition>()) as u64
    );
    let mut build = Control::default();
    let (actual, bytes, allocations) = construction.build(&mut build).unwrap();
    assert_eq!(build.work, 6);
    assert_eq!(actual.space, source.space);
    assert_eq!(actual.cameras, source.cameras);
    assert_eq!(actual.lights, source.lights);
    assert_eq!(SpatialStorageShape::for_storage(&actual).unwrap(), shape);
    assert_eq!(
        bytes,
        (actual.cameras.capacity() * std::mem::size_of::<CameraProjection>()
            + actual.lights.capacity() * std::mem::size_of::<LightDefinition>()) as u64
    );
    assert_eq!(allocations, 2);
    let CameraProjection::Perspective(projection) = actual.cameras[0] else {
        panic!("perspective")
    };
    assert_eq!(projection.near().to_bits(), 1);
    assert_eq!(projection.far(), None);
    assert_eq!(projection.aspect_ratio(), None);
    let CameraProjection::Orthographic(projection) = actual.cameras[1] else {
        panic!("orthographic")
    };
    assert_eq!(projection.near().to_bits(), 0);
    assert_eq!(projection.horizontal_magnification().to_bits(), 1);
    assert_eq!(
        projection.vertical_magnification().to_bits(),
        f32::MAX.to_bits()
    );
    assert_eq!(projection.far().to_bits(), f32::MAX.to_bits());
    assert_eq!(actual.lights[1].kind().range().unwrap().to_bits(), 1);
    assert_eq!(actual.lights[1].emission().intensity().to_bits(), 1);
    assert_eq!(
        actual.lights[2].emission().intensity().to_bits(),
        f32::MAX.to_bits()
    );
    assert_eq!(
        actual.lights[2]
            .kind()
            .inner_cone_radians()
            .unwrap()
            .to_bits(),
        0
    );
    assert_eq!(
        actual.lights[2]
            .kind()
            .outer_cone_radians()
            .unwrap()
            .to_bits(),
        std::f32::consts::FRAC_PI_2.to_bits()
    );
}

#[test]
fn empty_partial_space_preserves_f64_unit_extremes_and_one_actual_space_write() {
    for scale in [None, Some(f64::from_bits(1)), Some(f64::MAX)] {
        let space = SceneSpace {
            unit_scale_to_meters: scale,
            ..SceneSpace::UNKNOWN
        };
        let mut control = Control::default();
        let construction = SpatialConstruction::measure(
            SpatialAuthoringBatch::new(&space, &[], &[]),
            SceneValidationLimits::default(),
            &mut control,
        )
        .unwrap();
        assert_eq!(construction.measurement_work(), 0);
        assert_eq!(control.work, 0);
        assert_eq!(construction.build_work(), 1);
        assert_eq!(construction.construction_work(), 1);
        let (actual, bytes, allocations) = construction.build(&mut control).unwrap();
        assert_eq!(
            actual.space.unit_scale_to_meters.map(f64::to_bits),
            scale.map(f64::to_bits)
        );
        assert_eq!(actual.space, space);
        assert_eq!(control.work, 1);
        assert_eq!((bytes, allocations), (0, 0));
    }
}

#[test]
fn public_space_is_checked_by_the_actual_writer_before_definition_copies() {
    let mut source = storage();
    for (scale, expected) in [
        (0.0, SceneSpaceValidationError::NonPositiveUnitScale),
        (-0.0, SceneSpaceValidationError::NonPositiveUnitScale),
        (-1.0, SceneSpaceValidationError::NonPositiveUnitScale),
        (f64::NAN, SceneSpaceValidationError::NonFiniteUnitScale),
        (f64::INFINITY, SceneSpaceValidationError::NonFiniteUnitScale),
        (
            f64::NEG_INFINITY,
            SceneSpaceValidationError::NonFiniteUnitScale,
        ),
    ] {
        source.space.unit_scale_to_meters = Some(scale);
        let construction = SpatialConstruction::measure(
            input(&source),
            SceneValidationLimits::default(),
            &mut Control::default(),
        )
        .unwrap();
        let mut control = Control::default();
        assert!(matches!(
            construction.build(&mut control),
            Err(SpatialStorageBuildError::Semantic(
                SpatialAuthoringSemanticError::InvalidSceneSpace(actual)
            )) if actual == expected
        ));
        assert_eq!(control.work, 1);
    }
    for front_axis in [Axis::PositiveY, Axis::NegativeY] {
        source.space = SceneSpace {
            front_axis,
            ..SceneSpace::STANDARD_TARGET
        };
        let construction = SpatialConstruction::measure(
            input(&source),
            SceneValidationLimits::default(),
            &mut Control::default(),
        )
        .unwrap();
        let mut control = Control::default();
        assert!(matches!(
            construction.build(&mut control),
            Err(SpatialStorageBuildError::Semantic(
                SpatialAuthoringSemanticError::InvalidSceneSpace(
                    SceneSpaceValidationError::CoincidentAxes { up_axis, front_axis: actual }
                )
            )) if up_axis == Axis::PositiveY && actual == front_axis
        ));
        assert_eq!(control.work, 1);
    }
}

#[test]
fn fixed_metrics_enforce_exact_and_one_short_limits_before_build() {
    let source = storage();
    let construction = SpatialConstruction::measure(
        input(&source),
        SceneValidationLimits::default(),
        &mut Control::default(),
    )
    .unwrap();
    let exact = SceneValidationLimits::default()
        .with_max_entities(construction.entity_count())
        .with_max_payload_cells(construction.semantic_cell_count())
        .with_max_canonical_bytes(construction.canonical_bytes())
        .with_max_work(construction.construction_work())
        .with_max_scratch_bytes(0);
    SpatialConstruction::measure(input(&source), exact, &mut Control::default()).unwrap();
    for (limits, expected) in [
        (exact.with_max_entities(4), SpatialAuthoringLimit::Entities),
        (
            exact.with_max_payload_cells(53),
            SpatialAuthoringLimit::SemanticCells,
        ),
        (
            exact.with_max_canonical_bytes(construction.canonical_bytes() - 1),
            SpatialAuthoringLimit::CanonicalBytes,
        ),
        (exact.with_max_work(10), SpatialAuthoringLimit::Work),
    ] {
        assert!(
            matches!(SpatialConstruction::measure(input(&source), limits, &mut Control::default()),
            Err(SpatialAuthoringFailure::Semantic(SpatialAuthoringSemanticError::LimitExceeded { limit, .. })) if limit == expected)
        );
    }
}

#[test]
fn actual_measurement_and_write_boundaries_preserve_control_errors_and_release_buffers() {
    let source = storage();
    for stop in 0..5 {
        let mut control = Control {
            stop: Some(stop),
            ..Control::default()
        };
        assert!(
            matches!(SpatialConstruction::measure(input(&source), SceneValidationLimits::default(), &mut control),
            Err(SpatialAuthoringFailure::Control(Interrupted(actual))) if actual == stop)
        );
        assert_eq!(control.work, stop);
    }
    for stop_poll in [1, 2] {
        let mut control = Control {
            stop_poll: Some(stop_poll),
            ..Control::default()
        };
        assert!(matches!(
            SpatialConstruction::measure(
                input(&source),
                SceneValidationLimits::default(),
                &mut control
            ),
            Err(SpatialAuthoringFailure::Control(_))
        ));
    }
    for stop in 0..6 {
        let construction = SpatialConstruction::measure(
            input(&source),
            SceneValidationLimits::default(),
            &mut Control::default(),
        )
        .unwrap();
        let mut control = Control {
            stop: Some(stop),
            ..Control::default()
        };
        let allocations = allocation_counter::measure(|| {
            assert!(
                matches!(construction.build(&mut control), Err(SpatialStorageBuildError::Storage(TypedStorageBuildError::Control(Interrupted(actual)))) if actual == stop)
            );
        });
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
        assert_eq!(control.work, stop);
    }
}
