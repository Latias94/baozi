use std::collections::BTreeMap;

use baozi_core::{CancellationToken, MetadataMap, MetadataValue, NodeId, Scene, SceneSpace};
use baozi_eval::{ContactMatingExemption, EvalError};

use super::{BasisChange, MATING_BAND_METERS};

const KEY: &str = "baozi_mating_relations_v1";

/// Returns whether a scene carries mating metadata at the root or in document extras.
pub fn has_metadata(scene: &Scene) -> bool {
    sources(scene).into_iter().any(|source| source.is_some())
}

/// Reads mating declarations and returns the number of unusable records.
///
/// For imported glTF, resolves document extras through the source node indices because scene
/// selection can compact the node arena. Top-level Baozi metadata uses the current arena IDs.
pub fn read_metadata(
    scene: &Scene,
    imported_gltf: bool,
    cancellation: &CancellationToken,
) -> Result<(Vec<ContactMatingExemption>, usize), EvalError> {
    check_cancelled(cancellation)?;
    let [authored, extras] = sources(scene);
    let mut source_nodes = BTreeMap::new();
    if imported_gltf && extras.is_some() {
        for (id, node) in scene.nodes_iter() {
            check_cancelled(cancellation)?;
            if let Some(source) = node.source_index {
                source_nodes.insert(NodeId::new(source), id);
            }
        }
    }
    let mut relations = Vec::new();
    let mut invalid = 0;
    for (metadata, source_indices) in [(authored, false), (extras, imported_gltf)] {
        let Some(metadata) = metadata else {
            continue;
        };
        let MetadataValue::Array(rows) = metadata else {
            invalid += 1;
            continue;
        };
        let resolve = |id| {
            if source_indices {
                source_nodes.get(&id).copied()
            } else {
                scene.node(id).map(|_| id)
            }
        };
        for row in rows {
            check_cancelled(cancellation)?;
            if let Some(relation) = read_relation(row, resolve, cancellation)? {
                relations.try_reserve(1)?;
                relations.push(relation);
            } else {
                invalid += 1;
            }
        }
    }
    Ok((relations, invalid))
}

/// Stores current mating declarations in the scene's metadata using arena node IDs.
///
/// Replaces any previous declarations in root metadata and document extras while preserving
/// neighboring metadata. An empty list removes the mating declarations.
pub fn update_metadata(scene: &mut Scene, relations: &[ContactMatingExemption]) {
    use MetadataValue::{Array, Float, Map, String, Uint};

    fn values<const N: usize>(data: [f64; N]) -> MetadataValue {
        Array(data.into_iter().map(Float).collect())
    }

    fn nodes(data: &[NodeId]) -> MetadataValue {
        Array(data.iter().map(|id| Uint(u64::from(id.0))).collect())
    }

    scene.metadata.remove(KEY);
    if let Some(Map(extras)) = scene.metadata.get_mut("extras") {
        extras.remove(KEY);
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
    scene.metadata.insert(KEY.into(), Array(rows));
}

/// Projects mating metadata into the coordinate convention a writer will use for geometry.
///
/// The writer must preserve the existing node IDs and perform the corresponding geometry
/// conversion. Returns the number of records whose frames could not be converted.
pub fn convert_metadata_space(
    scene: &mut Scene,
    destination: SceneSpace,
    cancellation: &CancellationToken,
) -> Result<usize, EvalError> {
    if scene.space == destination || !has_metadata(scene) {
        return Ok(0);
    }
    let (mut relations, invalid) = read_metadata(scene, false, cancellation)?;
    let count = relations.len();
    let basis = BasisChange::new(scene.space, destination);
    relations.retain_mut(|relation| {
        !cancellation.is_cancelled() && basis.as_ref().is_some_and(|basis| basis.apply(relation))
    });
    check_cancelled(cancellation)?;
    let invalid = invalid + count - relations.len();
    update_metadata(scene, &relations);
    Ok(invalid)
}

fn sources(scene: &Scene) -> [Option<&MetadataValue>; 2] {
    let extras = match scene.metadata.get("extras") {
        Some(MetadataValue::Map(extras)) => extras.get(KEY),
        _ => None,
    };
    [scene.metadata.get(KEY), extras]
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
        let Some(MetadataValue::Array(values)) = row
            .get(key)
            .filter(|value| matches!(value, MetadataValue::Array(values) if !values.is_empty()))
        else {
            return Ok(None);
        };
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

fn check_cancelled(cancellation: &CancellationToken) -> Result<(), EvalError> {
    if cancellation.is_cancelled() {
        return Err(EvalError::Cancelled);
    }
    Ok(())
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
    result.into_iter().all(f64::is_finite).then_some(result)
}
