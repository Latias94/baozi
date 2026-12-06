mod metadata;

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use baozi_core::{Axis, Handedness, MeshId, NodeId, Scene, SceneSpace, Vec3};
use baozi_eval::ContactMatingExemption;
use baozi_model::MatingRelation;
use baozi_postprocess::{ArenaRemap, PassContext, Pipeline, PostProcessError};

pub use metadata::{convert_metadata_space, has_metadata, read_metadata, update_metadata};

const MATING_BAND_METERS: f64 = 0.0002;

/// Diagnostic code for declarations whose original endpoints or frame could not be mapped.
pub const UNMAPPED_CODE: &str = "contact.mating_unmapped";

/// Converts an authored mating patch into an evaluator exemption with a 0.2 mm band.
pub fn exemption(relation: MatingRelation) -> ContactMatingExemption {
    ContactMatingExemption {
        target_leaf_nodes: relation.target_leaf_nodes,
        child_leaf_nodes: relation.child_leaf_nodes,
        reference_node: relation.reference_node,
        plane_point_local: relation.plane_point_local,
        plane_normal_local: relation.plane_normal_local,
        u_axis_local: relation.u_axis_local,
        v_axis_local: relation.v_axis_local,
        footprint_min_uv: relation.footprint_min_uv,
        footprint_max_uv: relation.footprint_max_uv,
        expected_gap_meters: relation.expected_gap_meters,
        band_tolerance_meters: MATING_BAND_METERS,
        label: Some(relation.label),
    }
}

/// Describes declarations that could no longer be used after delivery conditioning.
pub fn unmapped_message(count: usize) -> Option<String> {
    (count != 0).then(|| {
        format!(
            "Delivery conditioning could not map {count} mating declarations to the final scene"
        )
    })
}

/// Runs delivery passes and remaps mating endpoints and reference frames through the passes.
///
/// Returns the number of declarations dropped when their original placements no longer have
/// an unambiguous representation. Use the remaining declarations to refresh export metadata.
pub fn run_pipeline(
    pipeline: &Pipeline,
    scene: &mut Scene,
    context: &mut PassContext<'_>,
    relations: &mut Vec<ContactMatingExemption>,
) -> Result<usize, PostProcessError> {
    if relations.is_empty() {
        pipeline.run_with(scene, context)?;
        return Ok(0);
    }
    let capture = Capture::new(scene, relations, context)?;
    *context = std::mem::take(context).with_arena_remap(scene);
    pipeline.run_with(scene, context)?;
    let remap = context
        .arena_remap()
        .ok_or_else(|| PostProcessError::invalid("delivery arena remap was cleared"))?;
    capture.reconcile(scene, remap, relations, context)
}

struct Capture {
    space: SceneSpace,
    node_count: usize,
    mesh_count: usize,
    endpoints: BTreeMap<NodeId, Vec<MeshId>>,
}

impl Capture {
    fn new(
        scene: &Scene,
        relations: &[ContactMatingExemption],
        context: &PassContext<'_>,
    ) -> Result<Self, PostProcessError> {
        let mut endpoints = BTreeMap::new();
        let nodes = relations.iter().flat_map(|relation| {
            relation
                .target_leaf_nodes
                .iter()
                .chain(&relation.child_leaf_nodes)
        });
        for &node in nodes {
            context.check_cancelled()?;
            let Some(owner) = scene
                .node(node)
                .filter(|node| !node.mesh_instances.is_empty())
            else {
                continue;
            };
            if let Entry::Vacant(entry) = endpoints.entry(node) {
                let mut meshes = Vec::new();
                meshes.try_reserve_exact(owner.mesh_instances.len())?;
                for &id in &owner.mesh_instances {
                    context.check_cancelled()?;
                    let instance = scene.mesh_instance(id).ok_or_else(|| {
                        PostProcessError::invalid("invalid mating endpoint mesh instance")
                    })?;
                    meshes.push(instance.mesh);
                }
                entry.insert(meshes);
            }
        }
        Ok(Self {
            space: scene.space,
            node_count: scene.nodes.len(),
            mesh_count: scene.meshes.len(),
            endpoints,
        })
    }

    fn reconcile(
        &self,
        scene: &Scene,
        remap: &ArenaRemap,
        relations: &mut Vec<ContactMatingExemption>,
        context: &PassContext<'_>,
    ) -> Result<usize, PostProcessError> {
        let merged = self.merged_meshes(remap, context)?;
        let node = |id: NodeId| {
            if id.index() >= self.node_count {
                return None;
            }
            remap
                .node(id)
                .unwrap_or(Some(id))
                .filter(|&id| scene.node(id).is_some())
        };
        let mut endpoint_map = BTreeMap::new();
        for (&original, meshes) in &self.endpoints {
            context.check_cancelled()?;
            let Some(id) = node(original) else {
                continue;
            };
            let instances = &scene[id].mesh_instances;
            if meshes.len() == instances.len()
                && meshes.iter().zip(instances).all(|(&mesh, &instance)| {
                    remap.mesh(mesh).unwrap_or(Some(mesh)).is_some_and(|mesh| {
                        !merged.contains(&mesh)
                            && scene
                                .mesh_instance(instance)
                                .is_some_and(|row| row.mesh == mesh)
                    })
                })
            {
                endpoint_map.insert(original, id);
            }
        }
        let original_count = relations.len();
        let basis = BasisChange::new(self.space, scene.space);
        relations.retain_mut(|relation| {
            if context.check_cancelled().is_err() {
                return false;
            }
            let (Some(reference), Some(basis)) = (node(relation.reference_node), &basis) else {
                return false;
            };
            let endpoints = relation
                .target_leaf_nodes
                .iter_mut()
                .chain(&mut relation.child_leaf_nodes);
            for id in endpoints {
                let Some(&mapped) = endpoint_map.get(id) else {
                    return false;
                };
                *id = mapped;
            }
            relation.reference_node = reference;
            basis.apply(relation)
        });
        context.check_cancelled()?;
        Ok(original_count - relations.len())
    }

