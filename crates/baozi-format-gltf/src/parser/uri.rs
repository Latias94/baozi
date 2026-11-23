use super::{ContentError, Result, enforce_usize_limit, to_u64};
use crate::GltfFailure;
use baozi_import::ParseContext;
use baozi_import::{
    FormatFailureDetailSink, FormatFailureEvidenceProducer, ImportWorkClass, MeteredVec,
};
use std::fmt;

#[derive(Clone, Copy)]
pub(super) enum Resource {
    Buffer(usize),
    Image(usize),
}

impl Resource {
    fn subject(self) -> &'static str {
        match self {
            Self::Buffer(_) => "buffer-uri",
            Self::Image(_) => "texture-uri",
        }
    }

    pub(super) fn index(self) -> usize {
        match self {
            Self::Buffer(index) | Self::Image(index) => index,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Buffer(_) => "buffer",
            Self::Image(_) => "image",
        }
    }

    fn invalid(self, reason: &'static str) -> ContentError {
        GltfFailure::invalid_reference(self.subject(), Some(self.index()), reason).into()
    }

    pub(super) fn unsupported(
        self,
        ctx: &mut ParseContext<'_, '_>,
        reason: &'static str,
    ) -> ContentError {
        let failure = GltfFailure::unsupported(self.subject(), format_args!("{self}: {reason}"));
        ctx.format_failure(IndexedUriFailure {
            failure,
            index: self.index(),
        })
        .into()
    }
}

struct IndexedUriFailure {
    failure: GltfFailure,
    index: usize,
}

impl FormatFailureEvidenceProducer for IndexedUriFailure {
    fn code(&self) -> &str {
        self.failure.code().as_str()
    }

    fn visit_details(&self, sink: &mut dyn FormatFailureDetailSink) {
        self.failure.visit_details(sink);
        sink.unsigned("index", to_u64(self.index));
    }
}

impl fmt::Display for Resource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Buffer(index) => write!(formatter, "buffers[{index}].uri"),
            Self::Image(index) => write!(formatter, "images[{index}].uri"),
        }
    }
}

pub(super) type DecodedPaths<'scope> = MeteredVec<'scope, (usize, MeteredVec<'scope, u8>)>;

pub(super) fn prepare_path<'scope>(
    ctx: &mut ParseContext<'scope, '_>,
    paths: &mut DecodedPaths<'scope>,
    value: &str,
    resource: Resource,
) -> Result<()> {
    if let Some(decoded) = decode_relative_path(ctx, value, resource)? {
        ctx.push(paths, (resource.index(), decoded))?;
    }
    Ok(())
}

/// Acquisition revisits selected declarations in source order. Literal paths remain in the
/// document and only escaped paths occupy scratch space across the two passes.
pub(super) fn prepared_path<'a>(
    paths: &mut &'a [(usize, MeteredVec<'_, u8>)],
    index: usize,
    literal: &'a str,
) -> &'a str {
    if let Some(((ordinal, bytes), remaining)) = paths.split_first()
        && *ordinal == index
    {
        *paths = remaining;
        return std::str::from_utf8(bytes.as_slice())
            .expect("decoded URI bytes were validated before storage");
    }
    literal
}

