use baozi_core::{MetadataMap, MetadataValue, NodeId};

use crate::WidePose;

use super::frame::{LocalFrame, WorldFrame};

const DEFAULT_METADATA_BAND_M: f64 = 0.0002;

pub(super) struct Declaration<'a> {
    pub(super) frame: WorldFrame,
    pub(super) leaves: [Leaves<'a>; 2],
    pub(super) polygons: Option<&'a MetadataValue>,
}

pub(super) fn read<'a>(
    value: &'a MetadataValue,
    wide: &WidePose<'_>,
    units: f64,
) -> Option<Declaration<'a>> {
    let map = as_map(value)?;
    let frame = read_frame(map)?.to_world(wide, units)?;
    Some(Declaration {
        frame,
        leaves: [
            Leaves::from_metadata(map.get("target_leaf_nodes")?)?,
            Leaves::from_metadata(map.get("child_leaf_nodes")?)?,
        ],
        polygons: map.get("footprint_polygons_uv"),
    })
}

pub(super) fn as_map(value: &MetadataValue) -> Option<&MetadataMap> {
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

#[derive(Clone, Copy)]
pub(super) enum Leaves<'a> {
    Explicit(&'a [NodeId]),
    Metadata(&'a [MetadataValue]),
}

impl<'a> Leaves<'a> {
    fn from_metadata(value: &'a MetadataValue) -> Option<Self> {
        match value {
            MetadataValue::Array(values) => Some(Self::Metadata(values)),
            _ => None,
        }
    }

    pub(super) fn len(self) -> usize {
        match self {
            Self::Explicit(nodes) => nodes.len(),
            Self::Metadata(values) => values.len(),
        }
    }

    pub(super) fn node(self, index: usize) -> Option<NodeId> {
        match self {
            Self::Explicit(nodes) => Some(nodes[index]),
            Self::Metadata(values) => node_id(&values[index]),
        }
    }
}

pub(super) fn coordinates<const N: usize>(value: &MetadataValue) -> Option<[f64; N]> {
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
