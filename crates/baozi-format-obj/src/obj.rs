use crate::{ObjFailure, mtl, parser};
use baozi_import::authoring::Vec3;
use baozi_import::{
    ConformedTextInput, ImportWorkClass, MeteredString, MeteredVec, ParseContext, ParseResult,
    TextInputLine, TextInputRecoveryTracker,
};
use std::num::NonZeroU32;
use std::ops::Range;

use parser::usize_amount;

mod record;

const MAX_NUMERIC_LITERAL_BYTES: usize = 128;
const MAX_VERTEX_REFERENCE_BYTES: usize = MAX_NUMERIC_LITERAL_BYTES * 3 + 2;

pub(crate) struct ParsedObj<'session> {
    pub positions: MeteredVec<'session, Vec3>,
    pub colors: Option<MeteredVec<'session, ParsedVertexColor>>,
    pub texcoords: MeteredVec<'session, ParsedTexcoord>,
    pub normals: MeteredVec<'session, [f32; 3]>,
    pub primitives: MeteredVec<'session, PrimitiveRecord>,
    pub vertex_references: MeteredVec<'session, VertexReference>,
    pub objects: MeteredVec<'session, SourceObject>,
    pub mtllibs: MeteredVec<'session, MeteredString<'session>>,
    pub material_names: MeteredVec<'session, MeteredString<'session>>,
    state_names: MeteredVec<'session, MeteredString<'session>>,
}

