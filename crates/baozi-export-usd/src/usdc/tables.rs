use std::collections::{HashMap, HashSet, hash_map::Entry};

use baozi_export::{ExportContext, ExportError};

use super::lz4;
use super::paths::{Paths, identifier};
use super::values::Rep;
use super::{BYTE_STEP, checkpoint, index, invalid, reserve};

const FIELD_END: u32 = u32::MAX;

#[derive(Clone, Copy)]
#[repr(u32)]
pub(super) enum SpecKind {
    Attribute = 1,
    Prim = 6,
    Root = 7,
    Relationship = 8,
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct Field {
    token: u32,
    value: Rep,
}

struct Spec {
    path: u32,
    field_set: u32,
    kind: SpecKind,
}

pub(super) struct Tables<'a> {
    pub(super) paths: Paths,
    tokens: Vec<&'a str>,
    token_ids: HashMap<&'a str, u32>,
    strings: Vec<u32>,
    string_ids: HashMap<u32, u32>,
    fields: Vec<Field>,
    field_ids: HashMap<Field, u32>,
    field_sets: Vec<u32>,
    spec_keys: HashSet<u32>,
    specs: Vec<Spec>,
}

impl<'a> Tables<'a> {
    pub(super) fn new() -> Self {
        Self {
            paths: Paths::new(),
            tokens: vec![""],
            token_ids: HashMap::from([("", 0)]),
            strings: Vec::new(),
            string_ids: HashMap::new(),
            fields: Vec::new(),
            field_ids: HashMap::new(),
            field_sets: Vec::new(),
            spec_keys: HashSet::new(),
            specs: Vec::new(),
        }
    }

    pub(super) fn token(
        &mut self,
        text: &'a str,
        ctx: &ExportContext<'_>,
    ) -> Result<u32, ExportError> {
        match self.token_ids.entry(text) {
            Entry::Occupied(entry) => Ok(*entry.get()),
            Entry::Vacant(entry) => {
                for bytes in text.as_bytes().chunks(BYTE_STEP) {
                    ctx.check_cancelled()?;
                    if bytes.contains(&0) {
                        return Err(invalid("USDC token contains a NUL byte"));
                    }
                }
                let id = index(self.tokens.len())?;
                if i32::try_from(id).is_err() {
                    return Err(invalid("USDC token index exceeds the signed path encoding"));
                }
                reserve(&mut self.tokens, 1)?;
                self.tokens.push(text);
                entry.insert(id);
                Ok(id)
            }
        }
    }

    pub(super) fn string(
        &mut self,
        text: &'a str,
        ctx: &ExportContext<'_>,
    ) -> Result<u32, ExportError> {
        let token = self.token(text, ctx)?;
        match self.string_ids.entry(token) {
            Entry::Occupied(entry) => Ok(*entry.get()),
            Entry::Vacant(entry) => {
                let id = index(self.strings.len())?;
                reserve(&mut self.strings, 1)?;
                self.strings.push(token);
                entry.insert(id);
                Ok(id)
            }
        }
    }

    pub(super) fn target(
        &mut self,
        target: &'a str,
        property_only: bool,
        ctx: &ExportContext<'_>,
    ) -> Result<u32, ExportError> {
        ctx.check_cancelled()?;
        let path = target
            .strip_prefix('/')
            .ok_or_else(|| invalid("USDC target path must be absolute"))?;
        let (prims, property) = match path.split_once('.') {
            Some((prims, property)) => (prims, Some(property)),
            None => (path, None),
        };
        if property_only && property.is_none() || prims.is_empty() && property.is_some() {
            return Err(invalid("USDC target does not name a prim property"));
        }
        let mut id = 0;
        if !prims.is_empty() {
            for component in prims.split('/') {
                identifier(component, false, ctx)?;
                let token = self.token(component, ctx)?;
                id = self.paths.reference(id, token as i32)?;
            }
        }
        if let Some(property) = property {
            identifier(property, true, ctx)?;
            let token = self.token(property, ctx)?;
            id = self.paths.reference(id, -(token as i32))?;
        }
        Ok(id)
    }

    pub(super) fn start_spec(&mut self, path: u32, kind: SpecKind) -> Result<(), ExportError> {
        self.spec_keys.clear();
        reserve(&mut self.specs, 1)?;
        self.specs.push(Spec {
            path,
            field_set: index(self.field_sets.len())?,
            kind,
        });
        Ok(())
    }

