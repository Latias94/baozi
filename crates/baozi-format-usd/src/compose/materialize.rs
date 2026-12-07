//! Materialize one flattened USD prim from strong-to-weak opinion sites.
//! Scalar opinions select the strongest authored value. Relationship and
//! connection lists compose their edits in the remapped stage namespace.

use std::borrow::Cow;

use baozi_import::ImportError;

use crate::{
    invalid,
    layer::{Field, ListOp, Name, Prim, Property, Specifier, Value, push},
};

use super::{Composer, Site, composition_field, copy, list, owned, unsupported_field};

type PathOpinion<'data> = (Option<ListOp>, Vec<Option<Name<'data>>>);

impl<'data> Composer<'data, '_, '_, '_> {
    pub(super) fn materialize(
        &self,
        sites: &[Site],
        parent: Option<usize>,
        name: &str,
    ) -> Result<Prim<'data>, ImportError> {
        let (field_count, property_count) = sites
            .iter()
            .try_fold((0usize, 0usize), |(fields, properties), &site| {
                let prim = self.prim(site);
                fields
                    .checked_add(prim.fields.len())
                    .zip(properties.checked_add(prim.properties.len()))
            })
            .ok_or_else(|| invalid("composed opinion count overflows"))?;
        let (mut field_names, _fields) = list::map(field_count, self.context)?;
        let (mut property_names, _properties) =
            list::map::<&str, (usize, Option<usize>)>(property_count, self.context)?;
        let mut path_opinions: Vec<Option<Vec<PathOpinion<'data>>>> = Vec::new();
        let mut merged = Prim {
            parent,
            specifier: Specifier::Def,
            name: owned(name, self.context)?,
            type_name: Cow::Borrowed(""),
            fields: Vec::new(),
            properties: Vec::new(),
            variant_sets: Vec::new(),
        };
        for (strength, &site) in sites.iter().enumerate() {
            self.context.check_cancelled()?;
            let prim = self.prim(site);
            let copy = self.copier(Some(site));
            if merged.type_name.is_empty() && !prim.type_name.is_empty() {
                merged.type_name = copy.name(&prim.type_name)?;
            }
            for field in &prim.fields {
                self.context.check_cancelled()?;
                if !composition_field(&field.name)
                    && !unsupported_field(&field.name)
                    && field.name != "apiSchemas"
                    && field_names.insert(field.name.as_ref(), ()).is_none()
                {
                    push(&mut merged.fields, copy.field(field)?, self.budget)?;
                }
            }
            for property in &prim.properties {
                self.context.check_cancelled()?;
                // A stronger default blocks weaker time samples. An attribute
                // declaration without a value does not block them.
                if let Some(base) = property.name.strip_suffix(".timeSamples")
                    && property_names
                        .get(base)
                        .and_then(|(_, authored_default)| *authored_default)
                        .is_some_and(|default_strength| default_strength < strength)
                {
                    continue;
                }
                let authored_default = (property.value.is_some()
                    && !property.name.contains('.')
                    && property.type_name != "rel")
                    .then_some(strength);
                let marker = property.path_list_field();
                let index = match property_names.entry(property.name.as_ref()) {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let index = merged.properties.len();
                        entry.insert((index, authored_default));
                        let mut copied = if marker.is_some() {
                            Property {
                                name: copy.name(&property.name)?,
                                type_name: copy.name(&property.type_name)?,
                                is_custom: property.is_custom,
                                value: None,
                                fields: Vec::new(),
                            }
                        } else {
                            copy.property(property)?
                        };
                        if let Some(marker) = marker {
                            for field in &property.fields {
                                self.context.check_cancelled()?;
                                if !is_marker_field(field, marker) {
                                    push(&mut copied.fields, copy.field(field)?, self.budget)?;
                                }
                            }
                        }
                        push(&mut merged.properties, copied, self.budget)?;
                        push(&mut path_opinions, None, self.budget)?;
                        index
                    }
                    std::collections::hash_map::Entry::Occupied(mut entry) => {
                        let (index, default_strength) = entry.get_mut();
                        let index = *index;
                        *default_strength = default_strength.or(authored_default);
                        let output = &mut merged.properties[index];
                        if marker.is_none() && output.value.is_none() {
                            output.value = copy.property_value(property)?;
                        }
                        for field in &property.fields {
                            self.context.check_cancelled()?;
                            if marker.is_some_and(|m| is_marker_field(field, m)) {
                                continue;
                            }
                            if !output
                                .fields
                                .iter()
                                .any(|authored| authored.name == field.name)
                            {
                                push(&mut output.fields, copy.field(field)?, self.budget)?;
                            }
                        }
                        index
                    }
                };
                if let Some(marker) = marker {
                    // Compose lists after remapping each target relative to
                    // its author, so list edits compare paths in the same namespace.
                    for operation in list::OPERATIONS.into_iter().rev() {
                        let Some(value) = path_list_value(property, marker, operation) else {
                            continue;
                        };
                        let raw = list::items(value);
                        let mut paths = self
                            .budget
                            .array(raw.len(), "OpenUSD composed property targets")?;
                        for item in raw {
                            self.context.check_cancelled()?;
                            let Value::Path(path) = item else {
                                return Err(invalid(
                                    "USD relationship or connection target must be a path",
                                ));
                            };
                            let path = if copy.trail.is_none()
                                && !path.is_empty()
                                && !path.starts_with('/')
                            {
                                Cow::Owned(copy::absolute_path(
                                    copy.author_path.expect("a property has an author prim"),
                                    path,
                                    self.context,
                                )?)
                            } else {
                                copy.path(path)?
                            };
                            paths.push(Some(path));
                        }
                        let slot = path_opinions[index].get_or_insert_with(Vec::new);
                        push(slot, (operation, paths), self.budget)?;
                    }
                }
            }
        }
        for (property, opinions) in merged.properties.iter_mut().zip(path_opinions) {
            self.context.check_cancelled()?;
            if let Some(opinions) = opinions {
                property.value = Some(list::compose_paths(opinions, self.budget, self.context)?);
            }
        }
        let schemas = self.list(sites, &["apiSchemas"], |item| {
            self.item(item)
                .text()
                .ok_or_else(|| invalid("apiSchemas entries must be tokens"))
        })?;
        if !schemas.is_empty() {
            let mut tokens = self
                .budget
                .array(schemas.len(), "OpenUSD applied schemas")?;
            let copy = self.copier(None);
            for item in schemas {
                self.context.check_cancelled()?;
                let token = self
                    .item(item)
                    .text()
                    .ok_or_else(|| invalid("apiSchemas entries must be tokens"))?;
                tokens.push(Value::Text(copy.name(token)?));
            }
            push(
                &mut merged.fields,
                Field {
                    name: Cow::Borrowed("apiSchemas"),
                    value: Value::Array(tokens),
                    operation: None,
                },
                self.budget,
            )?;
        }
        Ok(merged)
    }
}

pub(super) fn has_path_edits(property: &Property<'_>) -> bool {
    property.path_list_field().is_some_and(|marker| {
        property
            .fields
            .iter()
            .any(|field| is_marker_field(field, marker))
    })
}

fn is_marker_field(field: &Field<'_>, marker: &str) -> bool {
    field.name == marker && field.operation.is_some()
}

fn path_list_value<'a, 'data>(
    property: &'a Property<'data>,
    marker: &str,
    operation: Option<ListOp>,
) -> Option<&'a Value<'data>> {
    if operation.is_none() {
        return property.value.as_ref();
    }
    property
        .fields
        .iter()
        .rev()
        .find(|field| field.name == marker && field.operation == operation)
        .map(|field| &field.value)
}
