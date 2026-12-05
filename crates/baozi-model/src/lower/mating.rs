use std::collections::BTreeMap;
use std::ops::Range;

use baozi_core::{MetadataValue, NodeId, Scene};

use super::SceneLowerer;
use super::placement::PlacedNodes;
use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::external::core_affine_to_row_major;
use crate::math::{
    IDENTITY, Mat4D, Vec3D, cross, det3, dot, invert_affine, length, mul, mul_scalar, normalize,
    sub, transform_point, transform_vec,
};
use crate::mating::{
    MatingPatch, MatingRelation, SupportNormal, contains_projected, visit_triangles,
};

pub(super) struct PendingMating {
    patch: MatingPatch,
    reference: NodeId,
    label_nodes: [NodeId; 2],
    exact_to_local: Mat4D,
    target: Range<usize>,
    child: Range<usize>,
}

impl SceneLowerer<'_> {
    pub(super) fn declare_mating(
        &mut self,
        patch: MatingPatch,
        reference: &PlacedNodes,
        target: Range<usize>,
        child: &PlacedNodes,
    ) -> Result<(), ModelError> {
        self.ledger.charge_buffer(1, size_of::<PendingMating>())?;
        self.pending_mates.push(PendingMating {
            patch,
            reference: reference.node,
            label_nodes: [reference.target, child.target],
            exact_to_local: reference.residual,
            target,
            child: child.subtree.clone(),
        });
        Ok(())
    }

    pub(crate) fn finish_mating(&mut self, embed: bool) -> Result<(), ModelError> {
        self.ledger
            .charge_buffer(self.pending_mates.len(), size_of::<MatingRelation>())?;
        self.mating_relations
            .reserve_exact(self.pending_mates.len());
        for pending in std::mem::take(&mut self.pending_mates) {
            self.control.check()?;
            let relation = pending.lower(&self.scene, &mut self.ledger, self.control)?;
            self.mating_relations.push(relation);
        }
        if embed {
            let mut bytes = 0_usize;
            for relation in &self.mating_relations {
                let endpoints = relation
                    .target_leaf_nodes
                    .len()
                    .checked_add(relation.child_leaf_nodes.len())
                    .ok_or_else(overflow)?;
                bytes = bytes
                    .checked_add(4096 + relation.label.len())
                    .ok_or_else(overflow)?;
                self.ledger
                    .charge_buffer(endpoints, size_of::<MetadataValue>())?;
            }
            self.ledger.charge_memory(bytes)?;
            self.scene.metadata.insert(
                "baozi_mating_relations_v1".into(),
                MetadataValue::Array(self.mating_relations.iter().map(metadata).collect()),
            );
        }
        Ok(())
    }
}

impl PendingMating {
    fn lower(
        self,
        scene: &Scene,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<MatingRelation, ModelError> {
        let target = mesh_nodes(scene, self.target, ledger, control)?;
        let child = mesh_nodes(scene, self.child, ledger, control)?;
        let mut walk = FrameWalk {
            scene,
            reference_frames: BTreeMap::new(),
            ledger,
            control,
        };
        walk.reference_frames(self.reference)?;
        let point = transform_point(&self.exact_to_local, self.patch.point);
        let preferred = local_normal(&self.exact_to_local, self.patch.preferred)?;
        let normal = match self.patch.normal {
            Some(normal) => local_normal(&self.exact_to_local, normal)?,
            None => {
                let mut support = SupportNormal::new(point, preferred);
                walk.visit(&target, |points| support.consider(points))?;
                support.normal()
            }
        };
        let mut u = transform_vec(&self.exact_to_local, self.patch.tangent);
        if length(cross(normal, u)) <= 1e-9 * length(u) {
            let axis = (0..3)
                .min_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))
                .unwrap();
            u = std::array::from_fn(|index| f64::from(index == axis));
        }
        let v = normalize(cross(normal, u))
            .ok_or_else(|| ModelError::singular_transform("invalid mating tangent basis"))?;
        let u = cross(v, normal);
        let mat_t_normal = std::array::from_fn(|axis| {
            dot(
                normal,
                std::array::from_fn(|row| self.exact_to_local[row][axis]),
            )
        });
        let gap_in_reference = self.patch.gap * length(mat_t_normal);
        let mut target_uv = Footprint::default();
        let mut child_uv = Footprint::default();
        walk.visit(&target, |points| {
            target_uv.include(points.map(|p| sub(p, point)), normal, [u, v], 0.0);
        })?;
        walk.visit(&child, |points| {
            child_uv.include(
                points.map(|p| sub(p, point)),
                mul_scalar(normal, -1.0),
                [u, v],
                -gap_in_reference,
            );
        })?;
        let [min, max] = target_uv.intersection(&child_uv).unwrap_or([[0.0; 2]; 2]);
        let [target_label, child_label] = self.label_nodes.map(|id| node_label(scene, id));
        let label = format!("{target_label} -> {child_label}");
        walk.ledger.charge_memory(label.len())?;
        Ok(MatingRelation {
            target_leaf_nodes: target,
            child_leaf_nodes: child,
            reference_node: self.reference,
            plane_point_local: point,
            plane_normal_local: normal,
            u_axis_local: u,
            v_axis_local: v,
            footprint_min_uv: min,
            footprint_max_uv: max,
            expected_gap_meters: self.patch.gap,
            label,
        })
    }
}

