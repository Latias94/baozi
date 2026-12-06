use std::f64::consts::PI;
use std::sync::Arc;

use baozi_core::{CancellationToken, TopologyKind};

use super::{Evaluated, Evaluator, ExternalShape, Shape, evaluate::polygon, primitive_budget};
use crate::budget::overflow;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::{ExternalCleanupControl, ExternalCleanupReport, external_scene_bounds};
use crate::lower::bill_scene_clone;
use crate::math::{IDENTITY, Vec3D, is_finite, mul, scale, sub, translate};
use crate::primitives::make_box_between;
use crate::recipe::{CollisionProxyKind, ExternalCleanupStep};
use crate::socket::{Aabb64, BuiltInAnchor};

const MIN_CAPSULE_RADIUS: f64 = 1e-6;

impl Evaluator<'_, '_> {
    pub(super) fn condition_external(
        &mut self,
        source: &str,
        steps: &[ExternalCleanupStep],
        def_name: &str,
    ) -> Result<Evaluated, ModelError> {
        validate_cleanup_steps(steps)?;
        let source = self.eval(source)?;
        let Shape::External(external) = &source.shape else {
            return Err(invalid("condition_external requires an external scene"));
        };
        let fallback;
        let cancellation = match self.control.cancel {
            Some(token) => token,
            None => {
                fallback = CancellationToken::new();
                &fallback
            }
        };
        let control = ExternalCleanupControl {
            cancellation,
            #[cfg(not(target_arch = "wasm32"))]
            deadline: self.control.deadline,
        };
        control.check()?;
        bill_scene_clone(&external.scene, &mut self.ledger, self.control)?;
        for mesh in &external.scene.meshes {
            for primitive in &mesh.primitives {
                control.check()?;
                let vertices = primitive.positions.len();
                let triangles = match primitive.topology {
                    TopologyKind::Triangles
                    | TopologyKind::TriangleStrip
                    | TopologyKind::TriangleFan => primitive.face_count(),
                    _ => 0,
                };
                self.ledger.charge_geometry(vertices, triangles)?;
                self.ledger.charge_work(
                    vertices
                        .checked_add(primitive.corner_count())
                        .ok_or_else(overflow)?,
                )?;
            }
        }
        control.check()?;
        let mut candidate = external.scene.clone();
        let report = self.resolver.condition_external(
            &mut candidate,
            steps,
            def_name,
            &external.logical_ref,
            &mut self.ledger,
            &control,
        );
        control.check()?;
        let mut report = report?;
        let bounds = external_scene_bounds(&candidate, &mut self.ledger, self.control)?;
        self.ledger
            .charge_buffer(1, size_of::<ExternalCleanupReport>())?;
        for (actual, expected) in [
            (&mut report.logical_ref, external.logical_ref.as_ref()),
            (&mut report.def_name, def_name),
        ] {
            if actual.as_str() != expected {
                self.ledger.charge_memory(expected.len())?;
                *actual = expected.to_owned();
            }
        }
        control.check()?;
        self.cleanup_reports.push(report);
        Ok(Evaluated {
            shape: Shape::External(Arc::new(ExternalShape {
                scene: candidate,
                logical_ref: Arc::clone(&external.logical_ref),
            })),
            bounds,
            ..source.as_ref().clone()
        })
    }

    pub(super) fn fit_bounds(
        &mut self,
        source: &str,
        target_extent_m: Option<f64>,
        fit_box_m: Option<Vec3D>,
        center_xz: bool,
        ground_y: bool,
    ) -> Result<Evaluated, ModelError> {
        let target = match (target_extent_m, fit_box_m) {
            (Some(extent), None) => [extent; 3],
            (None, Some(size)) => size,
            _ => {
                return Err(invalid(
                    "fit_bounds requires exactly one of target_extent_m or fit_box_m",
                ));
            }
        };
        if !target
            .into_iter()
            .all(|size| size.is_finite() && size > 0.0)
        {
            return Err(invalid(
                "fit_bounds target dimensions must be finite and positive",
            ));
        }
        let (source, bounds) = self.required_source_bounds(source, "fit_bounds")?;
        let extent = sub(bounds.max, bounds.min);
        let factor = extent
            .into_iter()
            .zip(target)
            .filter(|&(size, _)| size > 0.0)
            .map(|(size, target)| target / size)
            .fold(f64::INFINITY, f64::min);
        if !factor.is_finite() || factor <= 0.0 {
            return Err(invalid("fit_bounds scale must be finite and positive"));
        }
        let [x, y, z] = bounds.anchor_point(BuiltInAnchor::BottomCenter);
        let scaled_offset = [
            if center_xz { -x * factor } else { 0.0 },
            if ground_y { -y * factor } else { 0.0 },
            if center_xz { -z * factor } else { 0.0 },
        ];
        let mat = mul(&translate(scaled_offset), &scale([factor; 3]));
        let mut fitted = source.as_ref().clone().transformed(&mat)?;
        fitted.reconcile_mating = matches!(fitted.shape, Shape::Group(_));
        Ok(fitted)
    }

