//! Crate sections and the namespace encoded by the PATHS and SPECS tables.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use baozi_import::{
    ByteReservation, DecodeBudget, ImportContext, ImportError, ImportLimits, try_reserve_map,
    try_reserve_set,
};

use crate::layer::{Field, Layer, ListOp, Name, Prim, Property, Specifier, Value, push};

use super::compression::{exact, integers};
use super::values::{Rep, Values};
use super::{
    BYTE_STEP, Reader, Scratch, append_text, checkpoint, hash_bytes, invalid, owned_name, size,
};

const BOOT: usize = 88;
const SECTION_NAMES: [&str; 6] = ["TOKENS", "STRINGS", "FIELDS", "FIELDSETS", "PATHS", "SPECS"];
const FIELD_END: u32 = u32::MAX;

pub(super) struct Sections<'a>([&'a [u8]; SECTION_NAMES.len()]);

impl<'a> Sections<'a> {
    pub(super) fn read(
        bytes: &'a [u8],
        ctx: &ImportContext<'_>,
    ) -> Result<(Self, &'a [u8]), ImportError> {
        let mut boot = Reader::new(
            bytes
                .get(..BOOT)
                .ok_or_else(|| invalid("truncated USDC bootstrap"))?,
        );
        if boot.take(8)? != b"PXR-USDC" {
            return Err(invalid("missing PXR-USDC signature"));
        }
        if boot.take(3)? != [0, 8, 0] {
            return Err(invalid("unsupported USDC version (expected 0.8.0)"));
        }
        if boot.take(5)? != [0; 5] {
            return Err(invalid("invalid USDC reserved version bytes"));
        }
        let toc_start = boot.count()?;
        if toc_start < BOOT {
            return Err(invalid("USDC TOC overlaps the bootstrap"));
        }
        let mut toc = Reader::new(
            bytes
                .get(toc_start..)
                .ok_or_else(|| invalid("USDC TOC is outside the layer"))?,
        );
        let count = toc.count()?;
        let table_bytes = size(count, 32)?;
        // An in-place Pixar save can leave bytes after the current TOC.
        let mut toc = Reader::new(toc.take(table_bytes)?);
        let mut records = Scratch::new(count, "USDC TOC records", ctx)?;
        let mut names = HashSet::new();
        let _names = ctx.reserve_bytes("USDC TOC names", hash_bytes::<&str>(count)?)?;
        try_reserve_set(&mut names, count, "USDC TOC names")?;
        let mut sections = [None; SECTION_NAMES.len()];
        for row in 0..count {
            checkpoint(ctx, row)?;
            let raw_name = toc.take(16)?;
            let name_end = raw_name
                .iter()
                .position(|&b| b == 0)
                .ok_or_else(|| invalid("unterminated USDC section name"))?;
            let name = std::str::from_utf8(&raw_name[..name_end])
                .map_err(|_| invalid("invalid USDC section name"))?;
            if name.is_empty() || !names.insert(name) {
                return Err(invalid("empty or duplicate USDC section name"));
            }
            let start = toc.count()?;
            let length = toc.count()?;
            let end = start
                .checked_add(length)
                .filter(|&end| start >= BOOT && end <= toc_start)
                .ok_or_else(|| invalid("USDC section is outside the data area"))?;
            records.rows.push(start..end);
            if let Some(index) = SECTION_NAMES.iter().position(|&known| known == name) {
                sections[index] = Some(&bytes[start..end]);
            }
        }
        let [
            Some(tokens),
            Some(strings),
            Some(fields),
            Some(sets),
            Some(paths),
            Some(specs),
        ] = sections
        else {
            return Err(invalid("USDC is missing a structural section"));
        };
        records
            .rows
            .sort_unstable_by_key(|span| (span.start, span.end));
        let mut previous_end = BOOT;
        for (row, span) in records.rows.iter().enumerate() {
            checkpoint(ctx, row)?;
            if span.start < previous_end {
                return Err(invalid("overlapping USDC sections"));
            }
            previous_end = span.end;
        }
        Ok((
            Self([tokens, strings, fields, sets, paths, specs]),
            &bytes[..records.rows[0].start],
        ))
    }
}

