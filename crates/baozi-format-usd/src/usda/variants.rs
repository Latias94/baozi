use std::{borrow::Cow, collections::HashSet, mem::size_of, ops::Range};

use baozi_import::util::alloc::try_reserve_set;
use baozi_import::{ImportContext, ImportError, ImportLimits};

use crate::layer::{Field, Layer, ListOp, Value};

use super::{
    MAX_NESTING, Parser,
    lexer::{Kind, Token},
};

#[derive(Clone, Copy)]
pub(super) struct Selection {
    sets: usize,
    variants: usize,
}

impl Selection {
    pub(super) fn find(
        fields: &[Field<'_>],
        ctx: &ImportContext<'_>,
    ) -> Result<Option<Self>, ImportError> {
        let mut sets = None;
        let mut variants = None;
        for (index, field) in fields.iter().enumerate() {
            checkpoint(index, ctx)?;
            let slot = match (field.name.as_ref(), field.operation) {
                ("variantSets", None | Some(ListOp::Add | ListOp::Append | ListOp::Prepend)) => {
                    &mut sets
                }
                ("variants", None) => &mut variants,
                ("variantSets" | "variants", _) => return Ok(None),
                ("references" | "payload" | "inherits" | "specializes" | "relocates", _) => {
                    // Other authored composition on this prim can change its effective namespace.
                    if !matches!(field.value, Value::None)
                        && field.value.sequence().is_none_or(|items| !items.is_empty())
                    {
                        return Ok(None);
                    }
                    continue;
                }
                _ => continue,
            };
            if slot.replace(index).is_some() {
                return Ok(None);
            }
        }
        Ok(match (sets, variants) {
            (Some(sets), Some(variants)) => Some(Self { sets, variants }),
            _ => None,
        })
    }

    pub(super) fn choice<'a>(&self, fields: &'a [Field<'_>]) -> Option<(&'a str, &'a str)> {
        let set = match &fields[self.sets].value {
            Value::Text(name) => name,
            Value::Array(names) => {
                let [Value::Text(name)] = names.as_slice() else {
                    return None;
                };
                name
            }
            _ => return None,
        };
        let Value::Dictionary(variants) = &fields[self.variants].value else {
            return None;
        };
        let [(Value::Text(key), Value::Text(chosen))] = variants.as_slice() else {
            return None;
        };
        (set == key && !chosen.is_empty()).then_some((set, chosen))
    }
}

impl<'a> Parser<'a, '_, '_> {
    pub(super) fn variant_set(
        &mut self,
        choice: Option<(&str, &str)>,
    ) -> Result<(Field<'a>, Option<Range<usize>>), ImportError> {
        let name = self.string()?;
        let choice = choice
            .filter(|(set, _)| *set == name)
            .map(|(_, chosen)| chosen);
        self.expect(b'=')?;
        self.expect(b'{')?;
        let mut body = None;
        let mut found = false;
        while !self.eat(b'}')? {
            let label = self.expect_string()?;
            let selected = if let Some(choice) = choice {
                self.lex.text(label)? == choice
            } else {
                false
            };
            let has_metadata = if self.eat(b'(')? {
                let has_metadata = self.token.kind != Kind::Punct(b')');
                self.skip_body(b')')?;
                has_metadata
            } else {
                false
            };
            let start = self.expect(b'{')?.end;
            let end = self.skip_body(b'}')?.end;
            if selected {
                body = (!found && !has_metadata).then_some(start..end);
                found = true;
            }
        }
        let marker = Field {
            name: Cow::Borrowed("variantSet"),
            value: Value::Text(name),
            operation: None,
        };
        Ok((marker, body))
    }

    pub(super) fn apply_variant(
        &self,
        layer: &mut Layer<'a>,
        parent: usize,
        depth: usize,
        selection: Selection,
        marker: usize,
        range: Range<usize>,
    ) -> Result<(), ImportError> {
        let mut lex = self.lex.subrange(range.start, range.end);
        let token = lex.next()?;
        let mut variant = Parser {
            lex,
            token,
            budget: self.budget,
            ctx: self.ctx,
        };
        let first_prim = layer.prims.len();
        let first_field = layer.prims[parent].fields.len();
        let first_property = layer.prims[parent].properties.len();
        // Replay the selected body after all stronger local opinions are known, while this
        // prim's subtree is still at the end of the preorder.
        variant.prim_body(layer, parent, depth, None)?;
        if layer.prims[parent].fields.len() != first_field
            || overlaps(layer, parent, first_prim, first_property, self.ctx)?
        {
            layer.prims.truncate(first_prim);
            layer.prims[parent].properties.truncate(first_property);
            layer.prims[parent].fields.truncate(first_field);
        } else {
            order_children(layer, parent, first_prim, self.ctx)?;
            let fields = &mut layer.prims[parent].fields;
            let mut write = 0;
            for read in 0..fields.len() {
                checkpoint(read, self.ctx)?;
                if ![selection.sets, selection.variants, marker].contains(&read) {
                    fields.swap(write, read);
                    write += 1;
                }
            }
            fields.truncate(write);
        }
        Ok(())
    }

