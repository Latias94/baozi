//! Crate sections and the namespace encoded by the PATHS and SPECS tables.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use baozi_import::util::alloc::{try_reserve_map, try_reserve_set};
use baozi_import::{ByteReservation, ImportContext, ImportError, ImportLimits};

use crate::{ParseProgress, layer::Name};

use super::compression::{exact, integers};
use super::values::{Rep, ValueArea};
use super::{BYTE_STEP, Reader, Scratch, append_text, checkpoint, hash_bytes, invalid, size};

mod layer;

const BOOT: usize = 88;
const SECTION_NAMES: [&str; 6] = ["TOKENS", "STRINGS", "FIELDS", "FIELDSETS", "PATHS", "SPECS"];
const FIELD_END: u32 = u32::MAX;

#[derive(Clone, Copy)]
pub(super) enum CrateVersion {
    V08,
    V09,
    V10,
    V11,
}

impl CrateVersion {
    fn read(reader: &mut Reader<'_>) -> Result<Self, ImportError> {
        match reader.fixed()? {
            [0, 8, 0] => Ok(Self::V08),
            [0, 9, 0] => Ok(Self::V09),
            [0, 10, 0] => Ok(Self::V10),
            [0, 11, 0] => Ok(Self::V11),
            _ => Err(invalid(
                "unsupported USDC version (expected 0.8.0, 0.9.0, 0.10.0, or 0.11.0)",
            )),
        }
    }
}

pub(super) struct Sections<'a> {
    version: CrateVersion,
    slices: [&'a [u8]; SECTION_NAMES.len()],
}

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
        let version = CrateVersion::read(&mut boot)?;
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
            Self {
                version,
                slices: [tokens, strings, fields, sets, paths, specs],
            },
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
    pub(super) version: CrateVersion,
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
        report: &ParseProgress<'_>,
    ) -> Result<Self, ImportError> {
        let total = sections
            .slices
            .iter()
            .map(|&slice| slice.len())
            .sum::<usize>()
            .max(1);
        let mut decoded = 0;
        let mut section_read = |bytes: &[u8]| {
            decoded += bytes.len();
            report(0.5 * (decoded as f32 / total as f32))
        };
        let Sections {
            version,
            slices:
                [
                    token_bytes,
                    string_bytes,
                    field_bytes,
                    set_bytes,
                    path_bytes,
                    spec_bytes,
                ],
        } = sections;
        let tokens = Tokens::read(token_bytes, ctx)?;
        section_read(token_bytes)?;
        let strings = read_strings(string_bytes, &tokens, ctx)?;
        section_read(string_bytes)?;
        let area = ValueArea {
            version,
            end: body.len(),
        };
        let fields = read_fields(field_bytes, area, &tokens, ctx)?;
        section_read(field_bytes)?;
        let sets = read_sets(set_bytes, &fields.rows, tokens.ranges.rows.len(), ctx)?;
        section_read(set_bytes)?;
        let paths = Paths::read(path_bytes, &tokens, ctx)?;
        section_read(path_bytes)?;
        let specs = read_specs(spec_bytes, &sets.rows, &paths, ctx)?;
        section_read(spec_bytes)?;
        Ok(Self {
            version,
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
    area: ValueArea,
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
        let value = Rep::read(&mut reps, area)?;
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