#[derive(Clone, Copy)]
pub(crate) struct ParsedTexcoord {
    pub values: [f32; 3],
    pub lanes: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct StateNameId(usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MaterialNameId(usize);

impl MaterialNameId {
    pub(crate) const fn index(self) -> usize {
        self.0
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ParsedVertexColor {
    pub values: [f32; 4],
    pub components: u32,
}

impl ParsedVertexColor {
    pub const MISSING: Self = Self {
        values: [1.0; 4],
        components: 0,
    };
}

pub(crate) struct SourceObject {
    pub name: Option<StateNameId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrimitiveKind {
    Points,
    Lines,
    Triangles,
    Polygons,
}

pub(crate) struct PrimitiveRecord {
    pub kind: PrimitiveKind,
    pub vertices: Range<usize>,
    pub object: usize,
    pub group: Option<StateNameId>,
    pub material: Option<MaterialNameId>,
    pub smoothing: ObjSmoothing,
    pub channels: RecordChannels,
}

#[derive(Clone, Copy)]
pub(crate) struct RecordChannels {
    pub texcoord: u8,
    pub normal: u8,
    pub texcoord_lanes: u8,
}

impl RecordChannels {
    const EMPTY: Self = Self {
        texcoord: 0,
        normal: 0,
        texcoord_lanes: 2,
    };

    fn observe(&mut self, vertex: VertexReference, parsed: &ParsedObj<'_>) {
        self.texcoord |= if vertex.texcoord.is_some() { 1 } else { 2 };
        self.normal |= if vertex.normal.is_some() { 1 } else { 2 };
        if let Some(index) = vertex.texcoord {
            self.texcoord_lanes = self
                .texcoord_lanes
                .max(parsed.texcoords.as_slice()[index].lanes);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ObjSmoothing {
    Unspecified,
    Off,
    Group(NonZeroU32),
}

impl ObjSmoothing {
    pub(crate) const fn canonical_value(self) -> Option<u32> {
        match self {
            Self::Unspecified => None,
            Self::Off => Some(0),
            Self::Group(group) => Some(group.get()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct VertexReference {
    pub position: usize,
    pub texcoord: Option<usize>,
    pub normal: Option<usize>,
}

impl ParsedObj<'_> {
    pub(crate) fn state_name(&self, id: StateNameId) -> Option<&str> {
        self.state_names
            .as_slice()
            .get(id.0)
            .map(MeteredString::as_str)
    }

    pub(crate) fn material_name(&self, id: MaterialNameId) -> Option<&str> {
        self.material_names
            .as_slice()
            .get(id.index())
            .map(MeteredString::as_str)
    }
}

pub(crate) fn parse<'session>(
    context: &mut ParseContext<'session, '_>,
    text: &ConformedTextInput<'session, '_>,
    recoveries: &mut TextInputRecoveryTracker<'_, 'session>,
) -> ParseResult<ParsedObj<'session>> {
    let mut parser = ObjParser {
        parsed: ParsedObj {
            positions: context.vec("obj-positions"),
            colors: None,
            texcoords: context.vec("obj-texcoords"),
            normals: context.vec("obj-normals"),
            primitives: context.vec("obj-primitives"),
            vertex_references: context.vec("obj-source-vertex-references"),
            objects: context.vec("obj-source-objects"),
            mtllibs: context.vec("obj-material-library-references"),
            material_names: context.vec("obj-material-names"),
            state_names: context.vec("obj-state-names"),
        },
        object: None,
        group: None,
        material: None,
        smoothing: ObjSmoothing::Unspecified,
        #[cfg(test)]
        face_count: 0,
    };
    let mut tokens = TokenBuffer {
        values: context.vec("obj-tokens"),
        comment_start: None,
        batch: [Token {
            text: "",
            column: 0,
        }; 64],
    };
    let mut lines = text.lines();
    while let Some(line) = lines.next(context)? {
        let line_number = u32::try_from(line.number())
            .map_err(|_| context.resource_limit_exceeded("line-count", u64::from(u32::MAX)))?;
        parser.parse_line(context, recoveries, &line, line_number, &mut tokens)?;
        #[cfg(test)]
        crate::control_tests::face_completed(parser.face_count);
    }
    Ok(parser.parsed)
}

struct ObjParser<'session> {
    parsed: ParsedObj<'session>,
    object: Option<usize>,
    group: Option<StateNameId>,
    material: Option<MaterialNameId>,
    smoothing: ObjSmoothing,
    #[cfg(test)]
    face_count: usize,
}

#[derive(Debug, Clone, Copy)]
struct Token<'input> {
    text: &'input str,
    column: u32,
}

impl Token<'_> {
    fn start(self) -> usize {
        self.column as usize - 1
    }

    fn end(self) -> usize {
        self.start() + self.text.len()
    }
}

struct TokenBuffer<'session, 'input> {
    values: MeteredVec<'session, Token<'input>>,
    comment_start: Option<usize>,
    batch: [Token<'input>; 64],
}

impl<'session> ObjParser<'session> {
    fn parse_line<'input>(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        recoveries: &mut TextInputRecoveryTracker<'_, 'session>,
        decoded_line: &TextInputLine<'input, '_>,
        line_number: u32,
        tokens: &mut TokenBuffer<'session, 'input>,
    ) -> ParseResult<()> {
        let raw_line = decoded_line.text();
        tokenize(context, decoded_line, tokens)?;
        let token_values = tokens.values.as_slice();
        let allowed_value = token_values.first().and_then(|first| match first.text {
            "o" | "g" | "usemtl" | "mtllib" => trailing_token_range(token_values),
            _ => None,
        });
        parser::authorize_line_recoveries(
            context,
            recoveries,
            decoded_line,
            allowed_value,
            tokens.comment_start,
        )?;
        let Some(first) = token_values.first() else {
            return Ok(());
        };
        match first.text {
            "v" => self.parse_position(context, token_values, line_number),
            "vt" => self.parse_texcoord(context, token_values, line_number),
            "vn" => self.parse_normal(context, token_values, line_number),
            "f" => self.parse_face(context, token_values, line_number),
            "p" | "l" => self.parse_point_or_line(context, token_values, line_number),
            "o" => {
                let current_name = self
                    .object
                    .and_then(|index| self.parsed.objects.as_slice()[index].name);
                let name = parse_state_name(
                    context,
                    &mut self.parsed.state_names,
                    current_name,
                    trailing_text_after_first_token(raw_line, token_values),
                )?;
                let ordinal = self.parsed.objects.len();
                context.push(&mut self.parsed.objects, SourceObject { name })?;
                self.object = Some(ordinal);
                Ok(())
            }
            "g" => {
                self.group = parse_state_name(
                    context,
                    &mut self.parsed.state_names,
                    self.group,
                    trailing_text_after_first_token(raw_line, token_values),
                )?;
                Ok(())
            }
            "usemtl" => {
                self.material = parse_material_name(
                    context,
                    &mut self.parsed.material_names,
                    self.material,
                    trailing_text_after_first_token(raw_line, token_values),
                )?;
                Ok(())
            }
            "s" => {
                self.smoothing = parse_smoothing_group(context, token_values, line_number)?;
                Ok(())
            }
            "mtllib" => self.parse_material_library_references(context, &token_values[1..]),
            keyword if is_unsupported_statement(keyword) => mtl::push_warning(
                context,
                Some((line_number, first.column)),
                "obj.unsupported_statement",
                format_args!("OBJ statement '{keyword}' is not supported yet"),
            ),
            keyword => mtl::push_warning(
                context,
                Some((line_number, first.column)),
                "obj.unknown_statement",
                format_args!("OBJ statement '{keyword}' is not recognized"),
            ),
        }
    }

    fn parse_face(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        tokens: &[Token<'_>],
        line_number: u32,
    ) -> ParseResult<()> {
        if tokens.len() < 4 {
            let column = tokens.first().map_or(1, |token| token.column);
            return Err(context.format_failure(ObjFailure::face(
                "too-few-vertices",
                line_number,
                column,
            )));
        }
        let count = tokens.len() - 1;
        context.charge_batch([
            (ImportWorkClass::Faces, 1),
            (
                ImportWorkClass::TopologyCells,
                usize_amount(context, count, "obj-face-topology-cells")?,
            ),
        ])?;
        let first_vertex = self.parsed.vertex_references.len();
        let mut channels = RecordChannels::EMPTY;
        context.reserve(&mut self.parsed.vertex_references, count)?;
        for chunk in tokens[1..].chunks(64) {
            context.poll()?;
            for token in chunk {
                let vertex = parse_face_vertex(context, *token, &self.parsed, line_number)?;
                channels.observe(vertex, &self.parsed);
                self.parsed.vertex_references.try_push_reserved(vertex)?;
            }
        }
        #[cfg(test)]
        {
            self.face_count += 1;
        }
        self.push_primitive(
            context,
            if count == 3 {
                PrimitiveKind::Triangles
            } else {
                PrimitiveKind::Polygons
            },
            first_vertex..self.parsed.vertex_references.len(),
            channels,
        )
    }

    fn push_primitive(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        kind: PrimitiveKind,
        vertices: Range<usize>,
        channels: RecordChannels,
    ) -> ParseResult<()> {
        let object = if let Some(ordinal) = self.object {
            ordinal
        } else {
            let ordinal = self.parsed.objects.len();
            context.push(&mut self.parsed.objects, SourceObject { name: None })?;
            self.object = Some(ordinal);
            ordinal
        };
        context.push(
            &mut self.parsed.primitives,
            PrimitiveRecord {
                kind,
                vertices,
                object,
                group: self.group,
                material: self.material,
                smoothing: self.smoothing,
                channels,
            },
        )
    }

    fn parse_material_library_references(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        tokens: &[Token<'_>],
    ) -> ParseResult<()> {
        for chunk in tokens.chunks(64) {
            context.poll()?;
            for token in chunk {
                let mtllib =
                    parser::owned_string(context, token.text, "obj-material-library-reference")?;
                context.push(&mut self.parsed.mtllibs, mtllib)?;
            }
        }
        Ok(())
    }
}

fn parse_material_name<'session>(
    context: &mut ParseContext<'session, '_>,
    names: &mut MeteredVec<'session, MeteredString<'session>>,
    current: Option<MaterialNameId>,
    text: Option<&str>,
) -> ParseResult<Option<MaterialNameId>> {
    let Some(text) = text.map(str::trim) else {
        return Ok(None);
    };
    parser::enforce_text_value_limit(context, text.len(), "obj-material-name-bytes")?;
    if let Some(current) = current {
        let name = names.as_slice().get(current.index()).ok_or_else(|| {
            context.format_failure(ObjFailure::internal("material-name-id-out-of-range"))
        })?;
        if mtl::interruptible_str_eq(context, name.as_str(), text, "obj-material-name-comparison")?
        {
            return Ok(Some(current));
        }
    }
    // Reuse the spelling's identity even after an intervening, unused usemtl.
    for (index, name) in names.as_slice().iter().enumerate() {
        context.charge(ImportWorkClass::WorkUnits, 1)?;
        let id = MaterialNameId(index);
        if Some(id) != current
            && mtl::interruptible_str_eq(
                context,
                name.as_str(),
                text,
                "obj-material-name-comparison",
            )?
        {
            return Ok(Some(id));
        }
    }
    let name = parser::owned_string(context, text, "obj-material-name")?;
    let id = MaterialNameId(names.len());
    context.push(names, name)?;
    Ok(Some(id))
}

fn parse_state_name<'session>(
    context: &mut ParseContext<'session, '_>,
    state_names: &mut MeteredVec<'session, MeteredString<'session>>,
    current: Option<StateNameId>,
    text: Option<&str>,
) -> ParseResult<Option<StateNameId>> {
    let Some(text) = text.map(str::trim) else {
        return Ok(None);
    };
    parser::enforce_text_value_limit(context, text.len(), "obj-state-name-bytes")?;
    if let Some(current) = current {
        let current_name = state_names.as_slice().get(current.0).ok_or_else(|| {
            context.format_failure(ObjFailure::internal("state-name-id-out-of-range"))
        })?;
        if mtl::interruptible_str_eq(
            context,
            current_name.as_str(),
            text,
            "obj-state-name-comparison",
        )? {
            return Ok(Some(current));
        }
    }
    let name = parser::owned_string(context, text, "obj-state-name")?;
    let id = StateNameId(state_names.len());
    context.push(state_names, name)?;
    Ok(Some(id))
}

fn parse_smoothing_group(
    exec: &mut ParseContext<'_, '_>,
    tokens: &[Token<'_>],
    line_number: u32,
) -> ParseResult<ObjSmoothing> {
    let keyword_column = tokens.first().map_or(1, |token| token.column);
    let Some(value) = tokens.get(1).copied() else {
        return Err(exec.format_failure(ObjFailure::statement(
            "smoothing-group",
            "missing-value",
            line_number,
            keyword_column,
        )));
    };
    if let Some(extra) = tokens.get(2) {
        return Err(exec.format_failure(ObjFailure::statement(
            "smoothing-group",
            "extra-value",
            line_number,
            extra.column,
        )));
    }
    if value.text == "off" {
        return Ok(ObjSmoothing::Off);
    }

    enforce_numeric_literal(exec, value.text)?;
    let negative_digits = value.text.strip_prefix('-').is_some_and(|digits| {
        !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
    });
    let reason = if negative_digits {
        Some("negative")
    } else if value.text.bytes().all(|byte| byte.is_ascii_digit()) {
        None
    } else {
        Some("invalid-integer")
    };
    if let Some(reason) = reason {
        return Err(exec.format_failure(ObjFailure::statement(
            "smoothing-group",
            reason,
            line_number,
            value.column,
        )));
    }

    let group = value.text.parse::<u32>().map_err(|_| {
        exec.format_failure(ObjFailure::statement(
            "smoothing-group",
            "out-of-range",
            line_number,
            value.column,
        ))
    })?;
    Ok(NonZeroU32::new(group).map_or(ObjSmoothing::Off, ObjSmoothing::Group))
}

fn tokenize<'session, 'input>(
    context: &mut ParseContext<'session, '_>,
    decoded_line: &TextInputLine<'input, '_>,
    tokens: &mut TokenBuffer<'session, 'input>,
) -> ParseResult<()> {
    let TokenBuffer {
        values,
        comment_start,
        batch,
    } = tokens;
    values.truncate(0);
    let line = decoded_line.text();
    let mut length = 0;
    *comment_start = parser::scan_token_ranges(
        context,
        decoded_line,
        "obj-token-scan-work",
        |context, start, end| {
            let text = &line[start..end];
            let column = token_column(context, start)?;
            batch[length] = Token { text, column };
            length += 1;
            if length == batch.len() {
                append_token_batch(context, values, batch)?;
                length = 0;
            }
            Ok(())
        },
    )?;
    append_token_batch(context, values, &batch[..length])
}

fn append_token_batch<'session, 'input>(
    context: &mut ParseContext<'session, '_>,
    output: &mut MeteredVec<'session, Token<'input>>,
    tokens: &[Token<'input>],
) -> ParseResult<()> {
    if tokens.is_empty() {
        return Ok(());
    }
    let maximum = context.limits().max_token_bytes;
    if tokens.iter().any(|token| token.text.len() > maximum) {
        context.poll()?;
        return Err(context.resource_limit_exceeded("token-bytes", maximum as u64));
    }
    if tokens.len() > output.capacity() - output.len() {
        context.reserve(output, tokens.len())?;
    }
    for token in tokens {
        output.try_push_reserved(*token)?;
    }
    Ok(())
}

fn token_column(context: &ParseContext<'_, '_>, start: usize) -> ParseResult<u32> {
    start
        .checked_add(1)
        .and_then(|column| u32::try_from(column).ok())
        .ok_or_else(|| context.resource_limit_exceeded("line-columns", u64::MAX))
}

fn parse_face_vertex(
    exec: &mut ParseContext<'_, '_>,
    token: Token<'_>,
    parsed: &ParsedObj<'_>,
    line_number: u32,
) -> ParseResult<VertexReference> {
    enforce_vertex_reference(exec, token.text)?;
    let mut parts = token.text.split(['/']);
    let position = parts.next().unwrap_or_default();
    let texcoord = parts.next();
    let normal = parts.next();
    if parts.next().is_some() || position.is_empty() {
        return Err(exec.format_failure(ObjFailure::face(
            "invalid-vertex-reference",
            line_number,
            token.column,
        )));
    }

    Ok(VertexReference {
        position: resolve_index(
            exec,
            position,
            parsed.positions.len(),
            "position",
            line_number,
            token.column,
        )?,
        texcoord: match texcoord {
            Some("") | None => None,
            Some(value) => Some(resolve_index(
                exec,
                value,
                parsed.texcoords.len(),
                "texcoord",
                line_number,
                token.column,
            )?),
        },
        normal: match normal {
            Some("") | None => None,
            Some(value) => Some(resolve_index(
                exec,
                value,
                parsed.normals.len(),
                "normal",
                line_number,
                token.column,
            )?),
        },
    })
}

fn enforce_vertex_reference(context: &ParseContext<'_, '_>, text: &str) -> ParseResult<()> {
    context.enforce_resource_limit(
        "obj-face-reference-bytes",
        usize_amount(context, text.len(), "obj-face-reference-bytes")?,
        MAX_VERTEX_REFERENCE_BYTES as u64,
    )
}

fn resolve_index(
    exec: &mut ParseContext<'_, '_>,
    text: &str,
    len: usize,
    kind: &'static str,
    line_number: u32,
    column: u32,
) -> ParseResult<usize> {
    enforce_numeric_literal(exec, text)?;
    let value = text.parse::<i64>().map_err(|_| {
        exec.format_failure(ObjFailure::invalid_index(
            kind,
            "invalid-integer",
            line_number,
            column,
        ))
    })?;
    if value == 0 {
        return Err(exec.format_failure(ObjFailure::invalid_index(
            kind,
            "zero",
            line_number,
            column,
        )));
    }

    let resolved = if value > 0 {
        value - 1
    } else {
        len as i64 + value
    };
    if resolved < 0 || resolved >= len as i64 {
        return Err(exec.format_failure(ObjFailure::invalid_index(
            kind,
            "out-of-range",
            line_number,
            column,
        )));
    }
    Ok(resolved as usize)
}

fn parse_f32(
    context: &mut ParseContext<'_, '_>,
    subject: &'static str,
    token: Token<'_>,
    line_number: u32,
) -> ParseResult<f32> {
    enforce_numeric_literal(context, token.text)?;
    let value = token.text.parse::<f32>().map_err(|_| {
        context.format_failure(ObjFailure::invalid_float(
            subject,
            line_number,
            token.column,
        ))
    })?;
    if !value.is_finite() {
        return Err(context.format_failure(ObjFailure::non_finite(
            subject,
            line_number,
            token.column,
        )));
    }
    Ok(value)
}

fn enforce_numeric_literal(exec: &mut ParseContext<'_, '_>, text: &str) -> ParseResult<()> {
    exec.enforce_resource_limit(
        "obj-number-bytes",
        usize_amount(exec, text.len(), "obj-number-bytes")?,
        MAX_NUMERIC_LITERAL_BYTES as u64,
    )
}

fn trailing_text_after_first_token<'line>(
    line: &'line str,
    tokens: &[Token<'line>],
) -> Option<&'line str> {
    let first_value = tokens.get(1)?;
    let last_value = tokens.last()?;
    line.get(first_value.start()..last_value.end())
}

fn trailing_token_range(tokens: &[Token<'_>]) -> Option<std::ops::Range<usize>> {
    let first_value = tokens.get(1)?;
    let last_value = tokens.last()?;
    Some(first_value.start()..last_value.end())
}

fn is_unsupported_statement(keyword: &str) -> bool {
    matches!(
        keyword,
        "curv"
            | "curv2"
            | "surf"
            | "parm"
            | "trim"
            | "hole"
            | "scrv"
            | "sp"
            | "end"
            | "cstype"
            | "deg"
            | "bmat"
            | "step"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_obj_records_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}

        assert_send_sync::<VertexReference>();
        assert_send_sync::<StateNameId>();
        assert_send_sync::<MaterialNameId>();
    }
}
