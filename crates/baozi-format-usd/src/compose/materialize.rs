use std::borrow::Cow;

use baozi_import::ImportError;

use crate::{
    invalid,
    layer::{Field, ListOp, Name, Prim, Property, Specifier, Value, push},
};

use super::{Composer, Site, composition_field, list, owned, unsupported_field};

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
        let (mut property_names, _properties) = list::map(property_count, self.context)?;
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
        for &site in sites {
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
                    && field_names.insert(field.name.as_ref(), ()).is_none()
                {
                    push(&mut merged.fields, copy.field(field)?, self.budget)?;
                }
            }
            for property in &prim.properties {
                self.context.check_cancelled()?;
                let marker = path_list_marker(property);
                let index = match property_names.entry(property.name.as_ref()) {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let index = merged.properties.len();
                        entry.insert(index);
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
                    std::collections::hash_map::Entry::Occupied(entry) => {
                        let index = *entry.get();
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
                if let Some(marker) = marker
                    && let Some(value) = &property.value
                {
                    let operation = path_list_op(property, marker);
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
                        paths.push(Some(copy.path(path)?));
                    }
                    let slot = path_opinions[index].get_or_insert_with(Vec::new);
                    push(slot, (operation, paths), self.budget)?;
                }
            }
        }
        for (property, opinions) in merged.properties.iter_mut().zip(path_opinions) {
            self.context.check_cancelled()?;
            if let Some(opinions) = opinions {
                property.value = Some(list::compose_paths(opinions, self.budget, self.context)?);
            }
        }
        Ok(merged)
    }
}

fn path_list_marker(property: &Property<'_>) -> Option<&'static str> {
    if property.type_name == "rel" && !property.name.ends_with(".default") {
        Some("targetPaths")
    } else if property.name.ends_with(".connect") {
        Some("connectionPaths")
    } else {
        None
    }
}

fn is_marker_field(field: &Field<'_>, marker: &str) -> bool {
    field.name == marker && matches!(field.value, Value::None) && field.operation.is_some()
}

fn path_list_op(property: &Property<'_>, marker: &str) -> Option<ListOp> {
    property.fields.iter().rev().find_map(|field| {
        is_marker_field(field, marker)
            .then_some(field.operation)
            .flatten()
    })
}
