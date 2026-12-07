use baozi_core::{Primitive, TopologyKind};
use baozi_eval::{
    EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose, WidePose, audit::ContactAuditReport,
    visible_mesh_placements,
};
use serde::Serialize;

use super::{Evaluation, PreparedScene};
use crate::SessionError;
use crate::error::{eval_error, invalid};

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
            .take(MAX_FLOATING_PARTS)
            .map_while(|label| {
                remaining = remaining.checked_sub(label.len())?;
                Some(label)
            })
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
            contact_incomplete: report.incomplete || report.floating_incomplete,
        }
    }
}

impl Evaluation<'_, '_> {
    pub(crate) fn spatial_summary(
        &self,
        prepared: &PreparedScene,
    ) -> Result<serde_json::Value, SessionError> {
        let scene = &prepared.build.scene;
        let cancel = Some(&self.control.cancellation);
        let mut rest = ScenePose::default();
        let mut wide = None;
        let mut scratch = EvaluatedPrimitive::default();
        let mut bounds: Option<([f64; 3], [f64; 3])> = None;
        let mut summary = SpatialSummary {
            contact: prepared
                .contacts
                .as_ref()
                .map(|analysis| (&analysis.report).into()),
            ..SpatialSummary::default()
        };
        if prepared.pose.is_none() && !scene.mesh_instances.is_empty() {
            SceneEvaluator::new()
                .evaluate_rest_with_cancellation(scene, &mut rest, cancel)
                .map_err(eval_error)?;
        }
        let pose = prepared.pose.as_ref().unwrap_or(&rest);
        for source in
            visible_mesh_placements(scene, prepared.pose.as_ref(), cancel).map_err(eval_error)?
        {
            let (mesh, instance, placements) = source.map_err(eval_error)?;
            summary.part_count += placements;
            let mesh = &scene[mesh];
            for (index, primitive) in mesh.primitives.iter().enumerate() {
                self.control.check()?;
                summary.triangle_count = summary
                    .triangle_count
                    .saturating_add(triangles(primitive).saturating_mul(placements as u64));
                if primitive.positions.is_empty() {
                    continue;
                }
                for placement in 0..placements {
                    if let Some(instance) = instance {
                        if wide.is_none() {
                            wide = Some(WidePose::new(scene, pose, cancel).map_err(eval_error)?);
                        }
                        wide.as_ref()
                            .expect("wide pose initialized")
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

fn triangles(primitive: &Primitive) -> u64 {
    match primitive.topology {
        TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
            primitive.face_count() as u64
        }
        TopologyKind::Polygons => primitive
            .polygon_face_sizes
            .iter()
            .flatten()
            .map(|&corners| u64::from(corners.saturating_sub(2)))
            .sum(),
        _ => 0,
    }
}
