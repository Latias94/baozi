use std::collections::HashMap;
use std::hash::Hash;
use std::mem::size_of;

use baozi_core::LogicalMesh;
use baozi_import::util::alloc::try_reserve_map;
use baozi_import::{DecodeBudget, ImportContext, ImportError, SourceLocation};

use crate::layer::{Array, ListOp, Prim, Property, Row, Value};

mod primvars;
mod projection;
mod subsets;
mod topology;

pub(crate) use primvars::{color_space, uses_primvar};
pub(crate) use subsets::{MaterialBinding, material_binding, physics_binding};

#[cfg(test)]
mod tests;

pub(crate) struct Geometry<'a> {
    pub(crate) mesh: LogicalMesh,
    /// Number of authored points before face projection, including unused points.
    pub(crate) point_count: usize,
    /// Authored point index for every vertex of each projected primitive.
    pub(crate) source_points: Vec<Vec<u32>>,
    /// Direct material targets in primitive order. Inherited binding is resolved by the caller.
    pub(crate) bindings: Vec<Option<&'a str>>,
    /// Subset name for each relative subset binding. Other targets use the mesh anchor.
    pub(crate) binding_owners: Vec<Option<&'a str>>,
    /// Physics material and owning subset name, in primitive order.
    pub(crate) subset_physics: Vec<Option<(&'a str, &'a str)>>,
}

pub(crate) fn read<'a, 'data>(
    prim: &'a Prim<'data>,
    subsets: impl Iterator<Item = &'a Prim<'data>>,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Geometry<'a>, ImportError> {
    read_projected(prim, subsets, false, budget, context)
}

pub(crate) fn read_with_morph_normals<'a, 'data>(
    prim: &'a Prim<'data>,
    subsets: impl Iterator<Item = &'a Prim<'data>>,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Geometry<'a>, ImportError> {
    read_projected(prim, subsets, true, budget, context)
}

fn read_projected<'a, 'data>(
    prim: &'a Prim<'data>,
    subsets: impl Iterator<Item = &'a Prim<'data>>,
    morph_normals: bool,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Geometry<'a>, ImportError> {
    context.check_cancelled()?;
    check_animation(prim, context)?;
    let topology = topology::Topology::read(prim, budget, context)?;
    let groups = subsets::read(prim, subsets, &topology, budget, context)?;
    let attributes = primvars::Primvars::read(prim, &topology, budget, context)?;
    let mut projector = projection::Projector::new(&topology, groups.len() > 1, budget, context)?;
    let mut primitives = budget.array(groups.len(), "OpenUSD primitives")?;
    let mut source_points = budget.array(groups.len(), "OpenUSD point maps")?;
    let mut bindings = budget.array(groups.len(), "OpenUSD mesh material bindings")?;
    let mut binding_owners = budget.array(groups.len(), "OpenUSD material binding owners")?;
    let mut subset_physics = budget.array(groups.len(), "OpenUSD subset physics materials")?;
    for group in groups {
        context.check_cancelled()?;
        let seam_normals = if morph_normals {
            let projection = projection::Projection::new(&topology, &group, &[]);
            attributes.angular_normals(&projection, budget, context)?
        } else {
            None
        };
        let (mut primitive, points) =
            projector.project(&group, seam_normals.as_ref(), budget, context)?;
        let projection = projection::Projection::new(&topology, &group, &points);
        attributes.apply(&mut primitive, &projection, budget, context)?;
        primitives.push(primitive);
        source_points.push(points);
        bindings.push(group.binding.target);
        binding_owners.push(group.binding.subset);
        subset_physics.push(group.binding.physics);
    }
    context.check_cancelled()?;
    let mut mesh = LogicalMesh::new(primitives);
    mesh.name = Some(owned_name(&prim.name, budget)?);
    Ok(Geometry {
        mesh,
        point_count: topology.points.len(),
        source_points,
        bindings,
        binding_owners,
        subset_physics,
    })
}

