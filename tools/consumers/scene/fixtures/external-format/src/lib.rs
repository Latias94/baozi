#![forbid(unsafe_code)]

//! A downstream test format, independent of built-in parsers and integration APIs.
//!
//! Little-endian documents contain `BXSC`, version u8, exit u8, vertex/triangle counts u32,
//! a u16-byte-length UTF-8 material reference, F64 XYZ vertices, U32 triangle indices, then
//! F64 UV pairs for every corner. A material contains `BXMT`, version u8, binding count u16,
//! and (role u8, optional u8, length-prefixed reference) entries. Roles 0/1 are Diffuse/Specular.
//! The `.mtl` fixture is this test dialect, not Wavefront MTL. References use their declaring
//! document's host-issued origin; image bytes remain encoded and uninterpreted.
//!
//! Exit 0 succeeds, 1 errors after submission, 2 panics after submission, and 3 deliberately
//! catches a required dependency failure. Exit 4 reads `advisory.txt` relative to the primary
//! asset and emits a warning for its first `note ` record. The sole typed option is a nonzero
//! U32 vertex cap.

use baozi_core::{FormatId, MaterialAssignment};
use baozi_import::authoring::{
    AlphaMode, AttributeDomain, AttributeSemantic, AuthoredTransform, AuthoringRange,
    ColorInterpretation, GeometryAttributeAuthoring, GeometryLogicalMeshAuthoring,
    GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
    ImageAuthoring, ImageLocalId, LogicalMeshLocalId, MaterialAuthoring, MaterialBindingAuthoring,
    MaterialFactors, MaterialLocalId, NodeAuthoringNode, NodeLocalId, Presence,
    ResourceIdentityLocalId, SamplerAuthoring, SamplerLocalId, SceneAuthoringBatch, ShadingModel,
    TextureAuthoring, TextureBlendOperation, TextureChannelSwizzle, TextureLocalId, TextureRole,
    TextureStrength, TextureTransform,
};
use baozi_import::{
    CapabilityStatus, CompiledOptions, DependencyRequirement, DependencyRoleId, DetectionOutcome,
    DetectionResult, DetectionScope, DiagnosticByteRange, DiagnosticCode, DiagnosticSeverity,
    Format, FormatCapability, FormatDescriptor, FormatEncoding, FormatFailureDetailSink,
    FormatFailureEvidenceProducer, FormatOptionEnvelope, FormatOptionEnvelopeError,
    FormatOptionLayers, FormatOptionSchema, FormatOptionSchemaId, FormatOptionSchemaKey,
    ImportProgressPhase, ImportWorkClass, MeteredVec, OptionCompileError, OptionCompileScope,
    ParseContext, ParseResult, Probe, ReadConfidence, ReadHint, RegistryBuildScope, TextBomPolicy,
    TextControlPolicy, TextDecodingMode, TextHardCaps, TextInputOptions, TextLexicalMode,
    TextNewline, TextProfile, TextSourceEncoding,
};
use std::convert::Infallible;
use std::num::NonZeroU32;

pub const FORMAT_ID: &str = "dev.baozi.consumer.external";
const MAGIC: &[u8; 4] = b"BXSC";
const VERSION: u8 = 1;
const DEFAULT_VERTEX_CAP: u32 = 4;

pub fn format_id() -> FormatId {
    FormatId::new(FORMAT_ID).expect("static format ID")
}

pub fn option_schema() -> FormatOptionSchema {
    FormatOptionSchema::new(
        FormatOptionSchemaKey::new(
            format_id(),
            FormatOptionSchemaId::new("vertex-cap").expect("static schema ID"),
        ),
        NonZeroU32::new(1).unwrap(),
    )
}

pub fn vertex_cap(cap: NonZeroU32) -> Result<FormatOptionEnvelope, FormatOptionEnvelopeError> {
    option_schema().envelope_from_canonical_payload(cap.get().to_le_bytes())
}

#[derive(Debug, Clone, Copy)]
pub struct ExternalOptions {
    max_vertices: u32,
}