    fn skip_body(&mut self, end: u8) -> Result<Token, ImportError> {
        let mut closers = [end; MAX_NESTING];
        let mut depth = 1;
        loop {
            let token = self.advance()?;
            match token.kind {
                Kind::Punct(byte @ (b'(' | b'[' | b'{')) => {
                    ImportLimits::check_count("USDA variant nesting", depth + 1, MAX_NESTING)?;
                    closers[depth] = match byte {
                        b'(' => b')',
                        b'[' => b']',
                        _ => b'}',
                    };
                    depth += 1;
                }
                Kind::Punct(byte @ (b')' | b']' | b'}')) if closers[depth - 1] == byte => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(token);
                    }
                }
                Kind::Punct(b')' | b']' | b'}') | Kind::End => {
                    return Err(token.invalid("invalid USDA variant body delimiter"));
                }
                _ => {}
            }
        }
    }
}

fn overlaps(
    layer: &Layer<'_>,
    parent: usize,
    first_prim: usize,
    first_property: usize,
    ctx: &ImportContext<'_>,
) -> Result<bool, ImportError> {
    let properties = &layer.prims[parent].properties;
    let (local, selected) = properties.split_at(first_property);
    let check_properties = !local.is_empty() && !selected.is_empty();
    let new_prims = &layer.prims[first_prim..];
    let check_children = first_prim > parent + 1 && !new_prims.is_empty();
    if !check_properties && !check_children {
        return Ok(false);
    }

    let count = if check_properties { selected.len() } else { 0 };
    let count = count
        .checked_add(if check_children { new_prims.len() } else { 0 })
        .ok_or_else(|| ImportError::invalid_data("USDA variant opinion count overflow"))?;
    const RESOURCE: &str = "USDA variant opinion lookup";
    // Include vacant buckets, control bytes and their trailing group.
    let bytes = count
        .max(4)
        .checked_mul(2 * (size_of::<(bool, &str)>() + 1))
        .and_then(|bytes| bytes.checked_add(32))
        .ok_or_else(|| ImportError::invalid_data("USDA variant lookup size overflow"))?;
    let _scratch = ctx.reserve_bytes(RESOURCE, bytes as u64)?;
    let mut names = HashSet::new();
    try_reserve_set(&mut names, count, RESOURCE)?;
    if check_properties {
        for (i, property) in selected.iter().enumerate() {
            checkpoint(i, ctx)?;
            names.insert((false, base_property(&property.name)));
        }
        for (i, property) in local.iter().enumerate() {
            checkpoint(i, ctx)?;
            if names.contains(&(false, base_property(&property.name))) {
                return Ok(true);
            }
        }
    }
    if check_children {
        for (i, prim) in new_prims.iter().enumerate() {
            checkpoint(i, ctx)?;
            if prim.parent == Some(parent) {
                names.insert((true, prim.name.as_ref()));
            }
        }
        for (i, prim) in layer.prims[parent + 1..first_prim].iter().enumerate() {
            checkpoint(i, ctx)?;
            if prim.parent == Some(parent) && names.contains(&(true, prim.name.as_ref())) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn order_children(
    layer: &mut Layer<'_>,
    parent: usize,
    first_selected: usize,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let local_count = first_selected - (parent + 1);
    let selected_count = layer.prims.len() - first_selected;
    if local_count == 0 || selected_count == 0 {
        return Ok(());
    }

    // Weaker children come first in USD's composed child order. Both ranges
    // are complete subtrees, so only descendant parent indices move with them.
    let children = &mut layer.prims[parent + 1..];
    for (index, prim) in children.iter_mut().enumerate() {
        checkpoint(index, ctx)?;
        if let Some(ancestor) = prim.parent.as_mut().filter(|ancestor| **ancestor != parent) {
            if index < local_count {
                *ancestor += selected_count;
            } else {
                *ancestor -= local_count;
            }
        }
    }
    let (local, selected) = children.split_at_mut(local_count);
    reverse(local, ctx)?;
    reverse(selected, ctx)?;
    reverse(children, ctx)
}

fn reverse<T>(items: &mut [T], ctx: &ImportContext<'_>) -> Result<(), ImportError> {
    for index in 0..items.len() / 2 {
        checkpoint(index, ctx)?;
        items.swap(index, items.len() - 1 - index);
    }
    Ok(())
}

fn base_property(name: &str) -> &str {
    name.split_once('.').map_or(name, |(base, _)| base)
}

fn checkpoint(index: usize, ctx: &ImportContext<'_>) -> Result<(), ImportError> {
    if index.is_multiple_of(1024) {
        ctx.check_cancelled()?;
    }
    Ok(())
}