    pub(super) fn collision_proxy(
        &mut self,
        source: &str,
        kind: CollisionProxyKind,
        margin_m: f64,
        segments: u32,
    ) -> Result<Evaluated, ModelError> {
        if !margin_m.is_finite() || margin_m < 0.0 {
            return Err(invalid(
                "collision_proxy margin_m must be finite and nonnegative",
            ));
        }
        if !(8..=64).contains(&segments) {
            return Err(invalid("collision_proxy segments must be within 8..=64"));
        }
        let (_, bounds) = self.required_source_bounds(source, "collision_proxy")?;
        let min = bounds.min.map(|value| value - margin_m);
        let max = bounds.max.map(|value| value + margin_m);
        if !is_finite(sub(max, min)) {
            return Err(invalid(
                "collision_proxy expanded bounds must have finite extents",
            ));
        }
        self.control.check()?;
        let proxy = match kind {
            CollisionProxyKind::Box => {
                primitive_budget::reserve(&mut self.ledger, 8, 12)?;
                polygon(make_box_between(min, max)?)
            }
            CollisionProxyKind::Capsule => {
                let center = Aabb64 { min, max }.anchor_point(BuiltInAnchor::Center);
                let [hx, hy, hz] = std::array::from_fn(|axis| {
                    (center[axis] - min[axis]).max(max[axis] - center[axis])
                });
                // A ring's apothem encloses the horizontal corner radius. Both end
                // rings extend to the corner heights, so the straight section alone
                // encloses the box, even at the minimum segment count.
                let radius =
                    (hx.hypot(hz) / (PI / f64::from(segments)).cos()).max(MIN_CAPSULE_RADIUS);
                let mesh = primitive_budget::capsule(
                    radius,
                    2.0 * hy,
                    segments,
                    segments.div_ceil(4),
                    &mut self.ledger,
                )?;
                polygon(mesh).transformed(&translate(center))?
            }
        };
        self.control.check()?;
        Ok(proxy)
    }

    fn required_source_bounds(
        &mut self,
        source: &str,
        op: &str,
    ) -> Result<(Arc<Evaluated>, Aabb64), ModelError> {
        let source = self.eval(source)?;
        let bounds = self
            .placed_bounds(&source, &[], &IDENTITY, 1)?
            .ok_or_else(|| invalid(format!("{op} requires nonempty evaluated bounds")))?;
        let extent = sub(bounds.max, bounds.min);
        if !is_finite(extent) || extent == [0.0; 3] {
            return Err(invalid(format!("{op} requires a finite, nonzero extent")));
        }
        Ok((source, bounds))
    }
}

fn validate_cleanup_steps(steps: &[ExternalCleanupStep]) -> Result<(), ModelError> {
    if !(1..=32).contains(&steps.len()) {
        return Err(invalid("condition_external requires 1..=32 steps"));
    }
    for (index, step) in steps.iter().enumerate() {
        let message = match *step {
            ExternalCleanupStep::Simplify {
                target_ratio,
                target_triangles,
                ..
            } if !matches!((target_ratio, target_triangles), (Some(ratio), None) if ratio > 0.0 && ratio <= 1.0)
                && !matches!((target_ratio, target_triangles), (None, Some(1..))) =>
            {
                "simplify requires target_ratio in (0, 1] or target_triangles >= 1, exclusively"
            }
            ExternalCleanupStep::Simplify {
                max_error: Some(error),
                ..
            } if !(0.0..=f64::from(f32::MAX)).contains(&error)
                || (error != 0.0 && error as f32 == 0.0) =>
            {
                "simplify max_error must be nonnegative and representable in f32 mesh-local units"
            }
            ExternalCleanupStep::RecomputeNormals {
                smooth_angle_deg: Some(angle),
                ..
            } if !(0.0..=180.0).contains(&angle) => {
                "recompute_normals smooth_angle_deg must be within 0..=180"
            }
            _ => continue,
        };
        return Err(invalid(format!(
            "condition_external step {index}: {message}"
        )));
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
