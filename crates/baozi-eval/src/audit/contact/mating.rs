use std::borrow::Cow;

use baozi_core::{MetadataMap, MetadataValue, NodeId, Scene};

use crate::WidePose;

use super::ContactAuditConfig;
use super::control::{Work, WorkResult};
use super::distance::Witness;
use super::math::{Point, add_scaled, cross, dot, norm, normalize, scale, sub};
use super::report::{ContactBody, ContactClassification, ContactDiagnostics};

const KEY: &str = "baozi_mating_relations_v1";
const DEFAULT_METADATA_BAND_M: f64 = 0.0002;

/// An optional, bounded leaf-to-leaf mating declaration.
///
/// Positions, tangent axes, and footprint coordinates are in the reference node's local frame.
/// The expected normal gap and the allowed band are always in world meters.
#[derive(Debug, Clone, PartialEq)]
pub struct ContactMatingExemption {
    /// Exact leaf nodes allowed on the target side.
    pub target_leaf_nodes: Vec<NodeId>,
    /// Exact leaf nodes allowed on the child side.
    pub child_leaf_nodes: Vec<NodeId>,
    /// Node defining the sampled mating frame.
    pub reference_node: NodeId,
    /// Point on the target mating surface in the reference frame.
    pub plane_point_local: [f64; 3],
    /// Normal pointing from the target toward the child.
    pub plane_normal_local: [f64; 3],
    /// Tangent direction for the first footprint coordinate.
    pub u_axis_local: [f64; 3],
    /// Tangent direction for the second footprint coordinate.
    pub v_axis_local: [f64; 3],
    /// Lower UV limits of the mating footprint.
    pub footprint_min_uv: [f64; 2],
    /// Upper UV limits of the mating footprint.
    pub footprint_max_uv: [f64; 2],
    /// Authored normal gap in meters. A negative declaration can never exempt a pair.
    pub expected_gap_meters: f64,
    /// Tolerance for both the plane band and footprint border, in world meters.
    pub band_tolerance_meters: f64,
    /// Optional caller label.
    pub label: Option<String>,
}

struct LocalFrame {
    node: NodeId,
    point: Point,
    normal: Point,
    u: Point,
    v: Point,
    min: [f64; 2],
    max: [f64; 2],
    gap: f64,
    band: f64,
}

impl From<&ContactMatingExemption> for LocalFrame {
    fn from(value: &ContactMatingExemption) -> Self {
        Self {
            node: value.reference_node,
            point: value.plane_point_local,
            normal: value.plane_normal_local,
            u: value.u_axis_local,
            v: value.v_axis_local,
            min: value.footprint_min_uv,
            max: value.footprint_max_uv,
            gap: value.expected_gap_meters,
            band: value.band_tolerance_meters,
        }
    }
}

struct WorldFrame {
    point: Point,
    normal: Point,
    duals: [Point; 2],
    min: [f64; 2],
    max: [f64; 2],
    gap: f64,
    band: f64,
}

impl LocalFrame {
    fn to_world(&self, wide: &WidePose<'_>, units: f64) -> Option<WorldFrame> {
        if !self.gap.is_finite()
            || !self.band.is_finite()
            || self.band < 0.0
            || !self.min.into_iter().chain(self.max).all(f64::is_finite)
            || (0..2).any(|axis| self.min[axis] > self.max[axis])
        {
            return None;
        }
        if ![self.point, self.normal, self.u, self.v]
            .into_iter()
            .flatten()
            .all(f64::is_finite)
        {
            return None;
        }
        let local_normal = normalize(self.normal)?;
        let local_u = normalize(self.u)?;
        let local_v = normalize(self.v)?;
        if dot(local_normal, local_u)
            .abs()
            .max(dot(local_normal, local_v).abs())
            > 1e-6
        {
            return None;
        }
        let [xx, yy, zz, translation] =
            wide.world_columns(self.node)?.map(|[x, y, z, _]| [x, y, z]);
        let columns = [xx, yy, zz];
        let lengths = columns.map(norm);
        let [Some(x), Some(y), Some(z)] = columns.map(normalize) else {
            return None;
        };
        let cofactors = [cross(y, z), cross(z, x), cross(x, y)];
        let determinant = dot(x, cofactors[0]);
        if determinant.abs() <= 1e-12 || !lengths.into_iter().all(f64::is_finite) {
            return None;
        }
        let apply = |basis: [Point; 3], vector: Point, start: Point| {
            basis
                .into_iter()
                .zip(vector)
                .fold(start, |value, (axis, coordinate)| {
                    add_scaled(value, axis, coordinate)
                })
        };
        let inverse_scaled_normal = std::array::from_fn(|axis| local_normal[axis] / lengths[axis]);
        let normal = normalize(scale(
            apply(cofactors, inverse_scaled_normal, [0.0; 3]),
            determinant.signum(),
        ))?;
        let point = scale(apply(columns, self.point, translation), units);
        let u = scale(apply(columns, self.u, [0.0; 3]), units);
        let v = scale(apply(columns, self.v, [0.0; 3]), units);
        let un = normalize(u)?;
        let vn = normalize(v)?;
        let dual_u = cross(vn, normal);
        let dual_v = cross(normal, un);
        let duals = [
            scale(dual_u, dot(dual_u, u).recip()),
            scale(dual_v, dot(dual_v, v).recip()),
        ];
        let padding = duals.map(|axis| norm(axis) * self.band);
        let min = std::array::from_fn(|axis| self.min[axis] - padding[axis]);
        let max = std::array::from_fn(|axis| self.max[axis] + padding[axis]);
        if !duals
            .into_iter()
            .flatten()
            .chain(point)
            .chain(min)
            .chain(max)
            .all(f64::is_finite)
        {
            return None;
        }
        Some(WorldFrame {
            point,
            normal,
            duals,
            min,
            max,
            gap: self.gap,
            band: self.band,
        })
    }
}