struct Tokens {
    bytes: Scratch<u8>,
    ranges: Scratch<Range<usize>>,
}

impl Tokens {
    fn read(section: &[u8], ctx: &ImportContext<'_>) -> Result<Self, ImportError> {
        let mut reader = Reader::new(section);
        let count = reader.count()?;
        let length = reader.count()?;
        if count > length {
            return Err(invalid(
                "USDC token count exceeds the terminated byte count",
            ));
        }
        let bytes = exact(&mut reader, length, ctx)?;
        reader.finish()?;
        let mut ranges = Scratch::new(count, "USDC token ranges", ctx)?;
        let mut names = HashSet::new();
        let _names = ctx.reserve_bytes("USDC unique tokens", hash_bytes::<&str>(count)?)?;
        try_reserve_set(&mut names, count, "USDC unique tokens")?;
        let mut start = 0;
        for (block, chunk) in bytes.rows.chunks(BYTE_STEP).enumerate() {
            ctx.check_cancelled()?;
            for (at, &byte) in chunk.iter().enumerate() {
                if byte != 0 {
                    continue;
                }
                if ranges.rows.len() == count {
                    return Err(invalid("USDC TOKENS has more than the declared count"));
                }
                let end = block * BYTE_STEP + at;
                let text = std::str::from_utf8(&bytes.rows[start..end])
                    .map_err(|_| invalid("invalid UTF-8 in USDC TOKENS"))?;
                if !names.insert(text) {
                    return Err(invalid("duplicate token in USDC TOKENS"));
                }
                ranges.rows.push(start..end);
                start = end + 1;
            }
        }
        if ranges.rows.len() != count || start != length {
            return Err(invalid("USDC token count or termination does not match"));
        }
        Ok(Self { bytes, ranges })
    }

