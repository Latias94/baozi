use std::collections::{BTreeMap, HashMap, hash_map::Entry};
use std::mem::size_of;

use baozi_core::{MetadataMap, MetadataValue, NodeId};
use baozi_import::{ImportContext, ImportError, ImportErrorKind};
use serde::Deserialize;

use super::{VrmSourceNodeIndex, check_spec_version, read_payload};
use crate::{
    budget::DecodeBudget,
    integer,
    schema::{Document, id, item},
};

pub(super) const NAME: &str = "VRMC_node_constraint";

/// A rotation constraint attached to a source glTF node in its original coordinate space.
///
/// See the [`VRMC_node_constraint` schema](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_node_constraint-1.0/schema/VRMC_node_constraint.schema.json).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct VrmNodeConstraint {
    /// Source glTF node whose transform drives the constraint.
    pub source: VrmSourceNodeIndex,
    /// Spherical interpolation factor from the constrained node's rest rotation to the
    /// constraint result. Ranges from `0.0` to `1.0` inclusive and defaults to `1.0`.
    pub weight: f32,
    /// How the source transform affects the constrained node's rotation.
    pub kind: VrmConstraintKind,
}

/// Ways a VRM node's rotation can be constrained by another node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum VrmConstraintKind {
    /// Transfers the source's twist from rest around the given axis of the constrained node.
    Roll(VrmRollAxis),
    /// Points the given axis of the constrained node toward the source node's position.
    Aim(VrmAimAxis),
    /// Transfers the source's local rotation delta from rest into the constrained node's local frame.
    Rotation,
}

/// Axis in the constrained node's rest frame about which a roll constraint transfers twist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum VrmRollAxis {
    /// Local X axis.
    X,
    /// Local Y axis.
    Y,
    /// Local Z axis.
    Z,
}

/// Signed local axis of the constrained node that points toward the source in an aim constraint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum VrmAimAxis {
    /// Positive local X direction.
    PositiveX,
    /// Negative local X direction.
    NegativeX,
    /// Positive local Y direction.
    PositiveY,
    /// Negative local Y direction.
    NegativeY,
    /// Positive local Z direction.
    PositiveZ,
    /// Negative local Z direction.
    NegativeZ,
}

#[derive(Deserialize)]
#[serde(try_from = "RawConstraint")]
pub(super) struct DecodedConstraint(pub(super) VrmNodeConstraint);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawConstraint {
    spec_version: String,
    constraint: Choice,
}

