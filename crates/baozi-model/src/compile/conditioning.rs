use std::f64::consts::PI;
use std::sync::Arc;

use baozi_core::{CancellationToken, TopologyKind};

use super::{Evaluated, Evaluator, ExternalShape, Shape, evaluate::polygon, primitive_budget};
use crate::budget::{overflow, product};
use crate::error::{ModelError, ModelErrorKind};
use crate::external::{
    ExternalCleanupControl, ExternalCleanupReport, external_scene_bounds, validate_cleanup_steps,
};
use crate::lower::bill_scene_clone;
use crate::math::{IDENTITY, Vec3D, add, cross, dot, is_finite, mul, scale, sub, translate};
use crate::primitives::{capsule_profile, make_box_between, ring_position};
use crate::recipe::{CollisionProxyKind, ExternalCleanupStep};
use crate::socket::{Aabb64, BuiltInAnchor};

const MIN_CAPSULE_RADIUS: f64 = 1e-6;
const MAX_PROXY_SEGMENTS: u32 = 64;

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
        let report = self.assets.resolver.condition_external(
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
        name: &str,
        source: &str,
        kind: CollisionProxyKind,
        margin_m: f64,
        segments: u32,
    ) -> Result<Evaluated, ModelError> {
        kind.validate()?;
        if !margin_m.is_finite() || margin_m < 0.0 {
            return Err(invalid(
                "collision_proxy margin_m must be finite and nonnegative",
            ));
        }
        if !(8..=MAX_PROXY_SEGMENTS).contains(&segments) {
            return Err(invalid("collision_proxy segments must be within 8..=64"));
        }
        if matches!(
            kind,
            CollisionProxyKind::ConvexHull { .. } | CollisionProxyKind::ConvexDecomposition { .. }
        ) {
            let source = self.eval(source)?;
            return self.convex_proxy(name, &source, kind, margin_m);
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
            CollisionProxyKind::Capsule => self.capsule_proxy(Aabb64 { min, max }, segments)?,
            _ => unreachable!("convex proxies handled above"),
        };
        self.control.check()?;
        Ok(proxy)
    }

    fn capsule_proxy(&mut self, bounds: Aabb64, segments: u32) -> Result<Evaluated, ModelError> {
        self.ledger.check_segments(segments)?;
        let latitudes = segments.div_ceil(4);
        let center = bounds.anchor_point(BuiltInAnchor::Center);
        let [hx, hy, hz] = std::array::from_fn(|axis| {
            (center[axis] - bounds.min[axis]).max(bounds.max[axis] - center[axis])
        });
        // The ring's apothem covers the horizontal corner radius, and the centers
        // of both end rings reach the bounds' Y extrema before rounding.
        let radius = (hx.hypot(hz) / (PI / f64::from(segments)).cos()).max(MIN_CAPSULE_RADIUS);
        let height = hy * 2.0;
        let corners = std::array::from_fn(|mask| {
            std::array::from_fn(|axis| {
                if mask & (1 << axis) == 0 {
                    bounds.min[axis]
                } else {
                    bounds.max[axis]
                }
            })
        });
        let translation_ulp = center
            .into_iter()
            .map(f64::abs)
            .map(|magnitude| magnitude.next_up() - magnitude)
            .fold(0.0, f64::max);
        let resolution = translation_ulp.max(radius.next_up() - radius);
        let mut fits = |radius: f64| -> Result<_, ModelError> {
            self.control.check()?;
            if !(radius + hy).is_finite() || !height.is_finite() {
                return Err(invalid("capsule proxy requires finite placed geometry"));
            }
            self.ledger
                .charge_work(product(segments as usize * latitudes as usize, 64)?)?;
            Ok(capsule_contains(
                radius,
                height,
                segments as usize,
                latitudes as usize,
                center,
                &corners,
            ))
        };
        let mut upper = radius;
        if !fits(radius)? {
            // A radius ULP may leave every translated vertex unchanged. Search at
            // the resolution of the final coordinates when that is coarser.
            let mut lower = radius;
            let mut step = resolution;
            loop {
                upper = (lower + step).max(lower.next_up());
                if fits(upper)? {
                    break;
                }
                lower = upper;
                step *= 2.0;
            }
            while upper - lower > resolution && lower.next_up() < upper {
                let middle = lower.midpoint(upper);
                if fits(middle)? {
                    upper = middle;
                } else {
                    lower = middle;
                }
            }
        }
        let mesh = primitive_budget::capsule(upper, height, segments, latitudes, &mut self.ledger)?;
        polygon(mesh).transformed(&translate(center))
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

fn capsule_contains(
    radius: f64,
    height: f64,
    segments: usize,
    latitudes: usize,
    center: Vec3D,
    corners: &[Vec3D; 8],
) -> bool {
    let inside = |a, b, c| {
        let normal = cross(sub(b, a), sub(c, a));
        is_finite(normal)
            && corners
                .iter()
                .all(|&corner| dot(normal, sub(corner, a)) < 0.0)
    };
    let ring = |profile| {
        let mut positions = [center; MAX_PROXY_SEGMENTS as usize];
        for (index, point) in positions[..segments].iter_mut().enumerate() {
            *point = add(center, ring_position(profile, index, segments));
        }
        positions
    };
    let mut profile = capsule_profile(radius, height, latitudes);
    let mut below = ring(profile.next().expect("capsule has a bottom pole"));
    let mut bottom_pole = true;
    for section in profile {
        let top_pole = section[0] == 0.0;
        let above = ring(section);
        for index in 0..segments {
            let next = (index + 1) % segments;
            let (a, b, c, d) = (below[index], above[index], above[next], below[next]);
            // Match the revolved face winding and check both possible quad diagonals.
            let contained = if top_pole {
                inside(a, b, d)
            } else if bottom_pole {
                inside(a, b, c)
            } else {
                inside(a, b, c) && inside(b, c, d) && inside(c, d, a) && inside(d, a, b)
            };
            if !contained {
                return false;
            }
        }
        bottom_pole = false;
        below = above;
    }
    true
}

fn invalid(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
