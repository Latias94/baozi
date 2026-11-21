//! Numeric record shapes are selected before interpreting optional components.

use baozi_import::{ImportWorkClass, ParseContext, ParseResult};

use super::{
    ObjFailure, ObjParser, ParsedTexcoord, ParsedVertexColor, PrimitiveKind, RecordChannels, Token,
    Vec3, VertexReference, enforce_vertex_reference, parse_f32, resolve_index,
};

impl<'session> ObjParser<'session, '_> {
    pub(super) fn parse_point_or_line(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        tokens: &[Token<'_>],
        line_number: u32,
    ) -> ParseResult<()> {
        let is_line = tokens[0].text == "l";
        let count = tokens.len() - 1;
        if count < if is_line { 2 } else { 1 } {
            return Err(context.format_failure(ObjFailure::statement(
                "point-or-line",
                "too-few-vertices",
                line_number,
                tokens[0].column,
            )));
        }
        context.charge(ImportWorkClass::TopologyCells, count as u64)?;
        let first_vertex = self.parsed.vertex_references.len();
        let mut channels = RecordChannels::EMPTY;
        context.reserve(&mut self.parsed.vertex_references, count)?;
        for chunk in tokens[1..].chunks(64) {
            context.poll()?;
            for token in chunk {
                enforce_vertex_reference(context, token.text)?;
                let mut parts = token.text.split(['/']);
                let position = parts.next().unwrap_or_default();
                let texcoord = parts.next();
                if position.is_empty()
                    || parts.next().is_some()
                    || (!is_line && texcoord.is_some())
                    || texcoord == Some("")
                {
                    return Err(context.format_failure(ObjFailure::statement(
                        "point-or-line",
                        "invalid-vertex-reference",
                        line_number,
                        token.column,
                    )));
                }
                let position = resolve_index(
                    context,
                    position,
                    self.parsed.positions.len(),
                    "position",
                    line_number,
                    token.column,
                )?;
                let texcoord = texcoord
                    .map(|value| {
                        resolve_index(
                            context,
                            value,
                            self.parsed.texcoords.len(),
                            "texcoord",
                            line_number,
                            token.column,
                        )
                    })
                    .transpose()?;
                let vertex = VertexReference {
                    position,
                    texcoord,
                    normal: None,
                };
                channels.observe(vertex, &self.parsed);
                self.parsed.vertex_references.try_push_reserved(vertex)?;
            }
        }
        self.push_primitive(
            context,
            if is_line {
                PrimitiveKind::Lines
            } else {
                PrimitiveKind::Points
            },
            first_vertex..self.parsed.vertex_references.len(),
            channels,
        )
    }

    pub(super) fn parse_position(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        tokens: &[Token<'_>],
        line_number: u32,
    ) -> ParseResult<()> {
        require_record_components(context, tokens, &[3, 4, 6, 7], "position", line_number)?;
        context.charge(ImportWorkClass::Vertices, 1)?;
        let components = tokens.len() - 1;
        let mut position = Vec3::new(
            parse_f32(context, "position", tokens[1], line_number)?,
            parse_f32(context, "position", tokens[2], line_number)?,
            parse_f32(context, "position", tokens[3], line_number)?,
        );
        if components == 4 {
            let weight = parse_f32(context, "position-weight", tokens[4], line_number)?;
            if weight == 0.0 {
                return Err(context.format_failure(ObjFailure::statement(
                    "position-weight",
                    "zero-homogeneous-weight",
                    line_number,
                    tokens[4].column,
                )));
            }
            position = Vec3::new(
                position.x / weight,
                position.y / weight,
                position.z / weight,
            );
            if !position.is_finite() {
                return Err(context.format_failure(ObjFailure::non_finite(
                    "homogeneous-position",
                    line_number,
                    tokens[4].column,
                )));
            }
        }
        let color = if matches!(components, 6 | 7) {
            context.charge(ImportWorkClass::AttributeCells, 1)?;
            Some(ParsedVertexColor {
                values: [
                    parse_f32(context, "vertex-color", tokens[4], line_number)?,
                    parse_f32(context, "vertex-color", tokens[5], line_number)?,
                    parse_f32(context, "vertex-color", tokens[6], line_number)?,
                    if components == 7 {
                        parse_f32(context, "vertex-color", tokens[7], line_number)?
                    } else {
                        1.0
                    },
                ],
                components: (components - 3) as u32,
            })
        } else {
            None
        };
        if let Some(colors) = self.parsed.colors.as_mut() {
            context.push(colors, color.unwrap_or(ParsedVertexColor::MISSING))?;
        } else if let Some(color) = color {
            let mut colors = context.vec("obj-source-vertex-colors");
            context.resize(
                &mut colors,
                self.parsed.positions.len(),
                ParsedVertexColor::MISSING,
            )?;
            context.push(&mut colors, color)?;
            self.parsed.colors = Some(colors);
        }
        context.push(&mut self.parsed.positions, position)
    }

    pub(super) fn parse_texcoord(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        tokens: &[Token<'_>],
        line_number: u32,
    ) -> ParseResult<()> {
        require_record_components(context, tokens, &[2, 3], "texcoord", line_number)?;
        context.charge(ImportWorkClass::AttributeCells, 1)?;
        let lanes = if tokens.len() == 4 { 3 } else { 2 };
        let values = [
            parse_f32(context, "texcoord", tokens[1], line_number)?,
            parse_f32(context, "texcoord", tokens[2], line_number)?,
            if lanes == 3 {
                parse_f32(context, "texcoord", tokens[3], line_number)?
            } else {
                0.0
            },
        ];
        context.push(&mut self.parsed.texcoords, ParsedTexcoord { values, lanes })
    }

    pub(super) fn parse_normal(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        tokens: &[Token<'_>],
        line_number: u32,
    ) -> ParseResult<()> {
        require_record_components(context, tokens, &[3], "normal", line_number)?;
        context.charge(ImportWorkClass::AttributeCells, 1)?;
        let normal = [
            parse_f32(context, "normal", tokens[1], line_number)?,
            parse_f32(context, "normal", tokens[2], line_number)?,
            parse_f32(context, "normal", tokens[3], line_number)?,
        ];
        context.push(&mut self.parsed.normals, normal)
    }
}

fn require_record_components(
    exec: &mut ParseContext<'_, '_>,
    tokens: &[Token<'_>],
    allowed: &[usize],
    subject: &'static str,
    line_number: u32,
) -> ParseResult<()> {
    let components = tokens.len().saturating_sub(1);
    let reason = if components < allowed[0] {
        "missing-components"
    } else if allowed.contains(&components) {
        return Ok(());
    } else {
        "unsupported-component-count"
    };
    Err(exec.format_failure(ObjFailure::statement(
        subject,
        reason,
        line_number,
        tokens.first().map_or(1, |token| token.column),
    )))
}
