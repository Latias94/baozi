//! Best-effort local import discovery for source trees that fail to parse.

use std::collections::BTreeSet;
use std::path::Path;

use baozi_model::recipe::text::FsModuleResolver;

use crate::{SessionControl, SessionError};

use super::{Sources, confined_path, read_bytes};

pub(super) fn discover<'a>(
    sources: &mut Sources,
    resolver: &FsModuleResolver,
    entry: &Path,
    known: impl IntoIterator<Item = &'a String>,
    limit: usize,
    control: &SessionControl,
) -> Result<BTreeSet<String>, SessionError> {
    let mut seen = BTreeSet::new();
    let mut pending: BTreeSet<_> = known
        .into_iter()
        .cloned()
        .chain(sources.imports.keys().cloned())
        .collect();
    let entry_bytes = &sources.files[entry];
    let mut remaining = limit.saturating_sub(entry_bytes.len());
    extend(&mut pending, "", entry_bytes, control)?;
    while let Some(id) = pending.pop_first() {
        control.check()?;
        if !seen.insert(id.clone()) {
            continue;
        }
        let Ok(path) = confined_path(resolver, &id) else {
            // Missing or excluded candidates are already absent from the manifest.
            continue;
        };
        let bytes = match sources.files.entry(path) {
            std::collections::btree_map::Entry::Occupied(file) => file.into_mut(),
            std::collections::btree_map::Entry::Vacant(file) => {
                let Ok(bytes) = read_bytes(file.key(), remaining, control) else {
                    control.check()?;
                    continue;
                };
                file.insert(bytes)
            }
        };
        if let Some(rest) = remaining.checked_sub(bytes.len()) {
            remaining = rest;
            extend(&mut pending, &id, bytes, control)?;
        }
    }
    Ok(seen)
}

pub(super) fn extend(
    pending: &mut BTreeSet<String>,
    importer: &str,
    bytes: &[u8],
    control: &SessionControl,
) -> Result<(), SessionError> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    for line in bytes.split(|byte| matches!(byte, b'\r' | b'\n')) {
        control.check()?;
        for statement in statements(line) {
            let Some(raw) = statement.trim_ascii_start().strip_prefix(b"use") else {
                continue;
            };
            let path = serde_json::Deserializer::from_slice(raw)
                .into_iter::<String>()
                .next()
                .and_then(Result::ok);
            if let Some(path) = path.and_then(|path| relative_id(importer, &path)) {
                pending.insert(path);
            }
        }
    }
    Ok(())
}

fn statements(mut line: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        if line.is_empty() {
            return None;
        }
        let mut quoted = false;
        let mut escaped = false;
        for (index, &byte) in line.iter().enumerate() {
            match byte {
                _ if escaped => escaped = false,
                b'\\' if quoted => escaped = true,
                b'"' => quoted = !quoted,
                b';' if !quoted => {
                    let statement = &line[..index];
                    line = &line[index + 1..];
                    return Some(statement);
                }
                b'#' | b'/' if !quoted && (byte == b'#' || line[index..].starts_with(b"//")) => {
                    return Some(std::mem::take(&mut line).split_at(index).0);
                }
                _ => {}
            }
        }
        Some(std::mem::take(&mut line))
    })
}

fn relative_id(importer: &str, requested: &str) -> Option<String> {
    if !(requested.starts_with("./") || requested.starts_with("../"))
        || requested.contains(['\\', ':'])
        || requested.chars().any(char::is_control)
        || matches!(requested.rsplit('/').next(), Some("" | "." | ".."))
    {
        return None;
    }
    let mut parts: Vec<_> = importer
        .rsplit_once('/')
        .into_iter()
        .flat_map(|(parent, _)| parent.split('/'))
        .collect();
    for component in requested.split('/') {
        match component {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    Some(parts.join("/"))
}