    fn get(&self, index: u32) -> Result<&str, ImportError> {
        let range = self
            .ranges
            .rows
            .get(index as usize)
            .ok_or_else(|| invalid("USDC token index out of bounds"))?;
        std::str::from_utf8(&self.bytes.rows[range.clone()])
            .map_err(|_| invalid("invalid UTF-8 in USDC TOKENS"))
    }
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum PathKind {
    Root,
    Prim,
    Property,
    VariantSet,
    Variant,
    Target,
}

#[derive(Clone, Copy)]
struct Path {
    parent: Option<u32>,
    token: u32,
    kind: PathKind,
    in_variant: bool,
}

type PathKey = (Option<u32>, u32, PathKind);

struct Paths {
    order: Scratch<u32>,
    lookup: Scratch<Option<Path>>,
    identities: HashMap<PathKey, u32>,
    _identity_charge: ByteReservation,
    variant_count: usize,
}

#[derive(Clone, Copy)]
struct Branch {
    parent: Option<u32>,
    end: usize,
    depth: usize,
}

impl Paths {
    fn read(section: &[u8], tokens: &Tokens, ctx: &ImportContext<'_>) -> Result<Self, ImportError> {
        let mut reader = Reader::new(section);
        let count = reader.count()?;
        let encoded = reader.count()?;
        // Pixar omits the empty SdfPath from the stream but keeps its slot in the path table.
        if count < encoded || count - encoded > 1 {
            return Err(invalid("invalid USDC PATHS table and encoded counts"));
        }
        let order = integers::<u32>(&mut reader, encoded, ctx)?;
        let elements = integers::<u32>(&mut reader, encoded, ctx)?;
        let jumps = integers::<u32>(&mut reader, encoded, ctx)?;
        reader.finish()?;
        let mut lookup = Scratch::filled(count, None::<Path>, "USDC path index", ctx)?;
        let depth_limit = ctx.limits().max_depth.saturating_add(2);
        let mut branches = Scratch::new(
            encoded.min(depth_limit.saturating_add(1)),
            "USDC path stack",
            ctx,
        )?;
        let mut identities = HashMap::new();
        let identity_charge = ctx.reserve_bytes(
            "USDC path identities",
            hash_bytes::<(PathKey, u32)>(encoded)?,
        )?;
        try_reserve_map(&mut identities, encoded, "USDC path identities")?;
        let mut variant_count = 0;
        if encoded != 0 {
            branches.rows.push(Branch {
                parent: None,
                end: encoded,
                depth: 0,
            });
        }
        for (i, ((&slot, &element), &jump)) in order
            .rows
            .iter()
            .zip(&elements.rows)
            .zip(&jumps.rows)
            .enumerate()
        {
            checkpoint(ctx, i)?;
            let branch = *branches
                .rows
                .last()
                .ok_or_else(|| invalid("unreachable row in USDC PATHS"))?;
            ImportLimits::check_count("USDC path depth", branch.depth, depth_limit)?;
            let property = (element as i32).is_negative();
            let token = (element as i32).unsigned_abs();
            let element = tokens.get(token)?;
            let (kind, in_variant) = match branch.parent {
                None if !property && element.is_empty() => (PathKind::Root, false),
                None => return Err(invalid("invalid USDC root path")),
                Some(parent) => {
                    let parent = lookup.rows[parent as usize]
                        .ok_or_else(|| invalid("missing parent in USDC PATHS"))?;
                    let kind = path_kind(parent.kind, element, property, ctx)?;
                    (
                        kind,
                        parent.in_variant
                            || matches!(kind, PathKind::VariantSet | PathKind::Variant),
                    )
                }
            };
            if kind == PathKind::Prim {
                ImportLimits::check_count(
                    "USDC prim path depth",
                    branch.depth,
                    ctx.limits().max_depth,
                )?;
            }
            if matches!(kind, PathKind::VariantSet | PathKind::Variant) {
                variant_count += 1;
            }
            if identities
                .insert((branch.parent, token, kind), slot)
                .is_some()
            {
                return Err(invalid("duplicate USDC namespace path"));
            }
            let item = lookup
                .rows
                .get_mut(slot as usize)
                .ok_or_else(|| invalid("USDC path index out of bounds"))?;
            if item.is_some() {
                return Err(invalid("duplicate index in USDC PATHS"));
            }
            *item = Some(Path {
                parent: branch.parent,
                token,
                kind,
                in_variant,
            });

            let jump = jump as i32;
            let next = i + 1;
            if branch.parent.is_none() && !matches!(jump, -2 | -1) {
                return Err(invalid("USDC PATHS contains multiple root paths"));
            }
            match jump {
                -2 if next == branch.end => {
                    branches.rows.pop();
                }
                0 if next < branch.end => {}
                -1 if next < branch.end => {
                    branches.rows.pop();
                    branches.rows.push(Branch {
                        parent: Some(slot),
                        end: branch.end,
                        depth: branch.depth + 1,
                    });
                }
                2.. => {
                    let sibling = i
                        .checked_add(jump as usize)
                        .filter(|&at| at < branch.end)
                        .ok_or_else(|| invalid("USDC sibling jump escapes its subtree"))?;
                    ImportLimits::check_count("USDC path depth", branch.depth + 1, depth_limit)?;
                    branches.rows.push(Branch {
                        parent: Some(slot),
                        end: sibling,
                        depth: branch.depth + 1,
                    });
                }
                _ => return Err(invalid("invalid USDC PATHS jump")),
            }
        }
        if !branches.rows.is_empty() {
            return Err(invalid("unfinished branch in USDC PATHS"));
        }
        Ok(Self {
            order,
            lookup,
            identities,
            _identity_charge: identity_charge,
            variant_count,
        })
    }
}

fn path_kind(
    parent: PathKind,
    name: &str,
    property: bool,
    ctx: &ImportContext<'_>,
) -> Result<PathKind, ImportError> {
    if property && matches!(parent, PathKind::Prim | PathKind::Variant) {
        if identifier(name, true, ctx)? {
            return Ok(PathKind::Property);
        }
    } else if !property {
        match parent {
            PathKind::Root | PathKind::Prim | PathKind::Variant
                if identifier(name, false, ctx)? =>
            {
                return Ok(PathKind::Prim);
            }
            PathKind::Prim | PathKind::Variant if name.starts_with('{') => {
                let (set, selection) = variant_element(name)?;
                if !identifier(set, false, ctx)? {
                    return Err(invalid("invalid name in USDC variant path"));
                }
                for (i, ch) in selection.chars().enumerate() {
                    checkpoint(ctx, i)?;
                    if !(ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '|')) {
                        return Err(invalid("invalid selection in USDC variant path"));
                    }
                }
                return Ok(if selection.is_empty() {
                    PathKind::VariantSet
                } else {
                    PathKind::Variant
                });
            }
            PathKind::Property
                if name.starts_with('[') && name.ends_with(']') && name.len() > 2 =>
            {
                return Ok(PathKind::Target);
            }
            _ => {}
        }
    }
    Err(invalid("invalid USDC namespace component"))
}

