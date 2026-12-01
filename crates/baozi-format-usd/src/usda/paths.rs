use std::{borrow::Cow, mem};

use baozi_import::{ByteReservation, DecodeBudget, ImportContext, ImportError};

use crate::layer::{
    Field, ListOp, Name, Prim, Property, Value,
    paths::{self, PathEdits, checkpoint},
    push,
};

use super::MAX_PRIM_DEPTH;

pub(super) fn merge_properties<'a>(
    prims: &mut [Prim<'a>],
    index: usize,
    outer: Option<&PrimPath<'_, 'a>>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let (ancestors, prims) = prims.split_at_mut(index);
    let prim = &mut prims[0];
    let properties = &mut prim.properties;
    let mut count = 0;
    for (row, property) in properties.iter().enumerate() {
        checkpoint(row, ctx)?;
        count += usize::from(path_field(property).is_some());
    }
    if count < 2 {
        return Ok(());
    }

    // Link the statements for each path field in authored order without changing the order
    // of unrelated properties. The table borrows names only during this read-only pass.
    let (mut latest, reservation) = paths::lookup(count, ctx)?;
    let (mut next, _next) =
        paths::scratch(properties.len(), "USDA repeated path property rows", ctx)?;
    let mut repeated = false;
    for (row, property) in properties.iter().enumerate() {
        checkpoint(row, ctx)?;
        next.push(None);
        if path_field(property).is_some()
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

    let mut owner = OwnerPath {
        path: PrimPath {
            ancestors,
            name: &prim.name,
            parent: prim.parent,
            outer,
        },
        anchor: None,
    };
    let mut write = 0;
    for (index, following) in next.iter().enumerate() {
        checkpoint(index, ctx)?;
        if properties[index].name.is_empty() {
            continue;
        }
        if following.is_some() {
            let field = path_field(&properties[index]).expect("linked path property");
            let mut opinions = Opinions::default();
            let mut fields = Vec::new();
            let mut current = Some(index);
            while let Some(row) = current {
                let property = &mut properties[row];
                ctx.check_cancelled()?;
                let mut authored_fields = mem::take(&mut property.fields);
                let operation = take_operation(&mut authored_fields, field);
                opinions.set(operation, property.value.take());
                if fields.is_empty() {
                    fields = authored_fields;
                } else {
                    for (i, item) in authored_fields.into_iter().enumerate() {
                        checkpoint(i, ctx)?;
                        push(&mut fields, item, budget)?;
                    }
                }
                if row != index {
                    property.name = Cow::Borrowed("");
                }
                current = next[row];
            }
            let (value, operation) = opinions.finish(&mut owner, budget, ctx)?;
            if let Some(operation) = operation {
                push(
                    &mut fields,
                    Field {
                        name: Cow::Borrowed(field),
                        value: Value::None,
                        operation: Some(operation),
                    },
                    budget,
                )?;
            }
            properties[index].value = value;
            properties[index].fields = fields;
        }
        properties.swap(write, index);
        write += 1;
    }
    properties.truncate(write);
    Ok(())
}

fn path_field(property: &Property<'_>) -> Option<&'static str> {
    if property.type_name == "rel" && !property.name.ends_with(".default") {
        Some("targetPaths")
    } else if property.name.ends_with(".connect") {
        Some("connectionPaths")
    } else {
        None
    }
}

fn take_operation(fields: &mut Vec<Field<'_>>, name: &str) -> Option<ListOp> {
    let marker = fields.last()?;
    if marker.name == name && matches!(marker.value, Value::None) && marker.operation.is_some() {
        fields.pop()?.operation
    } else {
        None
    }
}

#[derive(Default)]
struct Opinions<'a> {
    explicit: Option<Value<'a>>,
    added: Option<Value<'a>>,
    prepended: Option<Value<'a>>,
    appended: Option<Value<'a>>,
    deleted: Option<Value<'a>>,
    ordered: Option<Value<'a>>,
}

impl<'a> Opinions<'a> {
    fn set(&mut self, operation: Option<ListOp>, value: Option<Value<'a>>) {
        let Some(value) = value else {
            return;
        };
        // A declaration without an assignment leaves targets untouched. An explicit opinion
        // replaces all edits, and the next list edit replaces an explicit opinion.
        let slot = match operation {
            Some(operation) => {
                self.explicit = None;
                match operation {
                    ListOp::Add => &mut self.added,
                    ListOp::Prepend => &mut self.prepended,
                    ListOp::Append => &mut self.appended,
                    ListOp::Delete => &mut self.deleted,
                    ListOp::Reorder => &mut self.ordered,
                }
            }
            None => {
                *self = Self::default();
                &mut self.explicit
            }
        };
        *slot = Some(value);
    }

    fn finish(
        mut self,
        owner: &mut OwnerPath<'_, 'a>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<(Option<Value<'a>>, Option<ListOp>), ImportError> {
        {
            let edits = [
                (&mut self.added, ListOp::Add),
                (&mut self.prepended, ListOp::Prepend),
                (&mut self.appended, ListOp::Append),
                (&mut self.deleted, ListOp::Delete),
                (&mut self.ordered, ListOp::Reorder),
            ];
            let mut operations = edits.into_iter().filter(|(value, _)| value.is_some());
            let Some((first, operation)) = operations.next() else {
                return Ok((self.explicit, None));
            };
            if operations.next().is_none() {
                return Ok((first.take(), Some(operation)));
            }
        }

        let [added, prepended, appended, ordered] = [
            &mut self.added,
            &mut self.prepended,
            &mut self.appended,
            &mut self.ordered,
        ];
        for value in [&mut *added, &mut *prepended, &mut *appended, &mut *ordered]
            .into_iter()
            .flatten()
        {
            let rows = match value {
                Value::Array(rows) => rows,
                value @ Value::Path(_) => std::slice::from_mut(value),
                _ => continue,
            };
            for (row, value) in rows.iter_mut().enumerate() {
                checkpoint(row, ctx)?;
                let Value::Path(path) = value else {
                    unreachable!("USDA path literal");
                };
                owner.make_absolute(path, ctx)?;
            }
        }
        let value = paths::combine(
            PathEdits {
                added: path_rows(added),
                prepended: path_rows(prepended),
                appended: path_rows(appended),
                ordered: path_rows(ordered),
            },
            |value| value.text().expect("USDA path literal"),
            |value| match value {
                Value::Path(Cow::Borrowed(path)) => Ok(Value::Path(Cow::Borrowed(path))),
                Value::Path(Cow::Owned(path)) => Ok(Value::Path(store_path(&[path], ctx)?)),
                _ => unreachable!("USDA path literal"),
            },
            budget,
            ctx,
        )?;
        Ok((Some(value), None))
    }
}

fn path_rows<'rows, 'a>(value: &'rows Option<Value<'a>>) -> &'rows [Value<'a>] {
    match value {
        Some(Value::Array(rows)) => rows,
        Some(value @ Value::Path(_)) => std::slice::from_ref(value),
        _ => &[],
    }
}

pub(super) struct PrimPath<'p, 'a> {
    pub(super) ancestors: &'p [Prim<'a>],
    pub(super) name: &'p str,
    pub(super) parent: Option<usize>,
    pub(super) outer: Option<&'p Self>,
}

