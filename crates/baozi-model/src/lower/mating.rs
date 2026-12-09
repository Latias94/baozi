use std::collections::{BTreeMap, btree_map::Entry};
use std::ops::Range;

use baozi_core::{MetadataValue, NodeId, Scene};

use super::placement::PlacedNodes;
use super::{SceneLowerer, node_matrix};
use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::{DiagnosticSeverity, ModelDiagnostic, ModelError, ModelErrorKind};
use crate::external::core_affine_to_row_major;
use crate::math::{
    IDENTITY, Mat4D, Vec3D, cross, dot, invert_affine, is_finite, length, mul, mul_scalar,
    normalize, position_key, sub, transform_point, transform_vec,
};
use crate::mating::{
    MatingPatch, MatingRelation, SupportNormal, active_instance, contains_projected,
    instance_transforms, mating_visibility, visit_triangles,
};

mod overlap;

pub(super) struct PendingMating {
    patch: MatingPatch,
    reference: NodeId,
    label_nodes: [NodeId; 2],
    exact_to_local: Mat4D,
    fitted_world: Option<Mat4D>,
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
            fitted_world: reference.fitted_world,
            target,
            child: child.subtree.clone(),
        });
        Ok(())
    }

    pub(crate) fn finish_mating(
        &mut self,
        embed: bool,
        diagnostics: &mut Vec<ModelDiagnostic>,
    ) -> Result<(), ModelError> {
        self.ledger
            .charge_buffer(self.pending_mates.len(), size_of::<MatingRelation>())?;
        self.mating_relations
            .reserve_exact(self.pending_mates.len());
        if !self.pending_mates.is_empty() {
            let visible = mating_visibility(&self.scene, &mut self.ledger, self.control)?;
            for pending in std::mem::take(&mut self.pending_mates) {
                self.control.check()?;
                let reconciles = pending.fitted_world.is_some();
                let reference = pending.reference;
                let message = match pending.lower(
                    &self.scene,
                    &visible,
                    &self.mesh_bind_frames,
                    &mut self.ledger,
                    self.control,
                ) {
                    Ok(Some(relation)) => {
                        self.mating_relations.push(relation);
                        continue;
                    }
                    Ok(None) => "fitted mating has no reliably mapped contact footprint".to_owned(),
                    Err(error) if reconciles && error.kind == ModelErrorKind::SingularTransform => {
                        error.message
                    }
                    Err(error) => return Err(error),
                };
                diagnostics.push(ModelDiagnostic {
                    code: "fit_bounds.mating_invalid".into(),
                    severity: DiagnosticSeverity::Warning,
                    message,
                    node: Some(node_label(&self.scene, reference)),
                });
            }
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
        visible: &[bool],
        mesh_bind_frames: &BTreeMap<NodeId, Mat4D>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Option<MatingRelation>, ModelError> {
        let target = mesh_nodes(scene, visible, self.target, ledger, control)?;
        let child = mesh_nodes(scene, visible, self.child, ledger, control)?;
        let mut walk = FrameWalk {
            scene,
            mesh_bind_frames,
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
                walk.visit(&target, |points, _| {
                    support.consider(points);
                    Ok(())
                })?;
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
        let gap_in_reference = self.patch.gap * normal_scale(&self.exact_to_local, normal);
        let expected_gap_meters = if let Some(world) = self.fitted_world {
            let gap = gap_in_reference * normal_scale(&world, local_normal(&world, normal)?);
            if !is_finite(transform_point(&world, point))
                || !gap.is_finite()
                || (gap == 0.0 && self.patch.gap != 0.0)
            {
                return Err(ModelError::singular_transform(
                    "fitted mating plane or separation is outside finite world coordinates",
                ));
            }
            gap
        } else {
            self.patch.gap
        };
        let overlap = if self.patch.on_top {
            walk.planar_overlap([&target, &child], point, normal, [u, v], gap_in_reference)?
        } else if let Some(target_uv) = walk.footprint(&target, point, normal, [u, v], 0.0)?
            && let Some(child_uv) = walk.footprint(
                &child,
                point,
                mul_scalar(normal, -1.0),
                [u, v],
                -gap_in_reference,
            )?
        {
            intersect_rectangles(target_uv, child_uv)
        } else {
            None
        };
        let footprint = match overlap {
            Some(bounds) => bounds,
            None if self.fitted_world.is_some() => return Ok(None),
            None => [[0.0; 2]; 2],
        };
        let [target_label, child_label] = self.label_nodes.map(|id| node_label(scene, id));
        let label = format!("{target_label} -> {child_label}");
        walk.ledger.charge_memory(label.len())?;
        Ok(Some(MatingRelation {
            target_leaf_nodes: target,
            child_leaf_nodes: child,
            reference_node: self.reference,
            plane_point_local: point,
            plane_normal_local: normal,
            u_axis_local: u,
            v_axis_local: v,
            footprint_min_uv: footprint[0],
            footprint_max_uv: footprint[1],
            expected_gap_meters,
            label,
        }))
    }
}

fn normal_scale(matrix: &Mat4D, destination_normal: Vec3D) -> f64 {
    length(std::array::from_fn(|axis| {
        dot(
            destination_normal,
            std::array::from_fn(|row| matrix[row][axis]),
        )
    }))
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
    visible: &[bool],
    range: Range<usize>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<NodeId>, ModelError> {
    ledger.charge_work(range.len())?;
    let has_active_mesh = |index: usize| {
        visible[index]
            && scene.nodes[index].mesh_instances.iter().any(|&id| {
                scene[id].collision_role.is_structural_mass()
                    && active_instance(&scene[id], visible)
            })
    };
    let count = range.clone().try_fold(0, |count, index| {
        if index.is_multiple_of(1024) {
            control.check()?;
        }
        Ok(count + usize::from(has_active_mesh(index)))
    })?;
    ledger.charge_buffer(count, size_of::<NodeId>())?;
    let mut leaves = Vec::with_capacity(count);
    for index in range.filter(|&index| has_active_mesh(index)) {
        leaves.push(NodeId::new(u32::try_from(index).map_err(|_| overflow())?));
    }
    Ok(leaves)
}

struct FrameWalk<'a, 'control> {
    scene: &'a Scene,
    mesh_bind_frames: &'a BTreeMap<NodeId, Mat4D>,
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
            reference_to_node = mul(&node_matrix(&self.scene[node]), &reference_to_node);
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
            let local = self
                .mesh_bind_frames
                .get(&node)
                .copied()
                .unwrap_or_else(|| node_matrix(&self.scene[node]));
            relative = mul(&local, &relative);
            node = self.scene[node].parent.ok_or_else(|| {
                ModelError::singular_transform("mating bodies have no common scene ancestor")
            })?;
        }
    }

    fn visit(
        &mut self,
        nodes: &[NodeId],
        mut visit: impl FnMut([Vec3D; 3], &mut ModelLedger) -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        for &node in nodes {
            let relative = self.transform_to_reference(node)?;
            for &id in &self.scene[node].mesh_instances {
                self.control.check()?;
                let instance = &self.scene[id];
                if !instance.collision_role.is_structural_mass() {
                    continue;
                }
                for transform in instance_transforms(instance) {
                    let matrix = mul(&relative, &core_affine_to_row_major(transform.to_matrix()));
                    for primitive in &self.scene[instance.mesh].primitives {
                        visit_triangles(
                            primitive,
                            &matrix,
                            false,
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

    fn footprint(
        &mut self,
        nodes: &[NodeId],
        point: Vec3D,
        outward: Vec3D,
        axes: [Vec3D; 2],
        height: f64,
    ) -> Result<Option<Rectangle>, ModelError> {
        let mut patch = Footprint::default();
        self.visit(nodes, |triangle, ledger| {
            patch.include(
                triangle.map(|p| sub(p, point)),
                outward,
                axes,
                height,
                ledger,
            )
        })?;
        patch.rectangle(self.control)
    }
}

type Rectangle = [[f64; 2]; 2];
type EdgeKey = [[u64; 3]; 2];

#[derive(Default)]
struct Footprint {
    triangles: Vec<PatchTriangle>,
    edges: BTreeMap<EdgeKey, PatchEdge>,
    origin_triangle: Option<usize>,
}

struct PatchTriangle {
    parent: usize,
    supports_origin: bool,
    uv: [[f64; 2]; 3],
}

struct PatchEdge {
    triangle: usize,
    side: usize,
    forward: bool,
    paired: bool,
    ambiguous: bool,
}

impl Footprint {
    fn include(
        &mut self,
        triangle: [Vec3D; 3],
        outward: Vec3D,
        axes: [Vec3D; 2],
        height: f64,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        let Some(normal) = planar_normal(triangle, outward, height) else {
            return Ok(());
        };
        let supports_origin =
            contains_projected(triangle, mul_scalar(outward, height), normal, 2e-6);
        let id = self.triangles.len();
        if id == self.triangles.capacity() {
            let additional = id.max(4);
            ledger.charge_buffer(additional, size_of::<PatchTriangle>())?;
            self.triangles
                .try_reserve_exact(additional)
                .map_err(|_| overflow())?;
        }
        self.triangles.push(PatchTriangle {
            parent: id,
            supports_origin,
            uv: triangle.map(|point| axes.map(|axis| dot(point, axis))),
        });
        if supports_origin {
            self.origin_triangle.get_or_insert(id);
        }
        let keys = triangle.map(position_key);
        for side in 0..3 {
            let a = keys[side];
            let b = keys[(side + 1) % 3];
            let forward = a < b;
            match self.edges.entry([a.min(b), a.max(b)]) {
                Entry::Vacant(edge) => {
                    ledger.charge_buffer(1, size_of::<(EdgeKey, PatchEdge)>() + 32)?;
                    edge.insert(PatchEdge {
                        triangle: id,
                        side,
                        forward,
                        paired: false,
                        ambiguous: false,
                    });
                }
                Entry::Occupied(mut edge) => {
                    let edge = edge.get_mut();
                    edge.ambiguous |= edge.paired || edge.forward == forward;
                    edge.paired = true;
                    let a = patch_root(&mut self.triangles, edge.triangle);
                    let b = patch_root(&mut self.triangles, id);
                    self.triangles[a.max(b)].parent = a.min(b);
                }
            }
        }
        Ok(())
    }

    fn rectangle(mut self, control: CsgControl<'_>) -> Result<Option<Rectangle>, ModelError> {
        let Some(origin) = self.origin_triangle else {
            return Ok(None);
        };
        let root = patch_root(&mut self.triangles, origin);
        let mut bounds = [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
        for id in 0..self.triangles.len() {
            if id.is_multiple_of(256) {
                control.check()?;
            }
            if patch_root(&mut self.triangles, id) == root {
                for uv in self.triangles[id].uv {
                    extend_bounds(&mut bounds, uv);
                }
            } else if self.triangles[id].supports_origin {
                return Ok(None);
            }
        }
        let mut inside = bounds;
        for (index, edge) in self.edges.values().enumerate() {
            if index.is_multiple_of(256) {
                control.check()?;
            }
            if patch_root(&mut self.triangles, edge.triangle) != root {
                continue;
            }
            if edge.ambiguous {
                return Ok(None);
            }
            if !edge.paired {
                let uv = self.triangles[edge.triangle].uv;
                if !include_boundary(bounds, &mut inside, uv[edge.side], uv[(edge.side + 1) % 3]) {
                    return Ok(None);
                }
            }
        }
        Ok(Some(inside))
    }
}

fn planar_normal(triangle: [Vec3D; 3], outward: Vec3D, height: f64) -> Option<Vec3D> {
    let first = sub(triangle[1], triangle[0]);
    let second = sub(triangle[2], triangle[0]);
    let normal = normalize(cross(first, second))?;
    let tolerance = 2e-6 * length(first).max(length(second)).max(height.abs());
    (dot(normal, outward) >= 1.0 - 2e-6
        && triangle
            .iter()
            .all(|&point| (dot(point, outward) - height).abs() <= tolerance))
    .then_some(normal)
}

fn patch_root(triangles: &mut [PatchTriangle], mut id: usize) -> usize {
    while triangles[id].parent != id {
        triangles[id].parent = triangles[triangles[id].parent].parent;
        id = triangles[id].parent;
    }
    id
}

fn extend_bounds([min, max]: &mut Rectangle, uv: [f64; 2]) {
    for axis in 0..2 {
        min[axis] = min[axis].min(uv[axis]);
        max[axis] = max[axis].max(uv[axis]);
    }
}

// A rectangular exemption requires every boundary to lie on a rectangle side.
// Interior boundaries would enclose a hole or cut out part of the rectangle.
fn include_boundary(bounds: Rectangle, inside: &mut Rectangle, a: [f64; 2], b: [f64; 2]) -> bool {
    for (side, bound) in bounds.into_iter().enumerate() {
        for axis in 0..2 {
            let tolerance = 2e-6 * (bounds[1][axis] - bounds[0][axis]);
            if (a[axis] - bound[axis])
                .abs()
                .max((b[axis] - bound[axis]).abs())
                <= tolerance
            {
                inside[side][axis] = if side == 0 {
                    inside[side][axis].max(a[axis]).max(b[axis])
                } else {
                    inside[side][axis].min(a[axis]).min(b[axis])
                };
                return true;
            }
        }
    }
    false
}

fn intersect_rectangles(
    [min, max]: Rectangle,
    [other_min, other_max]: Rectangle,
) -> Option<Rectangle> {
    let min = std::array::from_fn(|axis| min[axis].max(other_min[axis]));
    let max = std::array::from_fn(|axis| max[axis].min(other_max[axis]));
    (0..2)
        .all(|axis| min[axis] < max[axis])
        .then_some([min, max])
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
