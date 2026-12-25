use std::{
    collections::{HashMap, hash_map::Entry},
    mem::size_of,
};

use baozi_core::{MetadataMap, NodeId};
use baozi_import::{
    ImportContext, ImportError,
    util::alloc::{try_reserve, try_reserve_map},
};
use serde::Deserialize;

use super::{
    Reader, VrmAimAxis, VrmConstraintKind, VrmNodeConstraint, VrmNodeConstraintBinding,
    VrmRollAxis, check_spec_version,
    value::{PayloadScratch, optional_unit_f32, remove_keys, take_object},
};
use crate::{integer, schema::id};

pub(super) const NAME: &str = "VRMC_node_constraint";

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
    #[serde(default, deserialize_with = "optional_unit_f32")]
    weight: Option<f32>,
    roll_axis: RawRollAxis,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Aim {
    #[serde(deserialize_with = "integer::deserialize")]
    source: u32,
    #[serde(default, deserialize_with = "optional_unit_f32")]
    weight: Option<f32>,
    aim_axis: RawAimAxis,
}

#[derive(Deserialize)]
struct Link {
    #[serde(deserialize_with = "integer::deserialize")]
    source: u32,
    #[serde(default, deserialize_with = "optional_unit_f32")]
    weight: Option<f32>,
}

#[derive(Deserialize)]
#[serde(rename = "VrmRollAxis")]
enum RawRollAxis {
    X,
    Y,
    Z,
}

impl From<RawRollAxis> for VrmRollAxis {
    fn from(raw: RawRollAxis) -> Self {
        match raw {
            RawRollAxis::X => Self::X,
            RawRollAxis::Y => Self::Y,
            RawRollAxis::Z => Self::Z,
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

impl From<RawAimAxis> for VrmAimAxis {
    fn from(raw: RawAimAxis) -> Self {
        match raw {
            RawAimAxis::PositiveX => Self::PositiveX,
            RawAimAxis::NegativeX => Self::NegativeX,
            RawAimAxis::PositiveY => Self::PositiveY,
            RawAimAxis::NegativeY => Self::NegativeY,
            RawAimAxis::PositiveZ => Self::PositiveZ,
            RawAimAxis::NegativeZ => Self::NegativeZ,
        }
    }
}

impl RawConstraint {
    fn convert(
        self,
        node: NodeId,
        mut metadata: MetadataMap,
        ctx: &ImportContext<'_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmNodeConstraintBinding, ImportError> {
        check_spec_version(NAME, &self.spec_version)?;
        let mut choice = take_object(&mut metadata, "constraint");
        let (source, weight, kind, mut fields) = match (
            self.constraint.roll,
            self.constraint.aim,
            self.constraint.rotation,
        ) {
            (Some(roll), None, None) => {
                let mut fields = take_object(&mut choice, "roll");
                fields.remove("rollAxis");
                (
                    roll.source,
                    roll.weight,
                    VrmConstraintKind::Roll(roll.roll_axis.into()),
                    fields,
                )
            }
            (None, Some(aim), None) => {
                let mut fields = take_object(&mut choice, "aim");
                fields.remove("aimAxis");
                (
                    aim.source,
                    aim.weight,
                    VrmConstraintKind::Aim(aim.aim_axis.into()),
                    fields,
                )
            }
            (None, None, Some(link)) => (
                link.source,
                link.weight,
                VrmConstraintKind::Rotation,
                take_object(&mut choice, "rotation"),
            ),
            _ => {
                return Err(ImportError::invalid_data(
                    "VRMC_node_constraint requires exactly one of roll, aim, or rotation",
                ));
            }
        };
        let weight = weight.unwrap_or(1.0);
        if !(0.0..=1.0).contains(&weight) {
            return Err(ImportError::invalid_data(
                "VRMC_node_constraint weight must be in [0, 1]",
            ));
        }
        remove_keys(&mut fields, &["source", "weight"]);
        remove_keys(&mut choice, &["roll", "aim", "rotation"]);
        metadata.remove("specVersion");
        for object in [&metadata, &choice, &fields] {
            scratch.retain_metadata(object, ctx)?;
        }
        let mut constraint = VrmNodeConstraint::new(NodeId(source), weight, kind);
        constraint.metadata = fields;
        let mut binding = VrmNodeConstraintBinding::new(node, constraint);
        binding.metadata = metadata;
        binding.choice_metadata = choice;
        Ok(binding)
    }
}

pub(super) fn read(
    reader: &Reader<'_, '_>,
    nodes: &[Option<NodeId>],
) -> Result<Vec<VrmNodeConstraintBinding>, ImportError> {
    let mut bindings = Vec::new();
    for (index, (node, selected)) in reader.doc.nodes.iter().zip(nodes).enumerate() {
        reader.ctx.check_cancelled()?;
        // Node-local extensions are scoped to their selected hosts.
        if selected.is_none() {
            continue;
        }
        let Some((raw, metadata, mut scratch)) =
            reader.payload::<RawConstraint>(node.extensions.as_ref(), NAME)?
        else {
            continue;
        };
        reader
            .budget
            .charge_arrays(&[(1, size_of::<VrmNodeConstraintBinding>())])?;
        try_reserve(&mut bindings, 1, "VRM node constraints")?;
        bindings.push(raw.convert(NodeId(id(index)?), metadata, reader.ctx, &mut scratch)?);
    }
    validate_dependencies(&bindings, reader)?;
    Ok(bindings)
}

fn validate_dependencies(
    bindings: &[VrmNodeConstraintBinding],
    reader: &Reader<'_, '_>,
) -> Result<(), ImportError> {
    let mut visited = HashMap::new();
    reader
        .budget
        .charge_arrays(&[(bindings.len(), size_of::<(NodeId, NodeId)>())])?;
    try_reserve_map(&mut visited, bindings.len(), "VRM constraint dependencies")?;
    for binding in bindings {
        let mut current = binding.node;
        // Bindings are collected in source node order.
        while let Ok(index) = bindings.binary_search_by_key(&current, |binding| binding.node) {
            reader.ctx.check_cancelled()?;
            match visited.entry(current) {
                Entry::Vacant(entry) => {
                    entry.insert(binding.node);
                }
                Entry::Occupied(entry) if *entry.get() == binding.node => {
                    return Err(ImportError::invalid_data(format!(
                        "{NAME}: constraint dependency cycle at node {}",
                        current.0,
                    )));
                }
                Entry::Occupied(_) => break,
            }
            current = bindings[index].constraint.source;
        }
    }
    Ok(())
}
