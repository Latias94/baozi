//! Track mating frames and body identity through delivery conditioning.

use std::collections::{BTreeMap, BTreeSet};

use baozi::eval::{ContactMatingExemption, EvalError};
use baozi::model::MatingRelation;
use baozi::postprocess::ArenaRemap;
use baozi::scene::{Handedness, MeshId, MetadataValue, NodeId, Vec3};
use baozi::{CancellationToken, Scene, SceneSpace};

const METADATA_KEY: &str = "baozi_mating_relations_v1";
const MATING_BAND_METERS: f64 = 0.0002;
pub(super) const UNMAPPED_CODE: &str = "contact.mating_unmapped";

pub(super) fn exemption(relation: MatingRelation) -> ContactMatingExemption {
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

pub(super) struct Capture {
    space: SceneSpace,
    mesh_count: usize,
    endpoints: BTreeMap<NodeId, Vec<MeshId>>,
}

impl Capture {
    pub(super) fn new(
        scene: &Scene,
        relations: &[MatingRelation],
        cancellation: &CancellationToken,
    ) -> Result<Self, EvalError> {
        let mut endpoints = BTreeMap::new();
        for &node in relations.iter().flat_map(|relation| {
            relation
                .target_leaf_nodes
                .iter()
                .chain(&relation.child_leaf_nodes)
        }) {
            check_cancelled(cancellation)?;
            endpoints.entry(node).or_insert_with(|| {
                scene[node]
                    .mesh_instances
                    .iter()
                    .map(|&id| scene[id].mesh)
                    .collect()
            });
        }
        Ok(Self {
            space: scene.space,
            mesh_count: scene.meshes.len(),
            endpoints,
        })
    }

    pub(super) fn reconcile(
        &self,
        scene: &Scene,
        remap: &ArenaRemap,
        relations: &mut Vec<MatingRelation>,
        cancellation: &CancellationToken,
    ) -> Result<usize, EvalError> {
        let merged = self.merged_meshes(scene, remap, cancellation)?;
        let node = |id| {
            remap
                .node(id)
                .unwrap_or(Some(id))
                .filter(|&id| scene.node(id).is_some())
        };
        let mut endpoint_map = BTreeMap::new();
        for (&original, meshes) in &self.endpoints {
            check_cancelled(cancellation)?;
            let survivor = node(original).filter(|&id| {
                let instances = &scene[id].mesh_instances;
                meshes.len() == instances.len()
                    && meshes.iter().zip(instances).all(|(&mesh, &instance)| {
                        remap.mesh(mesh).unwrap_or(Some(mesh)).is_some_and(|mesh| {
                            !merged.contains(&mesh) && scene[instance].mesh == mesh
                        })
                    })
            });
            endpoint_map.insert(original, survivor);
        }
        let original_count = relations.len();
        let basis = BasisChange::new(self.space, scene.space).ok_or(EvalError::InvalidData(
            "mating patch requires known delivery axes and units",
        ))?;
        let endpoints = |nodes: &mut [NodeId]| {
            for id in nodes {
                let Some(next) = endpoint_map[id] else {
                    return false;
                };
                *id = next;
            }
            true
        };
        relations.retain_mut(|relation| {
            if cancellation.is_cancelled() {
                return false;
            }
            let Some(reference) = node(relation.reference_node) else {
                return false;
            };
            if !endpoints(&mut relation.target_leaf_nodes)
                || !endpoints(&mut relation.child_leaf_nodes)
            {
                return false;
            }
            relation.reference_node = reference;
            basis.apply(relation);
            true
        });
        check_cancelled(cancellation)?;
        Ok(original_count - relations.len())
    }

    fn merged_meshes(
        &self,
        scene: &Scene,
        remap: &ArenaRemap,
        cancellation: &CancellationToken,
    ) -> Result<BTreeSet<MeshId>, EvalError> {
        let mut merged = BTreeSet::new();
        if self.mesh_count != scene.meshes.len() {
            let mut seen = BTreeSet::new();
            for index in 0..self.mesh_count {
                check_cancelled(cancellation)?;
                let id = MeshId::try_from(index)
                    .map_err(|_| EvalError::InvalidData("mesh count exceeds arena ID range"))?;
                if let Some(Some(destination)) = remap.mesh(id)
                    && !seen.insert(destination)
                {
                    merged.insert(destination);
                }
            }
        }
        Ok(merged)
    }
}

fn check_cancelled(cancellation: &CancellationToken) -> Result<(), EvalError> {
    if cancellation.is_cancelled() {
        return Err(EvalError::Cancelled);
    }
    Ok(())
}

struct BasisChange {
    from: [Vec3; 3],
    to: [Vec3; 3],
    units: f64,
}

impl BasisChange {
    fn new(source: SceneSpace, target: SceneSpace) -> Option<Self> {
        let frame = |space: SceneSpace| {
            let up = space.up_axis?.as_vec3();
            let front = space.front_axis?.as_vec3();
            let side = match space.handedness? {
                Handedness::RightHanded => up.cross(front),
                Handedness::LeftHanded => front.cross(up),
            };
            Some([side, up, front])
        };
        Some(Self {
            from: frame(source)?,
            to: frame(target)?,
            units: source.unit_scale_to_meters? / target.unit_scale_to_meters?,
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

    fn apply(&self, relation: &mut MatingRelation) {
        relation.plane_point_local = self
            .direction(relation.plane_point_local)
            .map(|value| value * self.units);
        relation.plane_normal_local = self.direction(relation.plane_normal_local);
        relation.u_axis_local = self.direction(relation.u_axis_local);
        relation.v_axis_local = self.direction(relation.v_axis_local);
        relation.footprint_min_uv = relation.footprint_min_uv.map(|value| value * self.units);
        relation.footprint_max_uv = relation.footprint_max_uv.map(|value| value * self.units);
        // The evaluator compares the expected gap in world meters, not in converted local units.
    }
}

pub(super) fn update_metadata(scene: &mut Scene, relations: &[MatingRelation]) {
    use MetadataValue::{Array, Float, Map, String, Uint};
    fn values<const N: usize>(data: [f64; N]) -> MetadataValue {
        Array(data.into_iter().map(Float).collect())
    }
    fn nodes(data: &[NodeId]) -> MetadataValue {
        Array(data.iter().map(|id| Uint(u64::from(id.0))).collect())
    }
    scene.metadata.remove(METADATA_KEY);
    let rows = relations
        .iter()
        .map(|relation| {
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
        })
        .collect();
    scene.metadata.insert(METADATA_KEY.into(), Array(rows));
}
