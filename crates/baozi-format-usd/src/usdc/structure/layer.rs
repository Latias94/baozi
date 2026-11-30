use std::borrow::Cow;
use std::collections::HashMap;

use baozi_import::util::alloc::try_reserve_map;
use baozi_import::{ByteReservation, DecodeBudget, ImportContext, ImportError, ImportLimits};

use crate::{
    layer::{Field, Layer, ListOp, Prim, Property, Specifier, Value, push},
    usdc::{
        Scratch, checkpoint, hash_bytes, invalid, owned_name,
        values::{Rep, Values},
    },
};

use super::{Path, PathKind, Spec, SpecKind, Tables, variant_element};

type VariantKey<'a> = (u32, &'a str, &'a str);

struct VariantPaths<'a> {
    ids: HashMap<VariantKey<'a>, u32>,
    _reservation: ByteReservation,
}

#[derive(Clone, Copy)]
struct PendingPrim {
    id: u32,
    parent: Option<usize>,
}

impl<'a> Tables<'a> {
    pub(in crate::usdc) fn layer(
        &self,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Layer<'a>, ImportError> {
        let values = Values::new(self, self.body.len(), budget, ctx);
        let root = self
            .paths
            .order
            .rows
            .first()
            .copied()
            .filter(|&id| {
                self.specs.rows[id as usize].is_some_and(|spec| matches!(spec.kind, SpecKind::Root))
            })
            .ok_or_else(|| invalid("USDC is missing its pseudo-root spec"))?;
        let variants = self.variant_paths(ctx)?;
        let prim_count = self.validate_child_lists(root, &variants, &values)?;
        let mut pending = Scratch::new(prim_count, "USDC prim traversal", ctx)?;
        let mut layer = Layer::default();
        self.metadata(self.spec(root)?, &mut layer.fields, &values)?;
        self.queue_prims(root, None, &mut pending.rows, &values)?;
        while let Some(PendingPrim { id, parent }) = pending.rows.pop() {
            ctx.check_cancelled()?;
            let index = layer.prims.len();
            ImportLimits::check_count("USDC prims", index + 1, ctx.limits().max_nodes)?;
            let spec = self.spec(id)?;
            let mut prim = self.prim(spec, self.structural_path(id)?, parent, &values)?;
            self.emit_properties(id, &mut prim.properties, &values)?;

            self.queue_prims(id, Some(index), &mut pending.rows, &values)?;
            if let Some(definitions) = self.child_list(spec, "variantSetChildren", ctx)? {
                if let Some(selected) =
                    self.default_variant(id, definitions, &prim.fields, &variants, &values)?
                {
                    self.emit_properties(selected, &mut prim.properties, &values)?;
                    // USD places children from the weaker selected opinion before local children.
                    self.queue_prims(selected, Some(index), &mut pending.rows, &values)?;
                    remove_variant_selection(&mut prim.fields, ctx)?;
                } else {
                    values.token_vector(definitions, |name| {
                        push(
                            &mut prim.fields,
                            Field {
                                name: Cow::Borrowed("variantSet"),
                                value: Value::Text(owned_name(self.token(name)?, "", ctx)?),
                                operation: None,
                            },
                            budget,
                        )
                    })?;
                }
            }
            push(&mut layer.prims, prim, budget)?;
        }
        ctx.check_cancelled()?;
        Ok(layer)
    }

    fn spec(&self, id: u32) -> Result<Spec, ImportError> {
        self.specs.rows[id as usize].ok_or_else(|| invalid("missing USDC child spec"))
    }

    fn structural_path(&self, id: u32) -> Result<Path, ImportError> {
        self.paths.lookup.rows[id as usize].ok_or_else(|| invalid("missing USDC spec path"))
    }