    pub(super) fn field(
        &mut self,
        key: &'a str,
        value: Rep,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let token = self.token(key, ctx)?;
        if token == 0 || !self.spec_keys.insert(token) {
            return Err(invalid("empty or duplicate USDC field name"));
        }
        let field = Field { token, value };
        let id = match self.field_ids.entry(field) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let id = index(self.fields.len())?;
                reserve(&mut self.fields, 1)?;
                self.fields.push(field);
                *entry.insert(id)
            }
        };
        reserve(&mut self.field_sets, 1)?;
        self.field_sets.push(id);
        Ok(())
    }

    pub(super) fn end_spec(&mut self) -> Result<(), ExportError> {
        reserve(&mut self.field_sets, 1)?;
        self.field_sets.push(FIELD_END);
        Ok(())
    }

    pub(super) fn encode(self, ctx: &ExportContext<'_>) -> Result<[Vec<u8>; 6], ExportError> {
        let Self {
            paths,
            tokens,
            strings,
            fields,
            field_sets,
            specs,
            token_ids,
            string_ids,
            field_ids,
            spec_keys,
        } = self;
        drop((token_ids, string_ids, field_ids, spec_keys));
        let tokens = encode_tokens(&tokens, ctx)?;
        let strings = encode_strings(&strings, ctx)?;
        let fields = encode_fields(&fields, ctx)?;
        let mut sets = Vec::new();
        lz4::word(&mut sets, field_sets.len() as u64)?;
        lz4::integers(&mut sets, field_sets.into_iter(), ctx)?;
        let paths = encode_paths(paths, ctx)?;
        let specs = encode_specs(&specs, ctx)?;
        Ok([tokens, strings, fields, sets, paths, specs])
    }
}

fn encode_tokens(tokens: &[&str], ctx: &ExportContext<'_>) -> Result<Vec<u8>, ExportError> {
    let mut data = Vec::new();
    for (index, text) in tokens.iter().enumerate() {
        checkpoint(ctx, index)?;
        reserve(&mut data, text.len())?;
        for bytes in text.as_bytes().chunks(BYTE_STEP) {
            ctx.check_cancelled()?;
            data.extend_from_slice(bytes);
        }
        reserve(&mut data, 1)?;
        data.push(0);
    }
    let mut section = Vec::new();
    lz4::word(&mut section, tokens.len() as u64)?;
    lz4::word(&mut section, data.len() as u64)?;
    lz4::frame(&mut section, &data, ctx)?;
    Ok(section)
}

fn encode_strings(strings: &[u32], ctx: &ExportContext<'_>) -> Result<Vec<u8>, ExportError> {
    let mut section = Vec::new();
    lz4::word(&mut section, strings.len() as u64)?;
    append_words(
        &mut section,
        strings.iter().map(|token| token.to_le_bytes()),
        ctx,
    )?;
    Ok(section)
}

fn encode_fields(fields: &[Field], ctx: &ExportContext<'_>) -> Result<Vec<u8>, ExportError> {
    let mut section = Vec::new();
    lz4::word(&mut section, fields.len() as u64)?;
    lz4::integers(&mut section, fields.iter().map(|field| field.token), ctx)?;
    let mut reps = Vec::new();
    append_words(
        &mut reps,
        fields.iter().map(|field| field.value.0.to_le_bytes()),
        ctx,
    )?;
    lz4::frame(&mut section, &reps, ctx)?;
    Ok(section)
}

fn encode_paths(paths: Paths, ctx: &ExportContext<'_>) -> Result<Vec<u8>, ExportError> {
    let rows = paths.preorder(ctx)?;
    let mut section = Vec::new();
    lz4::word(&mut section, rows.len() as u64)?;
    lz4::word(&mut section, rows.len() as u64)?;
    lz4::integers(&mut section, rows.iter().map(|row| row.id), ctx)?;
    lz4::integers(&mut section, rows.iter().map(|row| row.token as u32), ctx)?;
    lz4::integers(&mut section, rows.iter().map(|row| row.jump as u32), ctx)?;
    Ok(section)
}

fn encode_specs(specs: &[Spec], ctx: &ExportContext<'_>) -> Result<Vec<u8>, ExportError> {
    let mut section = Vec::new();
    lz4::word(&mut section, specs.len() as u64)?;
    lz4::integers(&mut section, specs.iter().map(|spec| spec.path), ctx)?;
    lz4::integers(&mut section, specs.iter().map(|spec| spec.field_set), ctx)?;
    lz4::integers(&mut section, specs.iter().map(|spec| spec.kind as u32), ctx)?;
    Ok(section)
}

fn append_words<const WIDTH: usize>(
    buffer: &mut Vec<u8>,
    words: impl ExactSizeIterator<Item = [u8; WIDTH]>,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    let length = words
        .len()
        .checked_mul(WIDTH)
        .ok_or_else(|| invalid("USDC table byte length overflow"))?;
    reserve(buffer, length)?;
    for (index, word) in words.enumerate() {
        checkpoint(ctx, index)?;
        buffer.extend_from_slice(&word);
    }
    Ok(())
}
