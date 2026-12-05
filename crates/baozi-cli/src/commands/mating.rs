//! Track mating frames and body identity through delivery conditioning.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;

use baozi::eval::{ContactMatingExemption, EvalError};
use baozi::model::MatingRelation;
use baozi::postprocess::ArenaRemap;
use baozi::scene::{Handedness, MeshId, MetadataMap, MetadataValue, NodeId, Vec3};
use baozi::{CancellationToken, PassContext, Pipeline, Scene, SceneSpace};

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

pub(super) fn unmapped_message(count: usize) -> Option<String> {
    (count > 0).then(|| {
        format!(
            "Delivery conditioning could not map {count} mating declarations to the final scene"
        )
    })
}

pub(super) fn run_pipeline(
    pipeline: &Pipeline,
    scene: &mut Scene,
    context: &mut PassContext<'_>,
    relations: &mut Vec<ContactMatingExemption>,
    cancellation: &CancellationToken,
) -> Result<usize, Box<dyn Error>> {
    if relations.is_empty() {
        pipeline.run_with(scene, context)?;
        return Ok(0);
    }
    let capture = Capture::new(scene, relations, cancellation)?;
    *context = std::mem::take(context).with_arena_remap(scene);
    pipeline.run_with(scene, context)?;
    Ok(capture.reconcile(
        scene,
        context
            .arena_remap()
            .expect("delivery arena remap was captured"),
        relations,
        cancellation,
    )?)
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
            if let Some(owner) = scene
                .node(node)
                .filter(|owner| !owner.mesh_instances.is_empty())
            {
                endpoints.entry(node).or_insert_with(|| {
                    owner
                        .mesh_instances
                        .iter()
                        .map(|&id| scene[id].mesh)
                        .collect()
                });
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
        cancellation: &CancellationToken,
    ) -> Result<usize, EvalError> {
        let merged = self.merged_meshes(remap, cancellation)?;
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
        let basis = BasisChange::new(self.space, scene.space);
        let endpoints = |nodes: &mut [NodeId]| {
            for id in nodes {
                let Some(next) = endpoint_map.get(id).copied().flatten() else {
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
            let (Some(reference), Some(basis)) = (node(relation.reference_node), &basis) else {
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
        remap: &ArenaRemap,
        cancellation: &CancellationToken,
    ) -> Result<BTreeSet<MeshId>, EvalError> {
        let mut merged = BTreeSet::new();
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

    fn apply(&self, relation: &mut ContactMatingExemption) {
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

/// Read authored model metadata and the same records imported from glTF document extras.
pub(super) fn read_metadata(
    scene: &Scene,
    imported_gltf: bool,
    cancellation: &CancellationToken,
) -> Result<(Vec<ContactMatingExemption>, usize), EvalError> {
    let extras = match scene.metadata.get("extras") {
        Some(MetadataValue::Map(extras)) => extras.get(METADATA_KEY),
        _ => None,
    };
    let metadata = [scene.metadata.get(METADATA_KEY), extras];
    if metadata.iter().all(Option::is_none) {
        return Ok((Vec::new(), 0));
    }
    // A glTF scene selection can compact the arena during import, before delivery
    // conditioning starts. Document extras use the original glTF node indices.
    let mut source_nodes = BTreeMap::new();
    if imported_gltf {
        for (id, node) in scene.nodes_iter() {
            check_cancelled(cancellation)?;
            if let Some(source) = node.source_index {
                source_nodes.insert(NodeId::new(source), id);
            }
        }
    }
    let resolve_node = |id| {
        if imported_gltf {
            source_nodes.get(&id).copied()
        } else {
            scene.node(id).map(|_| id)
        }
    };
    let mut relations = Vec::new();
    let mut invalid = 0;
    for metadata in metadata.into_iter().flatten() {
        check_cancelled(cancellation)?;
        let MetadataValue::Array(rows) = metadata else {
            invalid += 1;
            continue;
        };
        for row in rows {
            check_cancelled(cancellation)?;
            if let Some(relation) = read_relation(row, resolve_node, cancellation)? {
                relations.try_reserve(1)?;
                relations.push(relation);
            } else {
                invalid += 1;
            }
        }
    }
    Ok((relations, invalid))
}

fn read_relation(
    value: &MetadataValue,
    resolve_node: impl Fn(NodeId) -> Option<NodeId>,
    cancellation: &CancellationToken,
) -> Result<Option<ContactMatingExemption>, EvalError> {
    let MetadataValue::Map(row) = value else {
        return Ok(None);
    };
    let Some(mut relation) = read_frame(row) else {
        return Ok(None);
    };
    let Some(reference) = resolve_node(relation.reference_node) else {
        return Ok(None);
    };
    relation.reference_node = reference;
    for (key, nodes) in [
        ("target_leaf_nodes", &mut relation.target_leaf_nodes),
        ("child_leaf_nodes", &mut relation.child_leaf_nodes),
    ] {
        let Some(MetadataValue::Array(values)) = row.get(key) else {
            return Ok(None);
        };
        if values.is_empty() {
            return Ok(None);
        }
        nodes.try_reserve_exact(values.len())?;
        for value in values {
            check_cancelled(cancellation)?;
            let Some(id) = node_id(value).and_then(&resolve_node) else {
                return Ok(None);
            };
            nodes.push(id);
        }
    }
    Ok(Some(relation))
}

fn read_frame(row: &MetadataMap) -> Option<ContactMatingExemption> {
    let band = match row.get("band_tolerance_meters") {
        Some(value) => number(value)?,
        None => MATING_BAND_METERS,
    };
    Some(ContactMatingExemption {
        target_leaf_nodes: Vec::new(),
        child_leaf_nodes: Vec::new(),
        reference_node: node_id(row.get("reference_node")?)?,
        plane_point_local: coordinates(row.get("plane_point_local")?)?,
        plane_normal_local: coordinates(row.get("plane_normal_local")?)?,
        u_axis_local: coordinates(row.get("u_axis_local")?)?,
        v_axis_local: coordinates(row.get("v_axis_local")?)?,
        footprint_min_uv: coordinates(row.get("footprint_min_uv")?)?,
        footprint_max_uv: coordinates(row.get("footprint_max_uv")?)?,
        expected_gap_meters: number(row.get("expected_gap_meters")?)?,
        band_tolerance_meters: band,
        label: match row.get("label") {
            Some(MetadataValue::String(label)) => Some(label.clone()),
            _ => None,
        },
    })
}

fn number(value: &MetadataValue) -> Option<f64> {
    let number = match value {
        MetadataValue::Float(value) => *value,
        MetadataValue::Int(value) => *value as f64,
        MetadataValue::Uint(value) => *value as f64,
        _ => return None,
    };
    number.is_finite().then_some(number)
}

fn node_id(value: &MetadataValue) -> Option<NodeId> {
    let id = match value {
        MetadataValue::Int(value) => u32::try_from(*value).ok()?,
        MetadataValue::Uint(value) => u32::try_from(*value).ok()?,
        _ => return None,
    };
    Some(NodeId::new(id))
}

fn coordinates<const N: usize>(value: &MetadataValue) -> Option<[f64; N]> {
    let mut result = [0.0; N];
    match value {
        MetadataValue::Array(values) if values.len() == N => {
            for (out, value) in result.iter_mut().zip(values) {
                *out = number(value)?;
            }
        }
        MetadataValue::Vec2(values) if N == 2 => {
            for (out, &value) in result.iter_mut().zip(values) {
                *out = f64::from(value);
            }
        }
        MetadataValue::Vec3(values) if N == 3 => {
            for (out, &value) in result.iter_mut().zip(values) {
                *out = f64::from(value);
            }
        }
        _ => return None,
    }
    result
        .iter()
        .all(|value| value.is_finite())
        .then_some(result)
}

pub(super) fn update_metadata(scene: &mut Scene, relations: &[ContactMatingExemption]) {
    use MetadataValue::{Array, Float, Map, String, Uint};
    fn values<const N: usize>(data: [f64; N]) -> MetadataValue {
        Array(data.into_iter().map(Float).collect())
    }
    fn nodes(data: &[NodeId]) -> MetadataValue {
        Array(data.iter().map(|id| Uint(u64::from(id.0))).collect())
    }
    scene.metadata.remove(METADATA_KEY);
    if let Some(Map(extras)) = scene.metadata.get_mut("extras") {
        extras.remove(METADATA_KEY);
    }
    if relations.is_empty() {
        return;
    }
    let rows = relations
        .iter()
        .map(|relation| {
            let mut row = BTreeMap::from([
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
            ]);
            if let Some(label) = &relation.label {
                row.insert("label".into(), String(label.clone()));
            }
            if relation.band_tolerance_meters != MATING_BAND_METERS {
                row.insert(
                    "band_tolerance_meters".into(),
                    Float(relation.band_tolerance_meters),
                );
            }
            Map(row)
        })
        .collect();
    scene.metadata.insert(METADATA_KEY.into(), Array(rows));
}