    fn merged_meshes(
        &self,
        remap: &ArenaRemap,
        context: &PassContext<'_>,
    ) -> Result<BTreeSet<MeshId>, PostProcessError> {
        let mut merged = BTreeSet::new();
        if remap.mesh(MeshId::new(0)).is_none() {
            return Ok(merged);
        }
        let mut seen = BTreeSet::new();
        for index in 0..self.mesh_count {
            context.check_cancelled()?;
            let id = MeshId::try_from(index)
                .map_err(|_| PostProcessError::invalid("mesh count exceeds arena ID range"))?;
            if let Some(Some(destination)) = remap.mesh(id)
                && !seen.insert(destination)
            {
                merged.insert(destination);
            }
        }
        Ok(merged)
    }
}

struct BasisChange {
    from: [Vec3; 3],
    to: [Vec3; 3],
    units: f64,
}

impl BasisChange {
    fn new(source: SceneSpace, target: SceneSpace) -> Option<Self> {
        let (source_up, source_front) = resolve_axes(source, target)?;
        let (target_up, target_front) = resolve_axes(target, source)?;
        let frame = |up: Axis, front: Axis, handedness| {
            let (up, front) = (up.as_vec3(), front.as_vec3());
            let side = if handedness == Some(Handedness::LeftHanded) {
                front.cross(up)
            } else {
                up.cross(front)
            };
            [side, up, front]
        };
        let units = source
            .unit_scale_to_meters
            .zip(target.unit_scale_to_meters)
            .map_or(1.0, |(source, target)| source / target);
        (units.is_finite() && units > 0.0).then(|| Self {
            from: frame(
                source_up,
                source_front,
                source.handedness.or(target.handedness),
            ),
            to: frame(
                target_up,
                target_front,
                target.handedness.or(source.handedness),
            ),
            units,
        })
    }

    fn direction(&self, value: [f64; 3]) -> [f64; 3] {
        let dot = |axis: Vec3| {
            axis.to_array()
                .map(f64::from)
                .into_iter()
                .zip(value)
                .map(|(component, value)| component * value)
                .sum::<f64>()
        };
        let coordinates = self.from.map(dot);
        std::array::from_fn(|index| {
            self.to
                .into_iter()
                .zip(coordinates)
                .map(|(axis, coordinate)| f64::from(axis.to_array()[index]) * coordinate)
                .sum()
        })
    }

    fn apply(&self, relation: &mut ContactMatingExemption) -> bool {
        relation.plane_point_local = self
            .direction(relation.plane_point_local)
            .map(|value| value * self.units);
        relation.plane_normal_local = self.direction(relation.plane_normal_local);
        relation.u_axis_local = self.direction(relation.u_axis_local);
        relation.v_axis_local = self.direction(relation.v_axis_local);
        relation.footprint_min_uv = relation.footprint_min_uv.map(|value| value * self.units);
        relation.footprint_max_uv = relation.footprint_max_uv.map(|value| value * self.units);
        // The expected gap and band use world meters regardless of the local unit scale.
        relation
            .plane_point_local
            .into_iter()
            .chain(relation.plane_normal_local)
            .chain(relation.u_axis_local)
            .chain(relation.v_axis_local)
            .chain(relation.footprint_min_uv)
            .chain(relation.footprint_max_uv)
            .all(f64::is_finite)
    }
}

// Match ConvertSpace's inheritance rules for up and front axes.
fn resolve_axes(space: SceneSpace, other: SceneSpace) -> Option<(Axis, Axis)> {
    use Axis::{NegX, NegY, NegZ, PosX, PosY, PosZ};

    let opposite = |axis| match axis {
        PosX => NegX,
        NegX => PosX,
        PosY => NegY,
        NegY => PosY,
        PosZ => NegZ,
        NegZ => PosZ,
    };
    let perpendicular =
        |preferred: Option<Axis>, fallback: [Axis; 3], fixed: Axis, other: Option<Axis>| {
            preferred.into_iter().chain(fallback).find(|&axis| {
                axis.is_orthogonal_to(fixed)
                    && other.is_none_or(|other| axis.is_orthogonal_to(other))
            })
        };
    let up = space.up_axis.or(other.up_axis);
    let front = space.front_axis.or(other.front_axis);
    match (up, front) {
        (Some(up), Some(front)) if up.is_orthogonal_to(front) => Some((up, front)),
        (Some(_), Some(_)) if space.up_axis.is_some() && space.front_axis.is_some() => None,
        (Some(up), Some(front)) if space.up_axis.is_some() => {
            let preferred = other
                .up_axis
                .map(|axis| if up == front { opposite(axis) } else { axis });
            Some((up, perpendicular(preferred, [PosZ, PosY, PosX], up, None)?))
        }
        (Some(up), Some(front)) => {
            let preferred = other
                .front_axis
                .map(|axis| if up == front { opposite(axis) } else { axis });
            Some((
                perpendicular(preferred, [PosY, PosZ, PosX], front, None)?,
                front,
            ))
        }
        (Some(up), None) => Some((
            up,
            perpendicular(None, [PosZ, PosY, PosX], up, other.up_axis)?,
        )),
        (None, Some(front)) => Some((
            perpendicular(None, [PosY, PosZ, PosX], front, other.front_axis)?,
            front,
        )),
        (None, None) => Some((PosY, PosZ)),
    }
}
