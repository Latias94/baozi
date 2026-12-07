use std::collections::HashMap;

use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits};

use crate::layer::{Prim, Specifier, Value, field, push};

use super::topology::Topology;
use super::{
    array, check_animation, checkpoint, contributes_paths, filled, index, recover,
    reserve_map_entry, value,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Binding<'a> {
    pub(super) target: Option<&'a str>,
    pub(super) subset: Option<&'a str>,
    pub(super) physics: Option<(&'a str, &'a str)>,
}

pub(super) struct Group<'a> {
    pub(super) binding: Binding<'a>,
    pub(super) faces: Vec<usize>,
    pub(super) corners: usize,
    pub(super) triangles: bool,
}

impl<'a> Group<'a> {
    fn new(binding: Binding<'a>) -> Self {
        Self {
            binding,
            faces: Vec::new(),
            corners: 0,
            triangles: true,
        }
    }
}

pub(super) fn read<'a, 'data>(
    prim: &'a Prim<'data>,
    subsets: impl Iterator<Item = &'a Prim<'data>>,
    topology: &Topology<'_>,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Vec<Group<'a>>, ImportError> {
    let binding = material_binding(prim, context)?;
    let base = Binding {
        target: binding.map(|binding| binding.target),
        subset: None,
        physics: None,
    };
    let mesh_owns_binding = binding.is_some_and(|binding| binding.stronger);
    let partition = match value(prim, "subsetFamily:materialBind:familyType", context)? {
        None => false,
        Some(Value::Text(family_type)) if family_type == "partition" => true,
        Some(Value::Text(family_type)) if family_type == "nonOverlapping" => false,
        _ => {
            recover(
                prim,
                "usd.geom_subset",
                "materialBind family requires nonOverlapping or partition",
                context,
            )?;
            false
        }
    };
    let holes = holes(prim, topology.face_count(), budget, context)?;
    let mut by_binding = HashMap::new();
    let mut groups = budget.array(1, "OpenUSD material groups")?;
    groups.push(Group::new(base));
    let mut owners = Vec::new();
    for (ordinal, subset) in subsets.enumerate() {
        context.check_cancelled()?;
        ImportLimits::check_count(
            "OpenUSD mesh subsets",
            ordinal.saturating_add(1),
            context.limits().max_nodes,
        )?;
        if subset.type_name != "GeomSubset"
            || subset.specifier == Specifier::Class
            || matches!(field(&subset.fields, "active"), Some(Value::Bool(false)))
        {
            continue;
        }
        if subset.specifier == Specifier::Over {
            recover(
                subset,
                "usd.geom_subset",
                "ignoring uncomposed subset override",
                context,
            )?;
            continue;
        }
        check_animation(subset, context)?;
        let target = material_binding(subset, context)?.map(|binding| binding.target);
        let physics =
            physics_binding(subset, context)?.map(|binding| (binding.target, subset.name.as_ref()));
        if !matches!(value(subset, "familyName", context)?, Some(Value::Text(family)) if family == "materialBind")
        {
            if target.is_some() || physics.is_some() {
                recover(
                    subset,
                    "usd.geom_subset",
                    "material assignment requires familyName materialBind",
                    context,
                )?;
            }
            continue;
        }
        match value(subset, "elementType", context)? {
            None => {}
            Some(Value::Text(element)) if element == "face" => {}
            _ => {
                recover(
                    subset,
                    "usd.geom_subset",
                    "materialBind subset must address faces",
                    context,
                )?;
                continue;
            }
        }
        let Some(indices) = array(value(subset, "indices", context)?) else {
            recover(
                subset,
                "usd.geom_subset",
                "subset indices are not an array",
                context,
            )?;
            continue;
        };
        ImportLimits::check_count(
            "OpenUSD subset indices",
            indices.len(),
            context.limits().max_indices,
        )?;
        if indices.is_empty() {
            continue;
        }
        if owners.is_empty() {
            owners = filled(
                topology.face_count(),
                None,
                "OpenUSD subset face ownership",
                budget,
                context,
            )?;
        }
        let mut target = if mesh_owns_binding {
            base
        } else if let Some(target) = target {
            Binding {
                target: Some(target),
                subset: (!target.starts_with('/')).then_some(subset.name.as_ref()),
                physics: None,
            }
        } else {
            base
        };
        target.physics = physics;
        let group = if target == base {
            0
        } else if let Some(&group) = by_binding.get(&target) {
            group
        } else {
            let group = groups.len();
            reserve_map_entry(&mut by_binding, budget, "OpenUSD mesh materials")?;
            push(&mut groups, Group::new(target), budget)?;
            by_binding.insert(target, group);
            group
        };
        let mut bad_index = false;
        let mut overlap = false;
        for (row, value) in indices.iter().enumerate() {
            checkpoint(row, context)?;
            let Some(face) = index(value, topology.face_count()) else {
                bad_index = true;
                continue;
            };
            if owners[face].is_some() {
                overlap = true;
            } else {
                owners[face] = Some(group);
            }
        }
        if bad_index {
            recover(
                subset,
                "usd.geom_subset",
                "ignoring out-of-range face indices",
                context,
            )?;
        }
        if overlap {
            recover(
                subset,
                "usd.geom_subset",
                "overlapping material faces retain their first assignment",
                context,
            )?;
        }
    }
    let mut uncovered = false;
    for face in 0..topology.face_count() {
        checkpoint(face, context)?;
        let owner = owners.get(face).copied().flatten();
        uncovered |= owner.is_none();
        if holes.get(face).copied().unwrap_or(false) {
            continue;
        }
        let group = &mut groups[owner.unwrap_or(0)];
        let corners = topology.face(face).len();
        group.corners += corners;
        group.triangles &= corners == 3;
        push(&mut group.faces, face, budget)?;
    }
    if partition && uncovered {
        recover(
            prim,
            "usd.geom_subset",
            "materialBind partition does not cover every face; uncovered faces use the mesh binding",
            context,
        )?;
    }
    if groups.iter().any(|group| !group.faces.is_empty()) {
        groups.retain(|group| !group.faces.is_empty());
    } else {
        groups.truncate(1);
    }
    Ok(groups)
}

#[derive(Clone, Copy)]
pub(crate) struct MaterialBinding<'a> {
    pub(crate) target: &'a str,
    pub(crate) stronger: bool,
}