fn variant_element(name: &str) -> Result<(&str, &str), ImportError> {
    name.strip_prefix('{')
        .and_then(|name| name.strip_suffix('}'))
        .and_then(|name| name.split_once('='))
        .ok_or_else(|| invalid("invalid USDC variant path element"))
}

fn identifier(text: &str, namespaced: bool, ctx: &ImportContext<'_>) -> Result<bool, ImportError> {
    let mut first = true;
    for (i, ch) in text.chars().enumerate() {
        checkpoint(ctx, i)?;
        if !first && namespaced && ch == ':' {
            first = true;
            continue;
        }
        if !(ch == '_' || ch.is_alphabetic() || !first && ch.is_ascii_digit()) {
            return Ok(false);
        }
        first = false;
    }
    Ok(!first)
}

#[derive(Clone, Copy)]
struct FieldRep {
    key: u32,
    value: Rep,
}

#[derive(Clone, Copy)]
enum SpecKind {
    Attribute,
    Prim,
    Root,
    Relationship,
    Variant,
    VariantSet,
}

#[derive(Clone, Copy)]
struct Spec {
    kind: SpecKind,
    start: usize,
}

pub(super) struct Tables<'a> {
    body: &'a [u8],
    tokens: Tokens,
    strings: Scratch<u32>,
    fields: Scratch<FieldRep>,
    sets: Scratch<u32>,
    paths: Paths,
    specs: Scratch<Option<Spec>>,
}

impl<'a> Tables<'a> {
    pub(super) fn read(
        sections: Sections<'a>,
        body: &'a [u8],
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let Sections([tokens, strings, fields, sets, paths, specs]) = sections;
        let tokens = Tokens::read(tokens, ctx)?;
        let strings = read_strings(strings, &tokens, ctx)?;
        let fields = read_fields(fields, body, &tokens, ctx)?;
        let sets = read_sets(sets, &fields.rows, tokens.ranges.rows.len(), ctx)?;
        let paths = Paths::read(paths, &tokens, ctx)?;
        let specs = read_specs(specs, &sets.rows, &paths, ctx)?;
        Ok(Self {
            body,
            tokens,
            strings,
            fields,
            sets,
            paths,
            specs,
        })
    }

