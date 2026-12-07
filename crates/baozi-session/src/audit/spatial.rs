use baozi_core::{Primitive, Scene, TopologyKind};
use baozi_eval::{
    EvalError, EvaluatedPrimitive, ScenePose, WidePose, audit::ContactAuditReport,
    visible_mesh_placements,
};
use baozi_model::ModelLedger;
use serde::Serialize;

use super::{Evaluation, PreparedScene};
use crate::SessionError;
use crate::error::{eval_error, invalid};
use crate::revision::invalid_model;

#[derive(Default, Serialize)]
struct SpatialSummary<'a> {
    bounds_min_m: Option<[f64; 3]>,
    bounds_max_m: Option<[f64; 3]>,
    extents_m: Option<[f64; 3]>,
    aspect_ratio: Option<[f64; 3]>,
    part_count: usize,
    triangle_count: u64,
    #[serde(flatten)]
    contact: Option<ContactSummary<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kinematic_sweep_passed: Option<bool>,
}

#[derive(Serialize)]
struct ContactSummary<'a> {
    intersecting_pairs: u64,
    near_gap_pairs: u64,
    touching_pairs: u64,
    unknown_pairs: u64,
    floating_parts: Vec<&'a str>,
    floating_parts_total: usize,
    floating_parts_truncated: bool,
    contact_incomplete: bool,
}

impl<'a> From<&'a ContactAuditReport> for ContactSummary<'a> {
    fn from(report: &'a ContactAuditReport) -> Self {
        const MAX_FLOATING_PARTS: usize = 64;
        const MAX_LABEL_BYTES: usize = 16 * 1024;

        let mut remaining = MAX_LABEL_BYTES;
        let floating_parts: Vec<_> = report
            .floating_body_indices
            .iter()
            .filter_map(|&index| report.body_label(index))
            .filter(|label| {
                let Some(bytes) = remaining.checked_sub(label.len()) else {
                    return false;
                };
                remaining = bytes;
                true
            })
            .take(MAX_FLOATING_PARTS)
            .collect();
        let counts = report.status_counts;
        Self {
            intersecting_pairs: counts.intersecting,
            near_gap_pairs: counts.near_gap,
            touching_pairs: counts.contact,
            unknown_pairs: counts.unknown,
            floating_parts_total: report.floating_bodies_total,
            floating_parts_truncated: floating_parts.len() < report.floating_bodies_total,
            floating_parts,
            contact_incomplete: report.incomplete
                || report.floating_incomplete
                || report.diagnostics.mating_budget_exceeded,
        }
    }
}

impl Evaluation<'_, '_> {
    pub(crate) fn spatial_summary(
        &self,
        prepared: &PreparedScene,
        kinematic_sweep_passed: Option<bool>,
    ) -> Result<serde_json::Value, SessionError> {
        let scene = &prepared.build.scene;
        let sampled = prepared.pose.as_ref();
        let cancel = Some(&self.control.cancellation);
        let (ledger, needs_wide) = self.admit_spatial(scene, sampled)?;
        let rest = (needs_wide && sampled.is_none())
            .then(|| ScenePose::prepare_rest_for_wide(scene, cancel))
            .transpose()
            .map_err(eval_error)?;
        let wide = sampled
            .or(rest.as_ref())
            .filter(|_| needs_wide)
            .map(|pose| WidePose::new(scene, pose, cancel))
            .transpose()
            .map_err(eval_error)?;
        let mut bounds: Option<([f64; 3], [f64; 3])> = None;
        let mut summary = SpatialSummary {
            part_count: ledger.usage().instances,
            triangle_count: ledger.usage().triangles as u64,
            contact: prepared
                .contacts
                .as_ref()
                .map(|analysis| (&analysis.report).into()),
            kinematic_sweep_passed,
            ..SpatialSummary::default()
        };
        for source in visible_mesh_placements(scene, sampled, cancel).map_err(eval_error)? {
            let (mesh, instance, placements) = source.map_err(eval_error)?;
            let mesh = &scene[mesh];
            for (index, primitive) in mesh.primitives.iter().enumerate() {
                self.control.check()?;
                if primitive.positions.is_empty() {
                    continue;
                }
                let mut scratch = EvaluatedPrimitive::default();
                for placement in 0..placements {
                    self.control.check()?;
                    if let Some(instance) = instance {
                        wide.as_ref()
                            .expect("spatial admission found instanced vertices")
                            .deform_primitive_at(instance, placement, index, false, &mut scratch)
                            .map_err(eval_error)?;
                    }
                    for vertex in 0..primitive.positions.len() {
                        if vertex % 1024 == 0 {
                            self.control.check()?;
                        }
                        let point = if instance.is_some() {
                            scratch.positions_f64()[vertex]
                        } else {
                            primitive.positions.get_f64(vertex)
                        };
                        let (min, max) = bounds.get_or_insert((point, point));
                        for axis in 0..3 {
                            min[axis] = min[axis].min(point[axis]);
                            max[axis] = max[axis].max(point[axis]);
                        }
                    }
                }
            }
        }
        if let Some((min, max)) = bounds {
            summary.set_bounds(min, max, scene.space.unit_scale_to_meters.unwrap_or(1.0))?;
        }
        serde_json::to_value(summary).map_err(invalid)
    }

