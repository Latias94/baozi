use std::borrow::Cow;
use std::collections::HashMap;

use baozi_core::ProgressCounter;
use baozi_import::util::alloc::try_reserve_map;
use baozi_import::{ByteReservation, DecodeBudget, ImportContext, ImportError, ImportLimits};

use crate::{
    ParseProgress,
    layer::{
        Field, Layer, MAX_VARIANT_DEPTH, Prim, Property, Specifier, Value, Variant, VariantSet,
        push,
    },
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
    depth: usize,
}

struct PrimReader<'t, 'a, 'io> {
    tables: &'t Tables<'a>,
    values: &'t Values<'t, 'a, 'io>,
    variants: VariantPaths<'t>,
    pending: Scratch<PendingPrim>,
    report: &'t ParseProgress<'t>,
    emitted: u64,
    progress: ProgressCounter,
}

impl<'a> PrimReader<'_, 'a, '_> {
    fn prims(
        &mut self,
        layer: &mut Layer<'a>,
        owner: u32,
        parent: Option<usize>,
        depth: usize,
        variant_depth: usize,
    ) -> Result<(), ImportError> {
        // A nested variant shares the traversal stack with its owner's pending siblings.
        let start = self.pending.rows.len();
        let values = self.values;
        self.queue_prims(owner, parent, depth)?;
        while self.pending.rows.len() > start {
            let PendingPrim { id, parent, depth } = self.pending.rows.pop().expect("queued prim");
            values.ctx.check_cancelled()?;
            let spec = self.tables.spec(id)?;
            let mut prim =
                self.tables
                    .prim(spec, self.tables.structural_path(id)?, parent, values)?;
            self.tables
                .emit_properties(id, &mut prim.properties, values)?;
            self.variant_sets(id, &mut prim.variant_sets, depth + 1, variant_depth + 1)?;
            let index = layer.prims.len();
            push(&mut layer.prims, prim, values.budget)?;
            self.queue_prims(id, Some(index), depth + 1)?;
            self.emitted += 1;
            if let Some(fraction) = self
                .progress
                .advance(self.emitted)
                .filter(|&fraction| fraction < 1.0)
            {
                (self.report)(0.75 + 0.25 * fraction)?;
            }
        }
        Ok(())
    }

    fn queue_prims(
        &mut self,
        owner: u32,
        parent: Option<usize>,
        depth: usize,
    ) -> Result<(), ImportError> {
        let tables = self.tables;
        let values = self.values;
        let Some(list) = tables.child_list(tables.spec(owner)?, "primChildren", values.ctx)? else {
            return Ok(());
        };
        let pending = &mut self.pending.rows;
        let start = pending.len();
        values.token_vector(list, |token| {
            let id = tables
                .child_id(owner, token, PathKind::Prim)
                .ok_or_else(|| invalid("missing USDC prim child"))?;
            pending.push(PendingPrim { id, parent, depth });
            Ok(())
        })?;
        let children = &mut pending[start..];
        for i in 0..children.len() / 2 {
            checkpoint(values.ctx, i)?;
            children.swap(i, children.len() - 1 - i);
        }
        Ok(())
    }

    fn variant_sets(
        &mut self,
        owner: u32,
        sets: &mut Vec<VariantSet<'a>>,
        depth: usize,
        variant_depth: usize,
    ) -> Result<(), ImportError> {
        let tables = self.tables;
        let values = self.values;
        let Some(list) =
            tables.child_list(tables.spec(owner)?, "variantSetChildren", values.ctx)?
        else {
            return Ok(());
        };
        values.token_vector(list, |token| {
            let name = tables.token(token)?;
            let id = self
                .variants
                .ids
                .get(&(owner, name, ""))
                .copied()
                .ok_or_else(|| invalid("missing USDC variant set"))?;
            let mut variants = Vec::new();
            if let Some(list) =
                tables.child_list(tables.spec(id)?, "variantChildren", values.ctx)?
            {
                values.token_vector(list, |token| {
                    let selection = tables.token(token)?;
                    let id = self
                        .variants
                        .ids
                        .get(&(owner, name, selection))
                        .copied()
                        .ok_or_else(|| invalid("missing USDC variant"))?;
                    let layer = self.variant_layer(id, depth, variant_depth)?;
                    push(
                        &mut variants,
                        Variant {
                            selection: owned_name(selection, "", values.ctx)?,
                            layer,
                        },
                        values.budget,
                    )
                })?;
            }
            push(
                sets,
                VariantSet {
                    name: owned_name(name, "", values.ctx)?,
                    variants,
                },
                values.budget,
            )
        })
    }

