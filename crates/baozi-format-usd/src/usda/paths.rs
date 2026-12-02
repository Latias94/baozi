use std::{borrow::Cow, mem};

use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::layer::{
    Field, ListOp, Property, Value,
    paths::{self, checkpoint},
    push,
};

pub(super) fn merge_properties<'a>(
    properties: &mut Vec<Property<'a>>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut count = 0;
    for (row, property) in properties.iter().enumerate() {
        checkpoint(row, ctx)?;
        count += usize::from(property.path_list_field().is_some());
    }
    if count < 2 {
        return Ok(());
    }

    let (mut latest, reservation) = paths::lookup(count, ctx)?;
    let (mut next, _rows) =
        paths::scratch(properties.len(), "USDA repeated path property rows", ctx)?;
    let mut repeated = false;
    for (row, property) in properties.iter().enumerate() {
        checkpoint(row, ctx)?;
        next.push(None);
        if property.path_list_field().is_some()
            && let Some(previous) = latest.insert(property.name.as_ref(), row)
        {
            next[previous] = Some(row);
            repeated = true;
        }
    }
    drop(latest);
    drop(reservation);
    if !repeated {
        return Ok(());
    }

    let mut write = 0;
    for (index, following) in next.iter().enumerate() {
        checkpoint(index, ctx)?;
        if properties[index].name.is_empty() {
            continue;
        }
        if following.is_some() {
            let marker = properties[index]
                .path_list_field()
                .expect("linked path property");
            let mut opinions = Opinions::default();
            let mut fields = Vec::new();
            let mut current = Some(index);
            while let Some(row) = current {
                ctx.check_cancelled()?;
                let property = &mut properties[row];
                let mut metadata = mem::take(&mut property.fields);
                if metadata
                    .last()
                    .is_some_and(|field| field.name == marker && field.operation.is_some())
                {
                    opinions.edit(metadata.pop().expect("authored path edit"));
                } else if let Some(value) = property.value.take() {
                    opinions = Opinions {
                        explicit: Some(value),
                        ..Opinions::default()
                    };
                }
                if fields.is_empty() {
                    fields = metadata;
                } else {
                    for (row, field) in metadata.into_iter().enumerate() {
                        checkpoint(row, ctx)?;
                        push(&mut fields, field, budget)?;
                    }
                }
                if row != index {
                    property.name = Cow::Borrowed("");
                }
                current = next[row];
            }
            for field in opinions.edits.into_iter().flatten() {
                push(&mut fields, field, budget)?;
            }
            properties[index].value = opinions.explicit;
            properties[index].fields = fields;
        }
        properties.swap(write, index);
        write += 1;
    }
    properties.truncate(write);
    Ok(())
}

#[derive(Default)]
struct Opinions<'a> {
    explicit: Option<Value<'a>>,
    edits: [Option<Field<'a>>; 5],
}

impl<'a> Opinions<'a> {
    fn edit(&mut self, field: Field<'a>) {
        self.explicit = None;
        let slot = match field.operation.expect("authored path edit") {
            ListOp::Delete => 0,
            ListOp::Add => 1,
            ListOp::Prepend => 2,
            ListOp::Append => 3,
            ListOp::Reorder => 4,
        };
        self.edits[slot] = Some(field);
    }
}