pub(crate) fn value<'a, 'data>(
    prim: &'a Prim<'data>,
    name: &str,
    context: &mut ImportContext<'_>,
) -> Result<Option<&'a Value<'data>>, ImportError> {
    Opinion::find(prim, name, context)?.value(prim, context)
}

#[derive(Clone, Copy)]
enum OpinionKind {
    Default,
    Samples,
    Connection,
}

fn split_opinion(name: &str) -> (&str, OpinionKind) {
    if let Some(name) = name.strip_suffix(".timeSamples") {
        (name, OpinionKind::Samples)
    } else if let Some(name) = name.strip_suffix(".connect") {
        (name, OpinionKind::Connection)
    } else {
        (name, OpinionKind::Default)
    }
}

fn check_animation(prim: &Prim<'_>, context: &mut ImportContext<'_>) -> Result<(), ImportError> {
    for (index, property) in prim.properties.iter().enumerate() {
        checkpoint(index, context)?;
        let (name, kind) = split_opinion(&property.name);
        if matches!(kind, OpinionKind::Samples)
            && !name.starts_with("xformOp:")
            && !matches!(name, "extent" | "extentsHint")
            && property.value.as_ref().is_some_and(|value| {
                !matches!(value, Value::None)
                    && !matches!(value, Value::Dictionary(samples) if samples.is_empty())
            })
        {
            recover(
                prim,
                "usd.mesh_time_samples",
                format_args!("time-sampled {name} will be read as static when supported"),
                context,
            )?;
        }
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct Opinion<'a, 'data> {
    default: Option<&'a Property<'data>>,
    default_value: Option<&'a Value<'data>>,
    samples: Option<&'a Property<'data>>,
    connection: Option<&'a Property<'data>>,
}

impl<'a, 'data> Opinion<'a, 'data> {
    pub(crate) fn find(
        prim: &'a Prim<'data>,
        name: &str,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut opinion = Self::default();
        for (row, property) in prim.properties.iter().enumerate() {
            checkpoint(row, context)?;
            let (property_name, kind) = split_opinion(&property.name);
            if property_name == name {
                opinion.set(kind, property);
            }
        }
        Ok(opinion)
    }

    fn set(&mut self, kind: OpinionKind, property: &'a Property<'data>) {
        match kind {
            OpinionKind::Default => {
                if self.default.is_none() || !property.fields.is_empty() {
                    self.default = Some(property);
                }
                if let Some(value) = property.value.as_ref() {
                    self.default_value = Some(value);
                }
            }
            OpinionKind::Samples => self.samples = Some(property),
            OpinionKind::Connection => self.connection = Some(property),
        }
    }

    pub(crate) fn attribute(&self) -> Option<&'a Property<'data>> {
        self.default.or(self.samples).or(self.connection)
    }

    pub(crate) fn value(
        &self,
        prim: &Prim<'_>,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<&'a Value<'data>>, ImportError> {
        let Some(property) = self.attribute() else {
            return Ok(None);
        };
        let (name, _) = split_opinion(&property.name);
        if let Some(connection) = self
            .connection
            .filter(|property| contributes_paths(property, "connectionPaths"))
            .and_then(|property| property.value.as_ref())
            && !matches!(connection, Value::None)
            && !matches!(connection, Value::Array(values) if values.is_empty())
        {
            recover(
                prim,
                "usd.mesh_connection",
                format_args!("ignoring connected values for {name}"),
                context,
            )?;
        }
        self.authored_value(context)
    }

    pub(crate) fn authored_value(
        &self,
        context: &ImportContext<'_>,
    ) -> Result<Option<&'a Value<'data>>, ImportError> {
        let default = self
            .default_value
            .filter(|value| !matches!(value, Value::None));
        let samples = self.samples.and_then(|property| property.value.as_ref());
        let (None, Some(Value::Dictionary(samples))) = (default, samples) else {
            return Ok(default);
        };
        let mut first = None::<(f64, &Value<'_>)>;
        for (index, (time, sample)) in samples.iter().enumerate() {
            checkpoint(index, context)?;
            if let Some(time) = time.number().filter(|time| time.is_finite())
                && !matches!(sample, Value::None)
                && first.is_none_or(|(previous, _)| time < previous)
            {
                first = Some((time, sample));
            }
        }
        Ok(first.map(|(_, value)| value))
    }
}

fn contributes_paths(property: &Property<'_>, field_name: &str) -> bool {
    !property.fields.iter().any(|field| {
        field.name == field_name
            && matches!(field.operation, Some(ListOp::Delete | ListOp::Reorder))
    })
}

fn array<'a, 'data>(value: Option<&'a Value<'data>>) -> Option<Array<'a, 'data>> {
    match value {
        Some(value) => value.array(),
        None => Some(Array::default()),
    }
}

pub(crate) fn tuple<const N: usize>(value: Row<'_, '_>) -> Option<[f32; N]> {
    let values = value.components()?;
    if values.len() != N {
        return None;
    }
    let mut output = [0.0; N];
    for (out, value) in output.iter_mut().zip(values.iter()) {
        *out = scalar(value)?;
    }
    Some(output)
}

pub(crate) fn scalar(value: Row<'_, '_>) -> Option<f32> {
    let value = value.number()? as f32;
    value.is_finite().then_some(value)
}

pub(crate) fn index(value: Row<'_, '_>, len: usize) -> Option<usize> {
    let value = usize::try_from(value.integer()?).ok()?;
    (value < len).then_some(value)
}

pub(crate) fn recover(
    prim: &Prim<'_>,
    code: &'static str,
    message: impl std::fmt::Display,
    context: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    context.recover(
        code,
        format!("OpenUSD {} {}: {message}", prim.type_name, prim.name),
        Some(SourceLocation::new(context.source_path().clone())),
    )
}

pub(crate) fn invalid(
    prim: &Prim<'_>,
    message: impl std::fmt::Display,
    context: &ImportContext<'_>,
) -> ImportError {
    ImportError::invalid_at(
        format!("OpenUSD {} {}: {message}", prim.type_name, prim.name),
        SourceLocation::new(context.source_path().clone()),
    )
}

const CHECK_INTERVAL: usize = 4096;

pub(crate) fn checkpoint(index: usize, context: &ImportContext<'_>) -> Result<(), ImportError> {
    if index.is_multiple_of(CHECK_INTERVAL) {
        context.check_cancelled()?;
    }
    Ok(())
}

pub(crate) fn filled<T: Copy>(
    length: usize,
    initial: T,
    resource: &'static str,
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
) -> Result<Vec<T>, ImportError> {
    let mut values = budget.array(length, resource)?;
    while values.len() < length {
        context.check_cancelled()?;
        values.resize(
            values.len().saturating_add(CHECK_INTERVAL).min(length),
            initial,
        );
    }
    Ok(values)
}

pub(crate) fn reserve_map_entry<K: Eq + Hash, V>(
    map: &mut HashMap<K, V>,
    budget: &DecodeBudget,
    resource: &'static str,
) -> Result<(), ImportError> {
    if map.len() == map.capacity() {
        // The table grows geometrically and uses a control byte per bucket.
        let growth = map.capacity().max(4).saturating_mul(2);
        budget.charge_arrays(&[(growth, size_of::<(K, V)>() + 1)])?;
        try_reserve_map(map, 1, resource)?;
    }
    Ok(())
}

pub(crate) fn owned_name(name: &str, budget: &DecodeBudget) -> Result<String, ImportError> {
    budget.charge_arrays(&[(name.len(), 1)])?;
    let mut owned = String::new();
    owned
        .try_reserve_exact(name.len())
        .map_err(|_| ImportError::allocation("OpenUSD mesh names", name.len()))?;
    owned.push_str(name);
    Ok(owned)
}