pub struct ExternalFormat;

impl Format for ExternalFormat {
    type Options = ExternalOptions;

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(format_id(), "Independent binary fixture")
            .extensions(["bxscene"])
            .encoding(FormatEncoding::Binary)
            .text_profile(TextProfile::from_static(
                TextHardCaps::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX).expect("positive caps"),
                &[TextSourceEncoding::Utf8],
                TextBomPolicy::Accepted,
                &[TextNewline::Lf, TextNewline::CrLf],
                TextLexicalMode::Utf8Document,
                &[TextDecodingMode::RejectInvalid],
                TextControlPolicy::RejectAll,
            ))
            .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
            .dependency_roles([
                (role("material.library"), DependencyRequirement::Required),
                (role("model.note"), DependencyRequirement::Required),
                (role("texture.required"), DependencyRequirement::Required),
                (role("texture.optional"), DependencyRequirement::Optional),
            ])
            .build()
            .expect("static descriptor")
    }

    fn option_schema(&self) -> Option<FormatOptionSchema> {
        Some(option_schema())
    }

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        scope.finish(
            ExternalOptions {
                max_vertices: DEFAULT_VERTEX_CAP,
            },
            4,
        )
    }

    fn compile_options(
        &self,
        scope: &mut OptionCompileScope<'_>,
        defaults: &Self::Options,
        layers: FormatOptionLayers<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        let mut options = *defaults;
        for payload in [layers.preset(), layers.caller()].into_iter().flatten() {
            let bytes = scope.reader(payload).read_remaining()?;
            let bytes: [u8; 4] = bytes.try_into().map_err(|_| {
                OptionCompileError::invalid_payload("vertex-cap", "expected one little-endian U32")
            })?;
            let cap = u32::from_le_bytes(bytes);
            if cap == 0 {
                return Err(OptionCompileError::invalid_payload(
                    "vertex-cap",
                    "cap must be nonzero",
                ));
            }
            options.max_vertices = cap;
        }
        scope.finish(options, 4)
    }

    fn detect(
        &self,
        probe: &Probe<'_>,
        _: &ReadHint,
        scope: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        scope.with_work(4, || {
            Ok(if probe.bytes().starts_with(MAGIC) {
                DetectionOutcome::Match(ReadConfidence::Certain)
            } else if !probe.is_complete() && MAGIC.starts_with(probe.bytes()) {
                DetectionOutcome::Inconclusive(baozi_import::DetectionInconclusive::ProbeExhausted)
            } else {
                DetectionOutcome::NoMatch
            })
        })
    }

    fn parse(
        &self,
        options: &Self::Options,
        context: &mut ParseContext<'_, '_>,
    ) -> ParseResult<()> {
        parse(context, options)
    }
}

struct Failure {
    code: &'static str,
    offset: usize,
}

impl FormatFailureEvidenceProducer for Failure {
    fn code(&self) -> &str {
        self.code
    }

    fn visit_details(&self, sink: &mut dyn FormatFailureDetailSink) {
        sink.unsigned("byte_offset", self.offset as u64);
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn take(&mut self, context: &mut ParseContext<'_, '_>, count: usize) -> ParseResult<&'a [u8]> {
        let value = self
            .bytes
            .get(self.offset..)
            .and_then(|tail| tail.get(..count))
            .ok_or_else(|| {
                context.format_failure(Failure {
                    code: "external.truncated",
                    offset: self.offset,
                })
            })?;
        self.offset += count;
        Ok(value)
    }

    fn u8(&mut self, context: &mut ParseContext<'_, '_>) -> ParseResult<u8> {
        Ok(self.take(context, 1)?[0])
    }

    fn u16(&mut self, context: &mut ParseContext<'_, '_>) -> ParseResult<u16> {
        Ok(u16::from_le_bytes(
            self.take(context, 2)?.try_into().unwrap(),
        ))
    }