#[derive(Deserialize)]
struct Choice {
    roll: Option<Roll>,
    aim: Option<Aim>,
    rotation: Option<Link>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Roll {
    #[serde(deserialize_with = "integer::deserialize")]
    source: u32,
    weight: Option<f32>,
    roll_axis: RawRollAxis,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Aim {
    #[serde(deserialize_with = "integer::deserialize")]
    source: u32,
    weight: Option<f32>,
    aim_axis: RawAimAxis,
}

#[derive(Deserialize)]
struct Link {
    #[serde(deserialize_with = "integer::deserialize")]
    source: u32,
    weight: Option<f32>,
}

#[derive(Deserialize)]
#[serde(rename = "VrmRollAxis")]
enum RawRollAxis {
    X,
    Y,
    Z,
}

impl RawRollAxis {
    fn project(self) -> VrmRollAxis {
        match self {
            Self::X => VrmRollAxis::X,
            Self::Y => VrmRollAxis::Y,
            Self::Z => VrmRollAxis::Z,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmAimAxis")]
enum RawAimAxis {
    PositiveX,
    NegativeX,
    PositiveY,
    NegativeY,
    PositiveZ,
    NegativeZ,
}

impl RawAimAxis {
    fn project(self) -> VrmAimAxis {
        match self {
            Self::PositiveX => VrmAimAxis::PositiveX,
            Self::NegativeX => VrmAimAxis::NegativeX,
            Self::PositiveY => VrmAimAxis::PositiveY,
            Self::NegativeY => VrmAimAxis::NegativeY,
            Self::PositiveZ => VrmAimAxis::PositiveZ,
            Self::NegativeZ => VrmAimAxis::NegativeZ,
        }
    }
}

impl TryFrom<RawConstraint> for DecodedConstraint {
    type Error = ImportError;

    fn try_from(raw: RawConstraint) -> Result<Self, Self::Error> {
        check_spec_version(NAME, &raw.spec_version)?;
        let (source, weight, kind) = match (
            raw.constraint.roll,
            raw.constraint.aim,
            raw.constraint.rotation,
        ) {
            (Some(roll), None, None) => (
                roll.source,
                roll.weight,
                VrmConstraintKind::Roll(roll.roll_axis.project()),
            ),
            (None, Some(aim), None) => (
                aim.source,
                aim.weight,
                VrmConstraintKind::Aim(aim.aim_axis.project()),
            ),
            (None, None, Some(link)) => (link.source, link.weight, VrmConstraintKind::Rotation),
            _ => {
                return Err(ImportError::invalid_data(
                    "node constraint requires exactly one of roll, aim, or rotation",
                ));
            }
        };
        let weight = weight.unwrap_or(1.0);
        if !(0.0..=1.0).contains(&weight) {
            return Err(ImportError::invalid_data(
                "node constraint weight must be in [0, 1]",
            ));
        }
        Ok(Self(VrmNodeConstraint {
            source: VrmSourceNodeIndex::new(source),
            weight,
            kind,
        }))
    }
}

pub(super) struct Constraints(BTreeMap<u32, (u32, MetadataValue)>);

pub(super) fn validate_dependencies(
    targets: impl ExactSizeIterator<Item = u32>,
    source_of: impl Fn(u32) -> Option<u32>,
    mut checkpoint: impl FnMut() -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    let count = targets.len();
    let mut visited = HashMap::new();
    visited
        .try_reserve(count)
        .map_err(|_| ImportErrorKind::Allocation {
            resource: "VRM constraint dependencies",
            additional: count,
        })?;
    for target in targets {
        let mut current = target;
        while let Some(source) = source_of(current) {
            checkpoint()?;
            match visited.entry(current) {
                Entry::Vacant(entry) => {
                    entry.insert(target);
                }
                Entry::Occupied(entry) if *entry.get() == target => {
                    return Err(ImportError::invalid_data(format!(
                        "{NAME}: constraint dependency cycle at node {current}"
                    )));
                }
                Entry::Occupied(_) => break,
            }
            current = source;
        }
    }
    Ok(())
}

impl Constraints {
    pub(super) fn read(
        doc: &Document,
        nodes: &[Option<NodeId>],
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut constraints = BTreeMap::new();
        for (index, (node, selected)) in doc.nodes.iter().zip(nodes).enumerate() {
            if selected.is_none() {
                continue;
            }
            let Some((DecodedConstraint(constraint), metadata)) = read_payload(
                node.extensions.as_ref(),
                NAME,
                &doc.registered_extensions,
                budget,
                ctx,
            )?
            else {
                continue;
            };
            let target = id(index)?;
            let source = constraint.source.0;
            item(nodes, source as usize, "VRM constraint source node")?;
            budget.charge_arrays(&[(1, size_of::<(u32, (u32, MetadataValue))>())])?;
            constraints.insert(target, (source, metadata));
        }
        budget.charge_arrays(&[(constraints.len(), size_of::<(u32, u32)>())])?;
        validate_dependencies(
            constraints.keys().copied(),
            |target| constraints.get(&target).map(|&(source, _)| source),
            || ctx.check_cancelled(),
        )?;
        Ok(Self(constraints))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn references(&self) -> impl Iterator<Item = u32> + '_ {
        self.0
            .iter()
            .flat_map(|(&target, &(source, _))| [target, source])
    }

    pub(super) fn into_metadata(self) -> MetadataMap {
        self.0
            .into_iter()
            .map(|(target, (_, metadata))| (target.to_string(), metadata))
            .collect()
    }
}