    fn admit_spatial(
        &self,
        scene: &Scene,
        pose: Option<&ScenePose>,
    ) -> Result<(ModelLedger, bool), SessionError> {
        let cancel = Some(&self.control.cancellation);
        let mut ledger = ModelLedger::new(&self.budget.model);
        let mut scratch = 0;
        for source in visible_mesh_placements(scene, pose, cancel).map_err(eval_error)? {
            let (mesh, instance, placements) = source.map_err(eval_error)?;
            ledger.charge_instances(placements).map_err(invalid_model)?;
            for primitive in &scene[mesh].primitives {
                self.control.check()?;
                let vertices = primitive.positions.len();
                let triangles = self.count_triangles(primitive, &mut ledger)?;
                ledger
                    .charge_geometry(
                        expanded(vertices, placements, "spatial vertices")?,
                        expanded(triangles, placements, "spatial triangles")?,
                    )
                    .map_err(invalid_model)?;
                let mut steps = vertices.saturating_add(1);
                if let Some(instance) = instance
                    && vertices != 0
                {
                    let (deformation, bytes) = WidePose::position_deformation_cost(
                        scene, pose, instance, primitive, cancel,
                    )
                    .map_err(eval_error)?;
                    steps = steps.saturating_add(deformation);
                    scratch = scratch.max(bytes);
                }
                ledger
                    .charge_work(expanded(steps, placements, "spatial work steps")?)
                    .map_err(invalid_model)?;
            }
        }
        if scratch != 0 {
            ledger.charge_memory(scratch).map_err(invalid_model)?;
            let pose_bytes =
                WidePose::working_bytes(scene, pose.is_none(), cancel).map_err(eval_error)?;
            ledger.charge_memory(pose_bytes).map_err(invalid_model)?;
        }
        self.control.check()?;
        Ok((ledger, scratch != 0))
    }

    fn count_triangles(
        &self,
        primitive: &Primitive,
        ledger: &mut ModelLedger,
    ) -> Result<usize, SessionError> {
        Ok(match primitive.topology {
            TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
                primitive.face_count()
            }
            TopologyKind::Polygons => {
                ledger
                    .charge_work(primitive.face_count())
                    .map_err(invalid_model)?;
                let mut triangles = 0;
                for chunk in primitive
                    .polygon_face_sizes
                    .as_deref()
                    .unwrap_or_default()
                    .chunks(1024)
                {
                    self.control.check()?;
                    triangles += chunk
                        .iter()
                        .map(|&corners| corners.saturating_sub(2) as usize)
                        .sum::<usize>();
                }
                triangles
            }
            _ => 0,
        })
    }
}

impl SpatialSummary<'_> {
    fn set_bounds(&mut self, min: [f64; 3], max: [f64; 3], scale: f64) -> Result<(), SessionError> {
        let min_m = min.map(|value| value * scale);
        let max_m = max.map(|value| value * scale);
        let extents = std::array::from_fn(|axis| {
            let extent = max[axis] - min[axis];
            if extent.is_finite() {
                extent * scale
            } else {
                max_m[axis] - min_m[axis]
            }
        });
        if !min_m
            .into_iter()
            .chain(max_m)
            .chain(extents)
            .all(f64::is_finite)
        {
            return Err(eval_error(EvalError::NonFinite("metric bounds")));
        }
        let longest = extents.into_iter().fold(0.0, f64::max);
        self.bounds_min_m = Some(min_m);
        self.bounds_max_m = Some(max_m);
        self.extents_m = Some(extents);
        self.aspect_ratio = Some(if longest > 0.0 {
            extents.map(|extent| extent / longest)
        } else {
            [0.0; 3]
        });
        Ok(())
    }
}

fn expanded(rows: usize, placements: usize, resource: &'static str) -> Result<usize, SessionError> {
    rows.checked_mul(placements)
        .ok_or_else(|| eval_error(EvalError::LimitExceeded(resource)))
}
