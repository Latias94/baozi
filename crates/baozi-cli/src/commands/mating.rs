//! Track mating frames and body identity through delivery conditioning.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::sync::{Arc, Mutex};

use baozi::eval::{ContactMatingExemption, EvalError};
use baozi::model::MatingRelation;
use baozi::postprocess::{ArenaRemap, PostProcessError, PostProcessPass, ProjectMultiviewPass};
use baozi::scene::{Axis, Handedness, MeshId, MetadataMap, MetadataValue, NodeId, Vec3};
use baozi::{CancellationToken, PassContext, Pipeline, Scene, SceneSpace};

const METADATA_KEY: &str = "baozi_mating_relations_v1";
const POLYGONS: &str = "footprint_polygons_uv";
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

pub(super) struct DeliveryRelation {
    frame: ContactMatingExemption,
    polygons: Option<Vec<Vec<[f64; 2]>>>,
}

#[derive(Default)]
pub(super) struct ProjectionTrace(Mutex<Option<ProjectionChanges>>);

struct ProjectionChanges {
    attachments: BTreeMap<NodeId, Vec<MeshId>>,
    split_nodes: BTreeMap<NodeId, Vec<NodeId>>,
}

pub(super) struct TrackedProjection {
    pass: ProjectMultiviewPass,
    trace: Option<Arc<ProjectionTrace>>,
}

impl TrackedProjection {
    pub(super) fn new(pass: ProjectMultiviewPass, trace: Option<Arc<ProjectionTrace>>) -> Self {
        Self { pass, trace }
    }
}

impl PostProcessPass for TrackedProjection {
    fn name(&self) -> &'static str {
        self.pass.name()
    }

    fn validate(&self, scene: &Scene) -> Result<(), PostProcessError> {
        self.pass.validate(scene)
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let Some(trace) = &self.trace else {
            return self.pass.run(scene, context);
        };
        let old_nodes = scene.nodes.len();
        let mut attachments = BTreeMap::new();
        for (id, node) in scene.nodes_iter() {
            context.check_cancelled()?;
            if !node.mesh_instances.is_empty() {
                let mut meshes = Vec::new();
                meshes.try_reserve_exact(node.mesh_instances.len())?;
                for &instance in &node.mesh_instances {
                    context.check_cancelled()?;
                    meshes.push(scene[instance].mesh);
                }
                attachments.insert(id, meshes);
            }
        }
        self.pass.run(scene, context)?;
        let mut split_nodes = BTreeMap::<_, Vec<_>>::new();
        // Projection keeps the original node and appends placement children directly below it.
        // These IDs are final because this pass runs after geometry and hierarchy conditioning.
        for (id, node) in scene.nodes_iter().skip(old_nodes) {
            context.check_cancelled()?;
            if let Some(parent) = node.parent
                && !node.mesh_instances.is_empty()
            {
                let children = split_nodes.entry(parent).or_default();
                children.try_reserve(1)?;
                children.push(id);
            }
        }
        *trace.0.lock().expect("mating projection provenance lock") = Some(ProjectionChanges {
            attachments,
            split_nodes,
        });
        Ok(())
    }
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
    let capture = Capture::new(scene, relations.iter(), cancellation)?;
    *context = std::mem::take(context).with_arena_remap(scene);
    pipeline.run_with(scene, context)?;
    Ok(capture.reconcile(
        scene,
        context
            .arena_remap()
            .expect("delivery arena remap was captured"),
        relations,
        |frame| (frame, None),
        None,
        cancellation,
    )?)
}