    fn u32(&mut self, context: &mut ParseContext<'_, '_>) -> ParseResult<u32> {
        Ok(u32::from_le_bytes(
            self.take(context, 4)?.try_into().unwrap(),
        ))
    }

    fn numeric_span(
        &mut self,
        context: &mut ParseContext<'_, '_>,
        count: u32,
        lanes: usize,
        width: usize,
    ) -> ParseResult<&'a [u8]> {
        context.charge(ImportWorkClass::WorkUnits, 1)?;
        let start = self.offset;
        let end = usize::try_from(count)
            .ok()
            .and_then(|count| count.checked_mul(lanes))
            .and_then(|count| count.checked_mul(width))
            .and_then(|count| start.checked_add(count));
        let bytes = end
            .and_then(|end| self.bytes.get(start..end))
            .ok_or_else(|| {
                context.format_failure(Failure {
                    code: "external.truncated",
                    // Match the original scalar reads, including partially present scalars.
                    offset: start + (self.bytes.len() - start) / width * width,
                })
            })?;
        self.offset += bytes.len();
        Ok(bytes)
    }

    fn reference(&mut self, context: &mut ParseContext<'_, '_>) -> ParseResult<&'a str> {
        let len = usize::from(self.u16(context)?);
        context.enforce_resource_limit(
            "external-reference-bytes",
            len as u64,
            context.limits().max_token_bytes as u64,
        )?;
        context.charge(ImportWorkClass::WorkUnits, len as u64)?;
        let bytes = self.take(context, len)?;
        std::str::from_utf8(bytes).map_err(|_| {
            context.format_failure(Failure {
                code: "external.invalid_reference",
                offset: self.offset - len,
            })
        })
    }

    fn header(&mut self, context: &mut ParseContext<'_, '_>, magic: &[u8; 4]) -> ParseResult<()> {
        if self.take(context, 4)? != magic || self.u8(context)? != VERSION {
            return Err(context.format_failure(Failure {
                code: "external.invalid_header",
                offset: 0,
            }));
        }
        Ok(())
    }

    fn finish(&self, context: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        if self.offset != self.bytes.len() {
            return Err(context.format_failure(Failure {
                code: "external.trailing_bytes",
                offset: self.offset,
            }));
        }
        Ok(())
    }
}

fn f64_source(bytes: &[u8]) -> impl Fn(usize, &mut [f64]) -> Result<usize, Infallible> + '_ {
    move |scalar_offset, destination: &mut [f64]| {
        let count = destination
            .len()
            .min((bytes.len() / 8).saturating_sub(scalar_offset));
        for (index, value) in destination[..count].iter_mut().enumerate() {
            let start = (scalar_offset + index) * 8;
            *value = f64::from_le_bytes(bytes[start..start + 8].try_into().unwrap());
        }
        Ok(count)
    }
}

fn u32_source(bytes: &[u8]) -> impl Fn(usize, &mut [u32]) -> Result<usize, Infallible> + '_ {
    move |scalar_offset, destination: &mut [u32]| {
        let count = destination
            .len()
            .min((bytes.len() / 4).saturating_sub(scalar_offset));
        for (index, value) in destination[..count].iter_mut().enumerate() {
            let start = (scalar_offset + index) * 4;
            *value = u32::from_le_bytes(bytes[start..start + 4].try_into().unwrap());
        }
        Ok(count)
    }
}

fn role(name: &str) -> DependencyRoleId {
    DependencyRoleId::new(name).expect("static dependency role")
}