    pub(super) fn value_reader(&self, offset: u64) -> Result<Reader<'a>, ImportError> {
        let offset = usize::try_from(offset)
            .map_err(|_| invalid("USDC value offset exceeds the target address space"))?;
        if !(BOOT..self.body.len()).contains(&offset) {
            return Err(invalid("USDC value offset is outside the value area"));
        }
        Ok(Reader::new(&self.body[offset..]))
    }

    pub(super) fn token(&self, id: u32) -> Result<&str, ImportError> {
        self.tokens.get(id)
    }

    pub(super) fn string(&self, id: u32) -> Result<&str, ImportError> {
        let id = self
            .strings
            .rows
            .get(id as usize)
            .ok_or_else(|| invalid("USDC string index out of bounds"))?;
        self.token(*id)
    }

    pub(super) fn path(&self, id: u32, ctx: &ImportContext<'_>) -> Result<Name<'a>, ImportError> {
        let paths = &self.paths.lookup.rows;
        let path = paths
            .get(id as usize)
            .ok_or_else(|| invalid("USDC path index out of bounds"))?;
        let Some(path) = path else {
            return Ok(Cow::Borrowed(""));
        };
        if path.kind == PathKind::Root {
            return Ok(Cow::Borrowed("/"));
        }
        let mut length = 0usize;
        let mut depth = 0;
        let mut current = *path;
        while let Some(parent) = current.parent {
            checkpoint(ctx, depth)?;
            if current.in_variant || current.kind == PathKind::Target {
                return Err(invalid("unsupported USDC target path component"));
            }
            length = length
                .checked_add(self.token(current.token)?.len() + 1)
                .ok_or_else(|| invalid("USDC path length overflow"))?;
            depth += 1;
            current =
                paths[parent as usize].ok_or_else(|| invalid("missing parent in USDC PATHS"))?;
        }
        let charge = ctx.reserve_bytes("USDC target path", length as u64)?;
        let mut text = String::new();
        text.try_reserve_exact(length)
            .map_err(|_| ImportError::allocation("USDC target path", length))?;
        let mut chain = Scratch::new(depth, "USDC target path stack", ctx)?;
        let mut current = *path;
        while let Some(parent) = current.parent {
            checkpoint(ctx, chain.rows.len())?;
            chain.rows.push(current);
            current =
                paths[parent as usize].ok_or_else(|| invalid("missing parent in USDC PATHS"))?;
        }
        for part in chain.rows.iter().rev() {
            text.push(if part.kind == PathKind::Property {
                '.'
            } else {
                '/'
            });
            append_text(&mut text, self.token(part.token)?, ctx)?;
        }
        charge.commit();
        Ok(Cow::Owned(text))
    }

    pub(super) fn require_path(&self, id: u32) -> Result<(), ImportError> {
        if self
            .paths
            .lookup
            .rows
            .get(id as usize)
            .is_some_and(Option::is_some)
        {
            Ok(())
        } else {
            Err(invalid("missing or invalid USDC path list index"))
        }
    }

    fn spec_fields(&self, spec: Spec) -> impl Iterator<Item = FieldRep> + '_ {
        self.sets.rows[spec.start..]
            .iter()
            .take_while(|&&index| index != FIELD_END)
            .map(|&index| self.fields.rows[index as usize])
    }
}

fn read_strings(
    section: &[u8],
    tokens: &Tokens,
    ctx: &ImportContext<'_>,
) -> Result<Scratch<u32>, ImportError> {
    let mut reader = Reader::new(section);
    let count = reader.count()?;
    let mut data = Reader::new(reader.take(size(count, 4)?)?);
    reader.finish()?;
    let mut strings = Scratch::new(count, "USDC string table", ctx)?;
    for i in 0..count {
        checkpoint(ctx, i)?;
        let token = data.u32()?;
        tokens.get(token)?;
        strings.rows.push(token);
    }
    Ok(strings)
}

fn read_fields(
    section: &[u8],
    body: &[u8],
    tokens: &Tokens,
    ctx: &ImportContext<'_>,
) -> Result<Scratch<FieldRep>, ImportError> {
    let mut reader = Reader::new(section);
    let count = reader.count()?;
    let keys = integers::<u32>(&mut reader, count, ctx)?;
    let reps = exact(&mut reader, size(count, 8)?, ctx)?;
    reader.finish()?;
    let mut output = Scratch::new(count, "USDC field table", ctx)?;
    let mut reps = Reader::new(&reps.rows);
    for (i, &key) in keys.rows.iter().enumerate() {
        checkpoint(ctx, i)?;
        if tokens.get(key)?.is_empty() {
            return Err(invalid("empty USDC field key"));
        }
        let value = Rep::read(&mut reps, body.len())?;
        output.rows.push(FieldRep { key, value });
    }
    Ok(output)
}