    fn variant_layer(
        &mut self,
        id: u32,
        depth: usize,
        variant_depth: usize,
    ) -> Result<Layer<'a>, ImportError> {
        let values = self.values;
        ImportLimits::check_count("USDC variant nesting", variant_depth, MAX_VARIANT_DEPTH)?;
        ImportLimits::check_count("USDC prim path depth", depth, values.ctx.limits().max_depth)?;
        let mut fields = Vec::new();
        self.tables
            .metadata(self.tables.spec(id)?, &mut fields, values)?;
        let mut root = Prim::variant_root(fields);
        self.tables
            .emit_properties(id, &mut root.properties, values)?;
        self.variant_sets(id, &mut root.variant_sets, depth + 1, variant_depth + 1)?;
        let mut layer = Layer::default();
        push(&mut layer.prims, root, values.budget)?;
        self.prims(&mut layer, id, Some(0), depth + 1, variant_depth)?;
        Ok(layer)
    }
}

impl<'a> Tables<'a> {
    pub(in crate::usdc) fn layer(
        &self,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
        report: &ParseProgress<'_>,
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
        let prim_count = self.validate_child_lists(root, &variants, &values, report)?;
        let mut reader = PrimReader {
            tables: self,
            values: &values,
            variants,
            pending: Scratch::new(prim_count, "USDC prim traversal", ctx)?,
            report,
            emitted: 0,
            progress: ProgressCounter::new(prim_count as u64, 4096, 20),
        };
        let mut layer = Layer::default();
        self.metadata(self.spec(root)?, &mut layer.fields, &values)?;
        reader.prims(&mut layer, root, None, 1, 0)?;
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
        report: &ParseProgress<'_>,
    ) -> Result<usize, ImportError> {
        let mut listed = Scratch::filled(
            self.specs.rows.len(),
            false,
            "USDC child list validation",
            values.ctx,
        )?;
        let mut node_count = 0;
        let mut prim_count = 0;
        listed.rows[root as usize] = true;
        let mut progress = ProgressCounter::new(self.paths.order.rows.len() as u64, 4096, 20);
        for (row, &id) in self.paths.order.rows.iter().enumerate() {
            checkpoint(values.ctx, row)?;
            if let Some(fraction) = progress.advance(row as u64) {
                report(0.5 + 0.25 * fraction)?;
            }
            let Some(spec) = self.specs.rows[id as usize] else {
                continue;
            };
            if matches!(spec.kind, SpecKind::Prim | SpecKind::Variant) {
                node_count += 1;
                ImportLimits::check_count("USDC prims", node_count, values.ctx.limits().max_nodes)?;
            }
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
        report(0.75)?;
        Ok(prim_count)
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
            variant_sets: Vec::new(),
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
        let mut connection_fields = Vec::new();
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
                    connections =
                        values.path_list(field.value, "connectionPaths", &mut connection_fields)?
                }
                "targetPaths" if relationship => {
                    targets = values.path_list(field.value, "targetPaths", &mut fields)?
                }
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
        if relationship {
            return push(
                properties,
                Property {
                    name: owned_name(name, "", values.ctx)?,
                    type_name,
                    is_custom,
                    value: targets,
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
        if connections.is_some() || !connection_fields.is_empty() {
            push(
                properties,
                Property {
                    name: owned_name(name, ".connect", values.ctx)?,
                    type_name: owned_name(&type_name, "", values.ctx)?,
                    is_custom,
                    value: connections,
                    fields: connection_fields,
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

fn structural_field(key: &str, rep: Rep, values: &Values<'_, '_, '_>) -> Result<bool, ImportError> {
    match key {
        "primChildren" | "properties" | "variantSetChildren" | "variantChildren" => Ok(true),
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