/// Decodes an IRI path once, before the import scope normalizes and authorizes it.
/// Encoded separators and encoded dot segments are outside this bounded profile;
/// they must never acquire path structure as a side effect of decoding.
fn decode_relative_path<'scope>(
    ctx: &mut ParseContext<'scope, '_>,
    value: &str,
    resource: Resource,
) -> Result<Option<MeteredVec<'scope, u8>>> {
    let string_limit = ctx.limits().max_string_bytes;
    enforce_usize_limit(ctx, "max_string_bytes", value.len(), string_limit)?;
    let path_limit = ctx.limits().max_path_length;
    // One path byte can occupy at most one three-byte escape in the source.
    if value.len() > path_limit.saturating_mul(3) {
        return Err(ctx
            .resource_limit_exceeded("max_path_length", to_u64(path_limit))
            .into());
    }
    if value.is_empty() {
        return Err(resource.invalid("external URI path is empty"));
    }
    if value.starts_with('/') {
        return Err(resource.unsupported(ctx, "absolute paths and authorities are unsupported"));
    }
    let encoded = value.as_bytes();
    let mut has_escape = false;
    let mut first_component = true;
    for chunk in encoded.chunks(super::BYTE_POLL_INTERVAL) {
        ctx.charge(ImportWorkClass::WorkUnits, to_u64(chunk.len()))?;
        for &byte in chunk {
            if first_component {
                if byte == b':' {
                    return Err(resource.unsupported(ctx, "URI schemes are unsupported"));
                }
                first_component = byte != b'/';
            }
            has_escape |= byte == b'%';
        }
    }
    let mut decoded = ctx.vec("gltf-uri-path");
    if has_escape {
        ctx.reserve(&mut decoded, encoded.len())?;
    }
    let mut cursor = 0;
    let mut admitted = 0;
    let mut component_start = 0;
    let mut component_escaped = false;
    while cursor < encoded.len() {
        if cursor.saturating_add(3).min(encoded.len()) > admitted {
            let length = (encoded.len() - admitted).min(super::BYTE_POLL_INTERVAL);
            ctx.charge(ImportWorkClass::WorkUnits, to_u64(length))?;
            admitted += length;
        }
        let byte = encoded[cursor];
        if matches!(byte, b'?' | b'#' | b'\\') {
            return Err(resource.unsupported(ctx, "query, fragment or backslash is unsupported"));
        }
        if byte.is_ascii_control() || byte == b' ' {
            return Err(resource.invalid("URI contains unescaped whitespace or controls"));
        }
        if byte == b'%' {
            let escaped = encoded
                .get(cursor + 1..cursor + 3)
                .and_then(|digits| Some(hex(digits[0])? * 16 + hex(digits[1])?))
                .ok_or_else(|| resource.invalid("URI contains an invalid percent escape"))?;
            if matches!(escaped, b'/' | b'\\') {
                return Err(resource.unsupported(ctx, "percent-encoded separators are unsupported"));
            }
            if escaped == b':' {
                return Err(resource.unsupported(ctx, "percent-encoded colons are unsupported"));
            }
            if escaped.is_ascii_control() {
                return Err(resource.invalid("URI decodes to a control character"));
            }
            decoded.try_push_reserved(escaped)?;
            component_escaped = true;
            cursor += 3;
        } else {
            if byte == b'/'
                && component_escaped
                && is_dot_segment(&decoded.as_slice()[component_start..])
            {
                return Err(
                    resource.unsupported(ctx, "percent-encoded dot segments are unsupported")
                );
            }
            if byte == b'/' {
                component_start = decoded.len() + 1;
                component_escaped = false;
            }
            if has_escape {
                decoded.try_push_reserved(byte)?;
            }
            cursor += 1;
        }
    }
    if component_escaped && is_dot_segment(&decoded.as_slice()[component_start..]) {
        return Err(resource.unsupported(ctx, "percent-encoded dot segments are unsupported"));
    }
    let path = if has_escape {
        std::str::from_utf8(decoded.as_slice())
            .map_err(|_| resource.invalid("URI percent escapes are not valid UTF-8"))?
    } else {
        value
    };
    enforce_usize_limit(ctx, "max_path_length", path.len(), path_limit)?;
    reject_controls(ctx, path, resource)?;
    Ok(has_escape.then_some(decoded))
}

fn reject_controls(ctx: &mut ParseContext<'_, '_>, value: &str, resource: Resource) -> Result<()> {
    let mut remaining = value;
    while !remaining.is_empty() {
        let mut end = remaining.len().min(super::BYTE_POLL_INTERVAL);
        while !remaining.is_char_boundary(end) {
            end -= 1;
        }
        let (chunk, rest) = remaining.split_at(end);
        ctx.charge(ImportWorkClass::WorkUnits, to_u64(chunk.len()))?;
        if chunk.chars().any(char::is_control) {
            return Err(resource.invalid("URI contains or decodes to a control character"));
        }
        remaining = rest;
    }
    Ok(())
}

fn is_dot_segment(value: &[u8]) -> bool {
    matches!(value, b"." | b"..")
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