fn read_sets(
    section: &[u8],
    fields: &[FieldRep],
    token_count: usize,
    ctx: &ImportContext<'_>,
) -> Result<Scratch<u32>, ImportError> {
    let mut reader = Reader::new(section);
    let count = reader.count()?;
    let sets = integers::<u32>(&mut reader, count, ctx)?;
    reader.finish()?;
    if sets.rows.last().is_some_and(|&last| last != FIELD_END) {
        return Err(invalid("USDC FIELDSETS is missing its last terminator"));
    }
    let mut seen = Scratch::filled(token_count, usize::MAX, "USDC fieldset key validation", ctx)?;
    let mut start = 0;
    for (i, &field) in sets.rows.iter().enumerate() {
        checkpoint(ctx, i)?;
        if field == FIELD_END {
            start = i + 1;
        } else {
            let field = fields
                .get(field as usize)
                .ok_or_else(|| invalid("USDC fieldset index out of bounds"))?;
            let key = &mut seen.rows[field.key as usize];
            if *key == start {
                return Err(invalid("duplicate field key in USDC FIELDSETS"));
            }
            *key = start;
        }
    }
    Ok(sets)
}

fn read_specs(
    section: &[u8],
    sets: &[u32],
    paths: &Paths,
    ctx: &ImportContext<'_>,
) -> Result<Scratch<Option<Spec>>, ImportError> {
    let mut reader = Reader::new(section);
    let count = reader.count()?;
    if count > paths.order.rows.len() {
        return Err(invalid("USDC SPECS count exceeds the encoded namespace"));
    }
    let indices = integers::<u32>(&mut reader, count, ctx)?;
    let starts = integers::<u32>(&mut reader, count, ctx)?;
    let kinds = integers::<u32>(&mut reader, count, ctx)?;
    reader.finish()?;
    let mut specs = Scratch::filled(paths.lookup.rows.len(), None, "USDC spec table", ctx)?;
    for (row, ((&id, &start), &kind)) in indices
        .rows
        .iter()
        .zip(&starts.rows)
        .zip(&kinds.rows)
        .enumerate()
    {
        checkpoint(ctx, row)?;
        let start = start as usize;
        if start >= sets.len() || (start != 0 && sets[start - 1] != FIELD_END) {
            return Err(invalid("USDC spec does not point to a fieldset start"));
        }
        let path = paths
            .lookup
            .rows
            .get(id as usize)
            .and_then(|path| *path)
            .ok_or_else(|| invalid("USDC spec has no structural path"))?;
        let kind = match (kind, path.kind) {
            (1, PathKind::Property) => SpecKind::Attribute,
            (6, PathKind::Prim) => SpecKind::Prim,
            (7, PathKind::Root) => SpecKind::Root,
            (8, PathKind::Property) => SpecKind::Relationship,
            (10, PathKind::Variant) => SpecKind::Variant,
            (11, PathKind::VariantSet) => SpecKind::VariantSet,
            (2..=5 | 9, _) => {
                return Err(invalid(
                    "unsupported USDC authored connection, mapper, or target spec",
                ));
            }
            _ => return Err(invalid("invalid USDC spec type for its namespace path")),
        };
        if specs.rows[id as usize]
            .replace(Spec { kind, start })
            .is_some()
        {
            return Err(invalid("duplicate USDC spec at one path"));
        }
    }
    Ok(specs)
}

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
    pub(super) fn layer(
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
        let mut specifier = None;
        let mut type_name = Cow::Borrowed("");
        let mut fields = Vec::new();
        for (i, field) in self.spec_fields(spec).enumerate() {
            checkpoint(values.ctx, i)?;
            let key = self.token(field.key)?;
            match key {
                "specifier" => {
                    let value = field.value.inline_as(Rep::SPECIFIER)?;
                    specifier = Some(match value {
                        0 => Specifier::Def,
                        1 => Specifier::Over,
                        2 => Specifier::Class,
                        _ => return Err(invalid("invalid USDC prim specifier")),
                    });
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
            specifier: specifier.ok_or_else(|| invalid("USDC prim is missing its specifier"))?,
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
        let mut default = None;
        let mut fields = Vec::new();
        let mut samples = None;
        let mut connections = None;
        let mut targets = None;
        for (i, field) in self.spec_fields(spec).enumerate() {
            checkpoint(values.ctx, i)?;
            let key = self.token(field.key)?;
            match key {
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