impl WorldFrame {
    fn matches(&self, target: Point, child: Point, distance: f64) -> bool {
        let target_relative = sub(target, self.point);
        let child_relative = sub(child, self.point);
        let footprint_contains = |point| {
            self.duals
                .into_iter()
                .enumerate()
                .all(|(axis, dual)| (self.min[axis]..=self.max[axis]).contains(&dot(point, dual)))
        };
        footprint_contains(target_relative)
            && footprint_contains(child_relative)
            && dot(target_relative, self.normal).abs() <= self.band
            && (dot(child_relative, self.normal) - self.gap).abs() <= self.band
            && (dot(sub(child, target), self.normal) - self.gap).abs() <= self.band
            && (distance - self.gap).abs() <= self.band
    }
}

pub(super) struct Relation<'a> {
    target: Cow<'a, [NodeId]>,
    child: Cow<'a, [NodeId]>,
    frame: WorldFrame,
    active: Option<bool>,
}

pub(super) fn load<'a>(
    scene: &Scene,
    wide: &WidePose<'_>,
    config: &'a ContactAuditConfig,
    units: f64,
    diagnostics: &mut ContactDiagnostics,
    work: &mut Work<'_>,
) -> WorkResult<Vec<Relation<'a>>> {
    let mut result = Vec::new();
    for exemption in &config.mating_exemptions {
        work.step()?;
        insert(
            [&exemption.target_leaf_nodes, &exemption.child_leaf_nodes]
                .map(|nodes| Cow::Borrowed(nodes.as_slice())),
            Some(exemption.into()),
            wide,
            units,
            scene,
            &mut result,
            diagnostics,
            work,
        )?;
    }
    if config.read_scene_metadata_exemptions {
        let extras = scene.metadata.get("extras").and_then(as_map);
        for value in [scene.metadata.get(KEY), extras.and_then(|map| map.get(KEY))]
            .into_iter()
            .flatten()
        {
            if let MetadataValue::Array(values) = value {
                for relation in values {
                    work.step()?;
                    let Some(map) = as_map(relation) else {
                        diagnostics.invalid_mating_exemptions += 1;
                        continue;
                    };
                    let frame = read_frame(map);
                    let before = work.bytes;
                    let target = read_nodes(map.get("target_leaf_nodes"), scene, work)?;
                    let child = read_nodes(map.get("child_leaf_nodes"), scene, work)?;
                    let previous = result.len();
                    insert(
                        [Cow::Owned(target), Cow::Owned(child)],
                        frame,
                        wide,
                        units,
                        scene,
                        &mut result,
                        diagnostics,
                        work,
                    )?;
                    if result.len() == previous {
                        work.bytes = before;
                    }
                }
            } else {
                diagnostics.invalid_mating_exemptions += 1;
            }
        }
    }
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
fn insert<'a>(
    [target, child]: [Cow<'a, [NodeId]>; 2],
    frame: Option<LocalFrame>,
    wide: &WidePose<'_>,
    units: f64,
    scene: &Scene,
    result: &mut Vec<Relation<'a>>,
    diagnostics: &mut ContactDiagnostics,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    let mut valid = !target.is_empty() && !child.is_empty();
    for &node in target.iter().chain(child.iter()) {
        work.step()?;
        valid &= scene.node(node).is_some();
    }
    if valid
        && let Some(frame) = frame.filter(|frame| scene.node(frame.node).is_some())
        && let Some(frame) = frame.to_world(wide, units)
    {
        work.reserve(result, 1)?;
        result.push(Relation {
            target,
            child,
            frame,
            active: None,
        });
    } else {
        diagnostics.invalid_mating_exemptions += 1;
    }
    Ok(())
}