pub(super) fn run_conversion(
    pipeline: &Pipeline,
    scene: &mut Scene,
    context: &mut PassContext<'_>,
    relations: &mut Vec<DeliveryRelation>,
    trace: Option<&ProjectionTrace>,
    cancellation: &CancellationToken,
) -> Result<usize, Box<dyn Error>> {
    if relations.is_empty() {
        pipeline.run_with(scene, context)?;
        return Ok(0);
    }
    let capture = Capture::new(
        scene,
        relations.iter().map(|relation| &relation.frame),
        cancellation,
    )?;
    *context = std::mem::take(context).with_arena_remap(scene);
    pipeline.run_with(scene, context)?;
    let changes = trace.and_then(|trace| {
        trace
            .0
            .lock()
            .expect("mating projection provenance lock")
            .take()
    });
    Ok(capture.reconcile(
        scene,
        context
            .arena_remap()
            .expect("delivery arena remap was captured"),
        relations,
        |relation| (&mut relation.frame, relation.polygons.as_deref_mut()),
        changes.as_ref(),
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
    fn new<'a>(
        scene: &Scene,
        relations: impl Iterator<Item = &'a ContactMatingExemption>,
        cancellation: &CancellationToken,
    ) -> Result<Self, EvalError> {
        let mut endpoints = BTreeMap::new();
        for &node in relations.flat_map(|relation| {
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

    fn reconcile<T>(
        &self,
        scene: &Scene,
        remap: &ArenaRemap,
        relations: &mut Vec<T>,
        parts: impl Fn(&mut T) -> (&mut ContactMatingExemption, Option<&mut [Vec<[f64; 2]>]>),
        projection: Option<&ProjectionChanges>,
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
            let Some(id) = node(original) else { continue };
            let mut current = scene[id]
                .mesh_instances
                .iter()
                .map(|&instance| scene[instance].mesh);
            let before = projection.and_then(|projection| projection.attachments.get(&id));
            let matches = |old, new| {
                remap
                    .mesh(old)
                    .unwrap_or(Some(old))
                    .is_some_and(|mesh| !merged.contains(&mesh) && mesh == new)
            };
            let limit = before.map_or_else(|| current.len(), Vec::len);
            if meshes.len() != limit
                || !meshes.iter().copied().enumerate().all(|(index, old)| {
                    let next = before.map_or_else(|| current.next(), |before| Some(before[index]));
                    next.is_some_and(|new| matches(old, new))
                })
            {
                continue;
            }
            let mut leaves = Vec::new();
            if !scene[id].mesh_instances.is_empty() {
                leaves.push(id);
            }
            if let Some(children) =
                projection.and_then(|projection| projection.split_nodes.get(&id))
            {
                leaves.try_reserve(children.len())?;
                leaves.extend_from_slice(children);
            }
            if !leaves.is_empty() {
                endpoint_map.insert(original, leaves);
            }
        }
        let original_count = relations.len();
        let unchanged_frame = self.space.up_axis == scene.space.up_axis
            && self.space.front_axis == scene.space.front_axis
            && self.space.handedness == scene.space.handedness
            && self.space.unit_scale_to_meters == scene.space.unit_scale_to_meters;
        let basis = if unchanged_frame {
            Some(BasisChange::identity())
        } else {
            BasisChange::new(self.space, scene.space)
        };
        let endpoints = |nodes: &mut Vec<NodeId>| -> Result<bool, EvalError> {
            let mut output = Vec::new();
            for node in nodes.iter() {
                check_cancelled(cancellation)?;
                let Some(next) = endpoint_map.get(node) else {
                    return Ok(false);
                };
                output.try_reserve(next.len())?;
                output.extend_from_slice(next);
            }
            *nodes = output;
            Ok(true)
        };
        let mut result = Ok(());
        relations.retain_mut(|record| {
            if result.is_err() {
                return false;
            }
            let (relation, polygons) = parts(record);
            let (Some(reference), Some(basis)) = (node(relation.reference_node), &basis) else {
                return false;
            };
            match endpoints(&mut relation.target_leaf_nodes).and_then(|valid| {
                if valid {
                    endpoints(&mut relation.child_leaf_nodes)
                } else {
                    Ok(false)
                }
            }) {
                Ok(true) => {}
                Ok(false) => return false,
                Err(error) => {
                    result = Err(error);
                    return false;
                }
            }
            relation.reference_node = reference;
            basis.apply(relation);
            if let Some(polygons) = polygons {
                for point in polygons.iter_mut().flatten() {
                    if let Err(error) = check_cancelled(cancellation) {
                        result = Err(error);
                        return false;
                    }
                    *point = point.map(|value| value * basis.units);
                }
            }
            true
        });
        result?;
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
    fn identity() -> Self {
        let axes = [Axis::PosX, Axis::PosY, Axis::PosZ].map(Axis::as_vec3);
        Self {
            from: axes,
            to: axes,
            units: 1.0,
        }
    }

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

pub(super) fn has_metadata(scene: &Scene) -> bool {
    scene.metadata.contains_key(METADATA_KEY)
        || matches!(scene.metadata.get("extras"), Some(MetadataValue::Map(extras)) if extras.contains_key(METADATA_KEY))
}

/// Read authored model metadata and the same records imported from glTF document extras.
pub(super) fn read_metadata(
    scene: &Scene,
    imported_gltf: bool,
    cancellation: &CancellationToken,
) -> Result<(Vec<DeliveryRelation>, usize), EvalError> {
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
) -> Result<Option<DeliveryRelation>, EvalError> {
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
    let polygons = match row.get(POLYGONS) {
        None => None,
        Some(MetadataValue::Array(values)) => {
            let mut polygons = Vec::new();
            polygons.try_reserve_exact(values.len())?;
            for value in values {
                check_cancelled(cancellation)?;
                let MetadataValue::Array(points) = value else {
                    return Ok(None);
                };
                let mut polygon = Vec::new();
                polygon.try_reserve_exact(points.len())?;
                for point in points {
                    check_cancelled(cancellation)?;
                    let Some(uv) = coordinates(point) else {
                        return Ok(None);
                    };
                    polygon.push(uv);
                }
                polygons.push(polygon);
            }
            Some(polygons)
        }
        Some(_) => return Ok(None),
    };
    Ok(Some(DeliveryRelation {
        frame: relation,
        polygons,
    }))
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
    write_metadata(scene, relations.iter().map(|frame| (frame, None)));
}

pub(super) fn write_conversion_metadata(scene: &mut Scene, relations: &[DeliveryRelation]) {
    write_metadata(
        scene,
        relations
            .iter()
            .map(|relation| (&relation.frame, relation.polygons.as_deref())),
    );
}

fn write_metadata<'a>(
    scene: &mut Scene,
    relations: impl ExactSizeIterator<Item = (&'a ContactMatingExemption, Option<&'a [Vec<[f64; 2]>]>)>,
) {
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
    if relations.len() == 0 {
        return;
    }
    let rows = relations
        .map(|(relation, polygons)| {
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
            if let Some(polygons) = polygons {
                row.insert(
                    POLYGONS.into(),
                    Array(
                        polygons
                            .iter()
                            .map(|polygon| Array(polygon.iter().copied().map(values).collect()))
                            .collect(),
                    ),
                );
            }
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