fn read_note(context: &mut ParseContext<'_, '_>) -> ParseResult<()> {
    let origin = context.root_origin();
    let outcome = context.dependency(&origin, &role("model.note"), "advisory.txt")?;
    let note = context.into_available_dependency(outcome)?;
    let options = TextInputOptions::new(TextDecodingMode::RejectInvalid, "external-note")
        .with_raw_limit("external-note", context.limits().max_dependency_asset_bytes);
    let location = context
        .with_conformed_text_input(note.diagnostic_source(), options, |context, input, _| {
            let mut lines = input.lines();
            while let Some(line) = lines.next(context)? {
                let prefix = "note ";
                if line.text().starts_with(prefix) {
                    let content = line.raw_content_range();
                    let span = DiagnosticByteRange::new(
                        content.start() + prefix.len() as u64,
                        content.end(),
                    )
                    .expect("note prefix fits in its source line");
                    return Ok(line.diagnostic_location(span));
                }
            }
            Ok(None)
        })?
        .map_err(|violation| {
            context.format_failure(Failure {
                code: "external.invalid_note",
                offset: violation
                    .raw_range()
                    .map_or(0, |range| range.start() as usize),
            })
        })?;
    if let Some(location) = location {
        context.emit_text_diagnostic_with(
            DiagnosticSeverity::Warning,
            DiagnosticCode::new("external.advisory_note").expect("static diagnostic code"),
            ImportProgressPhase::Decode,
            location,
            Some("/note"),
            |details| details.boolean("advisory", true),
            format_args!("advisory record in the model's note sidecar"),
        )?;
    }
    Ok(())
}

struct Appearance<'session> {
    images: MeteredVec<'session, ImageAuthoring<'static>>,
    textures: MeteredVec<'session, TextureAuthoring>,
    bindings: MeteredVec<'session, MaterialBindingAuthoring<'static>>,
}

fn read_material<'session>(
    context: &mut ParseContext<'session, '_>,
    reference: &str,
    exit: u8,
) -> ParseResult<Option<Appearance<'session>>> {
    let origin = context.root_origin();
    let dependency = context.dependency(&origin, &role("material.library"), reference)?;
    let material = context.into_available_dependency(dependency)?;
    context.resource(&material)?;
    let mut cursor = Cursor::new(material.bytes());
    cursor.header(context, b"BXMT")?;
    let count = usize::from(cursor.u16(context)?);
    let mut appearance = Appearance {
        images: context.vec("external-images"),
        textures: context.vec("external-textures"),
        bindings: context.vec("external-bindings"),
    };
    let mut textures = context
        .ordered_map::<ResourceIdentityLocalId, TextureLocalId>("external-resource-textures");
    for _ in 0..count {
        context.charge(ImportWorkClass::WorkUnits, 1)?;
        let texture_role = match cursor.u8(context)? {
            0 => TextureRole::Diffuse,
            1 => TextureRole::Specular,
            _ => {
                return Err(context.format_failure(Failure {
                    code: "external.invalid_material",
                    offset: cursor.offset - 1,
                }));
            }
        };
        let dependency_role = match cursor.u8(context)? {
            0 => role("texture.required"),
            1 => role("texture.optional"),
            _ => {
                return Err(context.format_failure(Failure {
                    code: "external.invalid_material",
                    offset: cursor.offset - 1,
                }));
            }
        };
        let reference = cursor.reference(context)?;
        let outcome = match context.dependency(&material.origin(), &dependency_role, reference) {
            Ok(outcome) => outcome,
            Err(_failure) if exit == 3 => return Ok(None),
            Err(failure) => return Err(failure),
        };
        let Ok(snapshot) = outcome.into_result() else {
            continue;
        };
        let resource = context.resource(&snapshot)?;
        let texture = if let Some(texture) = textures.get(&resource) {
            *texture
        } else {
            let index = u32::try_from(appearance.images.len()).map_err(|_| {
                context.resource_limit_exceeded("external-images", u64::from(u32::MAX))
            })?;
            let texture = TextureLocalId::new(index);
            context.push(
                &mut appearance.images,
                ImageAuthoring::session_resource(resource, Presence::Absent),
            )?;
            context.push(
                &mut appearance.textures,
                TextureAuthoring::new(ImageLocalId::new(index), SamplerLocalId::new(0)),
            )?;
            context.insert(&mut textures, resource, texture)?;
            texture
        };
        let binding = MaterialBindingAuthoring::try_from_parts(
            texture,
            texture_role,
            0,
            TextureChannelSwizzle::RGB,
            ColorInterpretation::SrgbColor,
            TextureTransform::IDENTITY,
            TextureStrength::try_new(1.0).unwrap(),
            TextureBlendOperation::Replace,
            None,
        )
        .expect("fixed binding semantics");
        context.push(&mut appearance.bindings, binding)?;
    }
    cursor.finish(context)?;
    Ok(Some(appearance))
}