pub(super) fn start_pair(
    relations: &mut [Relation<'_>],
    [a, b]: [ContactBody; 2],
    classification: ContactClassification,
    distance: f64,
    diagnostics: &mut ContactDiagnostics,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    let mut blocked = false;
    for relation in relations {
        work.step()?;
        relation.active = None;
        let (Some(a_node), Some(b_node)) = (a.node, b.node) else {
            continue;
        };
        let frame = &relation.frame;
        let expected = frame.gap;
        let eligible = expected >= 0.0
            && match classification {
                ContactClassification::Contact => expected <= frame.band,
                ContactClassification::NearGap => {
                    expected > 0.0 && (distance - expected).abs() <= frame.band
                }
                _ => false,
            };
        if !eligible || a_node == b_node {
            continue;
        }
        let find = |nodes: &[NodeId], id: NodeId, work: &mut Work<'_>| {
            for &node in nodes {
                work.step()?;
                if id == node {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        let order = if find(&relation.target, a_node, work)? && find(&relation.child, b_node, work)?
        {
            Some(false)
        } else if find(&relation.target, b_node, work)? && find(&relation.child, a_node, work)? {
            Some(true)
        } else {
            None
        };
        if order.is_some() && (a.deformed || b.deformed) {
            blocked = true;
        } else {
            relation.active = order;
        }
    }
    diagnostics.deformed_mating_pairs += usize::from(blocked);
    Ok(())
}

pub(super) fn observe(
    relations: &mut [Relation<'_>],
    witness: Witness,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    for relation in relations {
        work.step()?;
        if let Some(flip) = relation.active {
            let pair = if flip { witness.flip() } else { witness };
            if !relation.frame.matches(pair.a, pair.b, pair.distance) {
                relation.active = None;
            }
        }
    }
    Ok(())
}

pub(super) fn any_active(relations: &[Relation<'_>], work: &mut Work<'_>) -> WorkResult<bool> {
    for relation in relations {
        work.step()?;
        if relation.active.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

fn as_map(value: &MetadataValue) -> Option<&MetadataMap> {
    match value {
        MetadataValue::Map(map) => Some(map),
        _ => None,
    }
}

fn number(value: &MetadataValue) -> Option<f64> {
    Some(match value {
        MetadataValue::Float(value) => *value,
        MetadataValue::Int(value) => *value as f64,
        MetadataValue::Uint(value) => *value as f64,
        _ => return None,
    })
}

fn node_id(value: &MetadataValue) -> Option<NodeId> {
    let index = match value {
        MetadataValue::Int(value) => u32::try_from(*value).ok()?,
        MetadataValue::Uint(value) => u32::try_from(*value).ok()?,
        _ => return None,
    };
    Some(NodeId::new(index))
}

fn read_nodes(
    value: Option<&MetadataValue>,
    scene: &Scene,
    work: &mut Work<'_>,
) -> WorkResult<Vec<NodeId>> {
    let Some(MetadataValue::Array(values)) = value else {
        return Ok(Vec::new());
    };
    for value in values {
        work.step()?;
        if node_id(value).and_then(|id| scene.node(id)).is_none() {
            return Ok(Vec::new());
        }
    }
    let mut nodes = work.vec(values.len())?;
    for value in values {
        work.step()?;
        nodes.push(node_id(value).expect("node IDs validated before allocation"));
    }
    Ok(nodes)
}

fn coordinates<const N: usize>(value: &MetadataValue) -> Option<[f64; N]> {
    let mut coordinates = [0.0; N];
    match value {
        MetadataValue::Vec2(values) if N == 2 => {
            for (out, &value) in coordinates.iter_mut().zip(values) {
                *out = f64::from(value);
            }
        }
        MetadataValue::Vec3(values) if N == 3 => {
            for (out, &value) in coordinates.iter_mut().zip(values) {
                *out = f64::from(value);
            }
        }
        MetadataValue::Array(values) if values.len() == N => {
            for (out, value) in coordinates.iter_mut().zip(values) {
                *out = number(value)?;
            }
        }
        _ => return None,
    }
    Some(coordinates)
}

fn read_frame(map: &MetadataMap) -> Option<LocalFrame> {
    Some(LocalFrame {
        node: node_id(map.get("reference_node")?)?,
        point: coordinates(map.get("plane_point_local")?)?,
        normal: coordinates(map.get("plane_normal_local")?)?,
        u: coordinates(map.get("u_axis_local")?)?,
        v: coordinates(map.get("v_axis_local")?)?,
        min: coordinates(map.get("footprint_min_uv")?)?,
        max: coordinates(map.get("footprint_max_uv")?)?,
        gap: number(map.get("expected_gap_meters")?)?,
        band: match map.get("band_tolerance_meters") {
            Some(value) => number(value)?,
            None => DEFAULT_METADATA_BAND_M,
        },
    })
}