fn local_normal(matrix: &Mat4D, normal: Vec3D) -> Result<Vec3D, ModelError> {
    let inverse = invert_affine(matrix)?;
    normalize(std::array::from_fn(|axis| {
        dot(normal, std::array::from_fn(|row| inverse[row][axis]))
    }))
    .ok_or_else(|| ModelError::singular_transform("invalid mating plane normal"))
}

fn mesh_nodes(
    scene: &Scene,
    range: Range<usize>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<NodeId>, ModelError> {
    ledger.charge_work(range.len())?;
    let ids = || {
        range
            .clone()
            .filter(|&index| !scene.nodes[index].mesh_instances.is_empty())
    };
    let count = range.clone().try_fold(0, |count, index| {
        if index.is_multiple_of(1024) {
            control.check()?;
        }
        Ok(count + usize::from(!scene.nodes[index].mesh_instances.is_empty()))
    })?;
    ledger.charge_buffer(count, size_of::<NodeId>())?;
    let mut leaves = Vec::with_capacity(count);
    for index in ids() {
        leaves.push(NodeId::new(u32::try_from(index).map_err(|_| overflow())?));
    }
    Ok(leaves)
}

struct FrameWalk<'a, 'control> {
    scene: &'a Scene,
    reference_frames: BTreeMap<NodeId, Mat4D>,
    ledger: &'a mut ModelLedger,
    control: CsgControl<'control>,
}

impl FrameWalk<'_, '_> {
    fn reference_frames(&mut self, reference: NodeId) -> Result<(), ModelError> {
        let mut reference_to_node = IDENTITY;
        let mut node = reference;
        loop {
            self.control.check()?;
            self.ledger
                .charge_buffer(1, size_of::<(NodeId, Mat4D)>() + 32)?;
            self.ledger.charge_work(1)?;
            self.reference_frames
                .insert(node, invert_affine(&reference_to_node)?);
            let Some(parent) = self.scene[node].parent else {
                return Ok(());
            };
            reference_to_node = mul(
                &core_affine_to_row_major(self.scene[node].transform.to_matrix()),
                &reference_to_node,
            );
            node = parent;
        }
    }

    fn transform_to_reference(&mut self, mut node: NodeId) -> Result<Mat4D, ModelError> {
        let mut relative = IDENTITY;
        loop {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            if let Some(reference) = self.reference_frames.get(&node) {
                return Ok(mul(reference, &relative));
            }
            relative = mul(
                &core_affine_to_row_major(self.scene[node].transform.to_matrix()),
                &relative,
            );
            node = self.scene[node].parent.ok_or_else(|| {
                ModelError::singular_transform("mating bodies have no common scene ancestor")
            })?;
        }
    }

    fn visit(
        &mut self,
        nodes: &[NodeId],
        mut visit: impl FnMut([Vec3D; 3]),
    ) -> Result<(), ModelError> {
        for &node in nodes {
            let relative = self.transform_to_reference(node)?;
            for &id in &self.scene[node].mesh_instances {
                let instance = &self.scene[id];
                let transforms = instance.instance_transforms.as_deref().map_or(
                    std::slice::from_ref(&baozi_core::AuthoredTransform::IDENTITY),
                    |transforms| transforms,
                );
                for transform in transforms {
                    let matrix = mul(&relative, &core_affine_to_row_major(transform.to_matrix()));
                    for primitive in &self.scene[instance.mesh].primitives {
                        visit_triangles(
                            primitive,
                            &matrix,
                            det3(&matrix) < 0.0,
                            self.ledger,
                            self.control,
                            &mut visit,
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Footprint {
    bounds: Option<[[f64; 2]; 2]>,
    supports_origin: bool,
}

impl Footprint {
    fn include(&mut self, triangle: [Vec3D; 3], outward: Vec3D, axes: [Vec3D; 2], height: f64) {
        let first = sub(triangle[1], triangle[0]);
        let second = sub(triangle[2], triangle[0]);
        let Some(normal) = normalize(cross(first, second)) else {
            return;
        };
        let tolerance = 2e-6 * length(first).max(length(second)).max(height.abs());
        if dot(normal, outward) < 1.0 - 2e-6
            || triangle
                .iter()
                .any(|&point| (dot(point, outward) - height).abs() > tolerance)
        {
            return;
        }
        self.supports_origin |=
            contains_projected(triangle, mul_scalar(outward, height), normal, 2e-6);
        for point in triangle {
            let uv = axes.map(|axis| dot(point, axis));
            let [min, max] = self.bounds.get_or_insert([uv, uv]);
            for axis in 0..2 {
                min[axis] = min[axis].min(uv[axis]);
                max[axis] = max[axis].max(uv[axis]);
            }
        }
    }

    fn intersection(&self, other: &Self) -> Option<[[f64; 2]; 2]> {
        if !self.supports_origin {
            return None;
        }
        let [min, max] = self.bounds?;
        let [other_min, other_max] = other.bounds?;
        let min = std::array::from_fn(|axis| min[axis].max(other_min[axis]));
        let max = std::array::from_fn(|axis| max[axis].min(other_max[axis]));
        (0..2)
            .all(|axis| min[axis] <= max[axis])
            .then_some([min, max])
    }
}

fn node_label(scene: &Scene, id: NodeId) -> String {
    scene[id]
        .name
        .clone()
        .unwrap_or_else(|| format!("node {}", id.index()))
}

fn metadata(relation: &MatingRelation) -> MetadataValue {
    use MetadataValue::{Array, Float, Map, String, Uint};
    fn values<const N: usize>(data: [f64; N]) -> MetadataValue {
        Array(data.into_iter().map(Float).collect())
    }
    fn nodes(data: &[NodeId]) -> MetadataValue {
        Array(data.iter().map(|id| Uint(u64::from(id.0))).collect())
    }
    Map(BTreeMap::from([
        (
            "target_leaf_nodes".into(),
            nodes(&relation.target_leaf_nodes),
        ),
        ("child_leaf_nodes".into(), nodes(&relation.child_leaf_nodes)),
        (
            "reference_node".into(),
            Uint(u64::from(relation.reference_node.0)),
        ),
        (
            "plane_point_local".into(),
            values(relation.plane_point_local),
        ),
        (
            "plane_normal_local".into(),
            values(relation.plane_normal_local),
        ),
        ("u_axis_local".into(), values(relation.u_axis_local)),
        ("v_axis_local".into(), values(relation.v_axis_local)),
        ("footprint_min_uv".into(), values(relation.footprint_min_uv)),
        ("footprint_max_uv".into(), values(relation.footprint_max_uv)),
        (
            "expected_gap_meters".into(),
            Float(relation.expected_gap_meters),
        ),
        ("label".into(), String(relation.label.clone())),
    ]))
}