    fn child_list(
        &self,
        spec: Spec,
        name: &str,
        ctx: &ImportContext<'_>,
    ) -> Result<Option<Rep>, ImportError> {
        for (i, field) in self.spec_fields(spec).enumerate() {
            checkpoint(ctx, i)?;
            if self.token(field.key)? == name {
                return Ok(Some(field.value));
            }
        }
        Ok(None)
    }

    fn variant_paths(&self, ctx: &ImportContext<'_>) -> Result<VariantPaths<'_>, ImportError> {
        let count = self.paths.variant_count;
        let mut ids = HashMap::new();
        let reservation = ctx.reserve_bytes(
            "USDC variant paths",
            hash_bytes::<(VariantKey<'_>, u32)>(count)?,
        )?;
        try_reserve_map(&mut ids, count, "USDC variant paths")?;
        if count != 0 {
            for (row, &id) in self.paths.order.rows.iter().enumerate() {
                checkpoint(ctx, row)?;
                let path = self.structural_path(id)?;
                if matches!(path.kind, PathKind::Variant | PathKind::VariantSet) {
                    let (name, choice) = variant_element(self.token(path.token)?)?;
                    let owner = path
                        .parent
                        .ok_or_else(|| invalid("USDC variant has no owner"))?;
                    if ids.insert((owner, name, choice), id).is_some() {
                        return Err(invalid("duplicate USDC variant path"));
                    }
                }
            }
        }
        Ok(VariantPaths {
            ids,
            _reservation: reservation,
        })
    }

    fn default_variant(
        &self,
        owner: u32,
        definitions: Rep,
        fields: &[Field<'a>],
        variants: &VariantPaths<'_>,
        values: &Values<'_, 'a, '_>,
    ) -> Result<Option<u32>, ImportError> {
        let mut declared = None;
        let mut selection = None;
        for (i, field) in fields.iter().enumerate() {
            checkpoint(values.ctx, i)?;
            let slot = match (field.name.as_ref(), field.operation) {
                ("variantSets", None | Some(ListOp::Add | ListOp::Prepend | ListOp::Append)) => {
                    &mut declared
                }
                ("variants", None) => &mut selection,
                ("variantSets" | "variants", _) => return Ok(None),
                ("references" | "payload" | "inherits" | "specializes" | "relocates", _)
                    if has_items(&field.value) =>
                {
                    return Ok(None);
                }
                _ => continue,
            };
            if slot.replace(&field.value).is_some() {
                return Ok(None);
            }
        }
        let (Some(Value::Array(declared)), Some(Value::Dictionary(selection))) =
            (declared, selection)
        else {
            return Ok(None);
        };
        let ([Value::Text(set)], [(Value::Text(key), Value::Text(choice))]) =
            (declared.as_slice(), selection.as_slice())
        else {
            return Ok(None);
        };
        if set != key || choice.is_empty() {
            return Ok(None);
        }
        let mut present_sets = 0;
        values.token_vector(definitions, |name| {
            present_sets = if present_sets == 0 && self.token(name)? == set {
                1
            } else {
                2
            };
            Ok(())
        })?;
        let Some(&selected) = variants.ids.get(&(owner, set, choice)) else {
            return Ok(None);
        };
        if present_sets != 1 || self.specs.rows[selected as usize].is_none() {
            return Ok(None);
        }
        // Disjoint opinions can be inserted into this namespace without merging specs.
        for (i, field) in self.spec_fields(self.spec(selected)?).enumerate() {
            checkpoint(values.ctx, i)?;
            let kind = match self.token(field.key)? {
                "primChildren" => PathKind::Prim,
                "properties" => PathKind::Property,
                _ => return Ok(None),
            };
            let mut overlap = false;
            values.token_vector(field.value, |token| {
                overlap |= self.child_id(owner, token, kind).is_some();
                Ok(())
            })?;
            if overlap {
                return Ok(None);
            }
        }
        Ok(Some(selected))
    }

    fn child_id(&self, owner: u32, token: u32, kind: PathKind) -> Option<u32> {
        self.paths
            .identities
            .get(&(Some(owner), token, kind))
            .copied()
            .filter(|&id| self.specs.rows[id as usize].is_some())
    }

    fn validate_child_lists(
        &self,
        root: u32,
        variants: &VariantPaths<'_>,
        values: &Values<'_, 'a, '_>,
    ) -> Result<usize, ImportError> {
        let mut listed = Scratch::filled(
            self.specs.rows.len(),
            false,
            "USDC child list validation",
            values.ctx,
        )?;
        let mut prim_count = 0;
        listed.rows[root as usize] = true;
        for (row, &id) in self.paths.order.rows.iter().enumerate() {
            checkpoint(values.ctx, row)?;
            let Some(spec) = self.specs.rows[id as usize] else {
                continue;
            };
            prim_count += usize::from(matches!(spec.kind, SpecKind::Prim));
            for (i, field) in self.spec_fields(spec).enumerate() {
                checkpoint(values.ctx, i)?;
                let key = self.token(field.key)?;
                let kind = match (key, spec.kind) {
                    ("primChildren", SpecKind::Root | SpecKind::Prim | SpecKind::Variant) => {
                        PathKind::Prim
                    }
                    ("properties", SpecKind::Prim | SpecKind::Variant) => PathKind::Property,
                    ("variantSetChildren", SpecKind::Prim | SpecKind::Variant) => {
                        PathKind::VariantSet
                    }
                    ("variantChildren", SpecKind::VariantSet) => PathKind::Variant,
                    (
                        "primChildren" | "properties" | "variantSetChildren" | "variantChildren",
                        _,
                    ) => {
                        return Err(invalid("USDC child list is on the wrong spec"));
                    }
                    _ => continue,
                };
                let variant_set = if kind == PathKind::Variant {
                    let path = self.structural_path(id)?;
                    let owner = path
                        .parent
                        .ok_or_else(|| invalid("USDC variant set has no owner"))?;
                    let (set, _) = variant_element(self.token(path.token)?)?;
                    Some((owner, set))
                } else {
                    None
                };
                values.token_vector(field.value, |token| {
                    let child = match (kind, variant_set) {
                        (_, Some((owner, set))) => {
                            variants.ids.get(&(owner, set, self.token(token)?)).copied()
                        }
                        (PathKind::VariantSet, None) => {
                            variants.ids.get(&(id, self.token(token)?, "")).copied()
                        }
                        _ => self.child_id(id, token, kind),
                    }
                    .filter(|&child| self.specs.rows[child as usize].is_some())
                    .ok_or_else(|| invalid("USDC child declaration has no matching spec"))?;
                    if std::mem::replace(&mut listed.rows[child as usize], true) {
                        return Err(invalid("duplicate item in USDC child declaration"));
                    }
                    Ok(())
                })?;
            }
        }
        for (row, (spec, listed)) in self.specs.rows.iter().zip(&listed.rows).enumerate() {
            checkpoint(values.ctx, row)?;
            if spec.is_some() && !listed {
                return Err(invalid(
                    "USDC child spec is missing from its owner's declaration",
                ));
            }
        }
        Ok(prim_count)
    }

    fn queue_prims(
        &self,
        owner: u32,
        parent: Option<usize>,
        pending: &mut Vec<PendingPrim>,
        values: &Values<'_, 'a, '_>,
    ) -> Result<(), ImportError> {
        let Some(list) = self.child_list(self.spec(owner)?, "primChildren", values.ctx)? else {
            return Ok(());
        };
        let start = pending.len();
        values.token_vector(list, |token| {
            let id = self
                .child_id(owner, token, PathKind::Prim)
                .ok_or_else(|| invalid("missing USDC prim child"))?;
            pending.push(PendingPrim { id, parent });
            Ok(())
        })?;
        let children = &mut pending[start..];
        for i in 0..children.len() / 2 {
            checkpoint(values.ctx, i)?;
            children.swap(i, children.len() - 1 - i);
        }
        Ok(())
    }

    fn emit_properties(
        &self,
        owner: u32,
        properties: &mut Vec<Property<'a>>,
        values: &Values<'_, 'a, '_>,
    ) -> Result<(), ImportError> {
        if let Some(list) = self.child_list(self.spec(owner)?, "properties", values.ctx)? {
            values.token_vector(list, |token| {
                let child = self
                    .child_id(owner, token, PathKind::Property)
                    .ok_or_else(|| invalid("missing USDC property child"))?;
                self.properties(self.spec(child)?, self.token(token)?, properties, values)
            })?;
        }
        Ok(())
    }

    fn metadata(
        &self,
        spec: Spec,
        fields: &mut Vec<Field<'a>>,
        values: &Values<'_, 'a, '_>,
    ) -> Result<(), ImportError> {
        let mut sublayers = None;
        let mut offsets = None;
        for (i, field) in self.spec_fields(spec).enumerate() {
            checkpoint(values.ctx, i)?;
            let key = self.token(field.key)?;
            match key {
                "subLayers" => sublayers = Some(field.value),
                "subLayerOffsets" => offsets = Some(field.value),
                _ if structural_field(key, field.value, values)? => {}
                _ => values.field(key, field.value, fields)?,
            }
        }
        if let Some(paths) = sublayers {
            push(
                fields,
                Field {
                    name: Cow::Borrowed("subLayers"),
                    value: values.sublayers(paths, offsets)?,
                    operation: None,
                },
                values.budget,
            )?;
        } else if offsets.is_some() {
            return Err(invalid("USDC has sublayer offsets without sublayers"));
        }
        Ok(())
    }

    fn prim(
        &self,
        spec: Spec,
        path: Path,
        parent: Option<usize>,
        values: &Values<'_, 'a, '_>,
    ) -> Result<Prim<'a>, ImportError> {
        let mut specifier = Specifier::Over;
        let mut type_name = Cow::Borrowed("");
        let mut fields = Vec::new();
        for (i, field) in self.spec_fields(spec).enumerate() {
            checkpoint(values.ctx, i)?;
            let key = self.token(field.key)?;
            match key {
                "specifier" => {
                    let value = field.value.inline_as(Rep::SPECIFIER)?;
                    specifier = match value {
                        0 => Specifier::Def,
                        1 => Specifier::Over,
                        2 => Specifier::Class,
                        _ => return Err(invalid("invalid USDC prim specifier")),
                    };
                }
                "typeName" => {
                    type_name = owned_name(
                        self.token(field.value.inline_as(Rep::TOKEN)?)?,
                        "",
                        values.ctx,
                    )?
                }
                _ => {
                    if !structural_field(key, field.value, values)? {
                        values.field(key, field.value, &mut fields)?;
                    }
                }
            }
        }
        Ok(Prim {
            parent,
            specifier,
            name: owned_name(self.token(path.token)?, "", values.ctx)?,
            type_name,
            fields,
            properties: Vec::new(),
        })
    }

    fn properties(
        &self,
        spec: Spec,
        name: &str,
        properties: &mut Vec<Property<'a>>,
        values: &Values<'_, 'a, '_>,
    ) -> Result<(), ImportError> {
        let relationship = matches!(spec.kind, SpecKind::Relationship);
        let mut type_name = relationship.then_some(Cow::Borrowed("rel"));
        let mut is_custom = false;
        let mut default = None;
        let mut fields = Vec::new();
        let mut samples = None;
        let mut connections = None;
        let mut targets = None;
        for (i, field) in self.spec_fields(spec).enumerate() {
            checkpoint(values.ctx, i)?;
            let key = self.token(field.key)?;
            match key {
                "custom" => {
                    let Value::Bool(value) = values.decode(field.value, 0)? else {
                        return Err(invalid("invalid USDC custom field"));
                    };
                    is_custom = value;
                }
                "typeName" if !relationship => {
                    type_name = Some(owned_name(
                        self.token(field.value.inline_as(Rep::TOKEN)?)?,
                        "",
                        values.ctx,
                    )?)
                }
                "default" if !relationship => default = Some(field.value),
                "timeSamples" if !relationship => samples = Some(field.value),
                "connectionPaths" if !relationship => {
                    connections = Some(values.path_list(field.value)?)
                }
                "targetPaths" if relationship => targets = Some(values.path_list(field.value)?),
                "typeName" | "default" | "timeSamples" | "connectionPaths" | "targetPaths" => {
                    return Err(invalid(
                        "unexpected field or representation for USDC property",
                    ));
                }
                _ => {
                    if !structural_field(key, field.value, values)? {
                        values.field(key, field.value, &mut fields)?;
                    }
                }
            }
        }
        let type_name =
            type_name.ok_or_else(|| invalid("USDC attribute is missing its type name"))?;
        if let Some((value, operation)) = targets {
            path_operation(&mut fields, "targetPaths", operation, values.budget)?;
            return push(
                properties,
                Property {
                    name: owned_name(name, "", values.ctx)?,
                    type_name,
                    is_custom,
                    value: Some(value),
                    fields,
                },
                values.budget,
            );
        }
        if let Some(rep) = samples {
            push(
                properties,
                Property {
                    name: owned_name(name, ".timeSamples", values.ctx)?,
                    type_name: owned_name(&type_name, "", values.ctx)?,
                    is_custom,
                    value: Some(values.time_samples(rep, &type_name)?),
                    fields: Vec::new(),
                },
                values.budget,
            )?;
        }
        if let Some((value, operation)) = connections {
            let mut fields = Vec::new();
            path_operation(&mut fields, "connectionPaths", operation, values.budget)?;
            push(
                properties,
                Property {
                    name: owned_name(name, ".connect", values.ctx)?,
                    type_name: owned_name(&type_name, "", values.ctx)?,
                    is_custom,
                    value: Some(value),
                    fields,
                },
                values.budget,
            )?;
        }
        let value = default
            .map(|rep| values.attribute(rep, &type_name))
            .transpose()?;
        push(
            properties,
            Property {
                name: owned_name(name, "", values.ctx)?,
                type_name,
                is_custom,
                value,
                fields,
            },
            values.budget,
        )
    }
}

fn path_operation(
    fields: &mut Vec<Field<'_>>,
    name: &'static str,
    operation: Option<ListOp>,
    budget: &DecodeBudget,
) -> Result<(), ImportError> {
    if let Some(operation) = operation {
        push(
            fields,
            Field {
                name: Cow::Borrowed(name),
                value: Value::None,
                operation: Some(operation),
            },
            budget,
        )?;
    }
    Ok(())
}

fn remove_variant_selection(
    fields: &mut Vec<Field<'_>>,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut write = 0;
    for read in 0..fields.len() {
        checkpoint(ctx, read)?;
        if !matches!(fields[read].name.as_ref(), "variantSets" | "variants") {
            fields.swap(write, read);
            write += 1;
        }
    }
    fields.truncate(write);
    Ok(())
}

fn has_items(value: &Value<'_>) -> bool {
    !matches!(value, Value::None) && value.sequence().is_none_or(|items| !items.is_empty())
}

fn structural_field(key: &str, rep: Rep, values: &Values<'_, '_, '_>) -> Result<bool, ImportError> {
    match key {
        "primChildren" | "properties" => Ok(true),
        "variantSetChildren" | "variantChildren" => {
            values.token_vector(rep, |_| Ok(()))?;
            Ok(true)
        }
        "custom" => {
            if !matches!(values.decode(rep, 0)?, Value::Bool(_)) {
                return Err(invalid("invalid USDC custom field"));
            }
            Ok(true)
        }
        "variability" => {
            if rep.inline_as(Rep::VARIABILITY)? > 2 {
                return Err(invalid("invalid USDC variability field"));
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}