struct OwnerPath<'p, 'a> {
    path: PrimPath<'p, 'a>,
    anchor: Option<(String, ByteReservation)>,
}

impl OwnerPath<'_, '_> {
    fn make_absolute(
        &mut self,
        path: &mut Name<'_>,
        ctx: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if path.is_empty() || path.starts_with('/') {
            return Ok(());
        }
        for block in path.as_bytes().chunks(4096) {
            ctx.check_cancelled()?;
            if block.iter().any(|byte| matches!(byte, b'[' | b'{')) {
                return Ok(());
            }
        }
        let mut suffix = path.strip_prefix("./").unwrap_or(path);
        if self.anchor.is_none() {
            self.anchor = Some(self.build_anchor(ctx)?);
        }
        let mut anchor = self.anchor.as_ref().expect("USDA path anchor").0.as_str();
        while let Some(rest) = suffix
            .strip_prefix("../")
            .or((suffix == "..").then_some(""))
        {
            let Some((parent, _)) = anchor.rsplit_once('/') else {
                return Ok(());
            };
            anchor = parent;
            suffix = rest;
        }
        if suffix == "." {
            suffix = "";
        }
        let separator = if !anchor.is_empty() && (suffix.is_empty() || suffix.starts_with('.')) {
            ""
        } else {
            "/"
        };
        *path = store_path(&[anchor, separator, suffix], ctx)?;
        Ok(())
    }

    fn build_anchor(
        &self,
        ctx: &ImportContext<'_>,
    ) -> Result<(String, ByteReservation), ImportError> {
        let mut names = [""; MAX_PRIM_DEPTH];
        let mut count = 0;
        for path in std::iter::successors(Some(&self.path), |path| path.outer) {
            if !path.name.is_empty() {
                names[count] = path.name;
                count += 1;
            }
            let mut parent = path.parent;
            while let Some(row) = parent {
                let prim = &path.ancestors[row];
                if !prim.name.is_empty() {
                    names[count] = &prim.name;
                    count += 1;
                }
                parent = prim.parent;
            }
        }
        let length = names[..count].iter().map(|name| name.len() + 1).sum();
        let (mut anchor, reservation) = allocate_path(length, ctx)?;
        for name in names[..count].iter().rev() {
            ctx.check_cancelled()?;
            anchor.push('/');
            anchor.push_str(name);
        }
        Ok((anchor, reservation))
    }
}

fn store_path<'a>(parts: &[&str], ctx: &ImportContext<'_>) -> Result<Name<'a>, ImportError> {
    let length = parts
        .iter()
        .try_fold(0usize, |length, part| length.checked_add(part.len()))
        .ok_or_else(|| ImportError::invalid_data("USDA property path length overflow"))?;
    let (mut path, reservation) = allocate_path(length, ctx)?;
    for mut part in parts.iter().copied() {
        while !part.is_empty() {
            ctx.check_cancelled()?;
            let mut end = part.len().min(4096);
            while !part.is_char_boundary(end) {
                end -= 1;
            }
            let (chunk, rest) = part.split_at(end);
            path.push_str(chunk);
            part = rest;
        }
    }
    reservation.commit();
    Ok(Cow::Owned(path))
}

fn allocate_path(
    length: usize,
    ctx: &ImportContext<'_>,
) -> Result<(String, ByteReservation), ImportError> {
    const RESOURCE: &str = "USDA property path text";
    let reservation = ctx.reserve_bytes(RESOURCE, length as u64)?;
    let mut path = String::new();
    path.try_reserve_exact(length)
        .map_err(|_| ImportError::allocation(RESOURCE, length))?;
    Ok((path, reservation))
}