pub(crate) fn material_binding<'a>(
    prim: &'a Prim<'_>,
    context: &mut ImportContext<'_>,
) -> Result<Option<MaterialBinding<'a>>, ImportError> {
    for (row, property) in prim.properties.iter().enumerate() {
        checkpoint(row, context)?;
        if property.name.starts_with("material:binding:")
            && property.name != "material:binding:physics"
            && contributes_paths(property, "targetPaths")
            && property
                .value
                .as_ref()
                .is_some_and(|value| !matches!(value, Value::None) && !value.is_empty_sequence())
        {
            recover(
                prim,
                "usd.material_binding",
                format_args!(
                    "ignoring unsupported purpose or collection binding {}",
                    property.name
                ),
                context,
            )?;
        }
    }
    direct_binding(prim, "material:binding", context)
}

pub(crate) fn physics_binding<'a>(
    prim: &'a Prim<'_>,
    context: &mut ImportContext<'_>,
) -> Result<Option<MaterialBinding<'a>>, ImportError> {
    direct_binding(prim, "material:binding:physics", context)
}

fn direct_binding<'a>(
    prim: &'a Prim<'_>,
    name: &str,
    context: &mut ImportContext<'_>,
) -> Result<Option<MaterialBinding<'a>>, ImportError> {
    let Some(property) = prim.property(name) else {
        return Ok(None);
    };
    if !contributes_paths(property, "targetPaths") {
        return Ok(None);
    }
    let value = property
        .value
        .as_ref()
        .or_else(|| field(&property.fields, "targetPaths"));
    let target = match value {
        Some(value) if value.is_empty_sequence() => return Ok(None),
        Some(Value::Array(targets)) => match targets.as_slice() {
            [target @ Value::Path(_)] => Some(target),
            _ => value,
        },
        _ => value,
    };
    match target {
        None | Some(Value::None) => Ok(None),
        Some(Value::Path(target)) if !target.is_empty() => Ok(Some(MaterialBinding {
            target,
            stronger: field(&property.fields, "bindMaterialAs").and_then(Value::text)
                == Some("strongerThanDescendants"),
        })),
        _ => {
            recover(
                prim,
                "usd.material_binding",
                "direct material relationship must have one prim target",
                context,
            )?;
            Ok(None)
        }
    }
}

fn holes(
    prim: &Prim<'_>,
    faces: usize,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Vec<bool>, ImportError> {
    let Some(indices) = array(value(prim, "holeIndices", context)?) else {
        recover(
            prim,
            "usd.hole_indices",
            "holeIndices is not an array",
            context,
        )?;
        return Ok(Vec::new());
    };
    if indices.is_empty() {
        return Ok(Vec::new());
    }
    ImportLimits::check_count(
        "OpenUSD hole indices",
        indices.len(),
        context.limits().max_indices,
    )?;
    let mut holes = filled(faces, false, "OpenUSD mesh holes", budget, context)?;
    let mut invalid = false;
    for (row, value) in indices.iter().enumerate() {
        checkpoint(row, context)?;
        if let Some(face) = index(value, faces) {
            holes[face] = true;
        } else {
            invalid = true;
        }
    }
    if invalid {
        recover(
            prim,
            "usd.hole_indices",
            "ignoring out-of-range hole faces",
            context,
        )?;
    }
    Ok(holes)
}