fn parse(context: &mut ParseContext<'_, '_>, options: &ExternalOptions) -> ParseResult<()> {
    let mut cursor = Cursor::new(context.primary_bytes());
    cursor.header(context, MAGIC)?;
    let exit = cursor.u8(context)?;
    if exit > 4 {
        return Err(context.format_failure(Failure {
            code: "external.invalid_exit",
            offset: 5,
        }));
    }
    let vertices = cursor.u32(context)?;
    let triangles = cursor.u32(context)?;
    context.enforce_resource_limit(
        "external-vertex-cap",
        u64::from(vertices),
        u64::from(options.max_vertices),
    )?;
    context.enforce_resource_limit(
        "max_vertices",
        u64::from(vertices),
        context.limits().max_vertices as u64,
    )?;
    context.enforce_resource_limit(
        "max_faces",
        u64::from(triangles),
        context.limits().max_faces as u64,
    )?;
    let corners = triangles
        .checked_mul(3)
        .ok_or_else(|| context.resource_limit_exceeded("external-corners", u64::from(u32::MAX)))?;
    context.charge_batch([
        (ImportWorkClass::Vertices, u64::from(vertices)),
        (ImportWorkClass::Faces, u64::from(triangles)),
        (ImportWorkClass::TopologyCells, u64::from(corners)),
        (ImportWorkClass::AttributeStreams, 2),
        (
            ImportWorkClass::AttributeCells,
            u64::from(vertices) + u64::from(corners),
        ),
    ])?;
    let reference = cursor.reference(context)?;
    let positions = f64_source(cursor.numeric_span(context, vertices, 3, 8)?);
    let indices = u32_source(cursor.numeric_span(context, corners, 1, 4)?);
    let uvs = f64_source(cursor.numeric_span(context, corners, 2, 8)?);
    context.charge(ImportWorkClass::WorkUnits, 1)?;
    cursor.finish(context)?;
    let Some(appearance) = read_material(context, reference, exit)? else {
        // Deliberately hide the dependency error: terminal host state must still reject success.
        return Ok(());
    };
    if exit == 4 {
        read_note(context)?;
    }
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Absent,
        Presence::Absent,
    )];
    let mut attributes = [
        GeometryAttributeAuthoring::f64_source(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            vertices,
            &positions,
        ),
        GeometryAttributeAuthoring::f64_source(
            AttributeSemantic::Texcoord(0),
            AttributeDomain::Corner,
            2,
            corners,
            &uvs,
        ),
    ];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        MaterialAssignment::Authored(MaterialLocalId::new(0)),
        AuthoringRange::new(0, 2),
    )
    .with_indices_source(corners, &indices)];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let samplers = [SamplerAuthoring::implicit_default()];
    let materials = [MaterialAuthoring::try_from_parts(
        AuthoringRange::new(0, appearance.bindings.len() as u32),
        ShadingModel::Unlit,
        AlphaMode::Opaque,
        false,
        MaterialFactors::empty(),
    )
    .expect("fixed material semantics")];
    context.submit(
        SceneAuthoringBatch::from_nodes(Presence::Present(&roots), &nodes)
            .with_geometry(&meshes, &primitives, &mut attributes, &instances)
            .with_appearance(
                appearance.images.as_slice(),
                &samplers,
                appearance.textures.as_slice(),
                appearance.bindings.as_slice(),
                &materials,
            ),
    )?;
    match exit {
        1 => Err(context.format_failure(Failure {
            code: "external.after_submit",
            offset: cursor.offset,
        })),
        2 => panic!("external fixture requested a panic after submission"),
        _ => Ok(()),
    }
}
