use crate::{PlyFailure, PlyFailureCode};
use baozi_import::authoring::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, AttributeDomain, AttributeSemantic,
    AuthoredTransform, AuthoringRange, CustomAttributeSemantic, DeformationAuthoringBatch,
    ExtensionValueRef, GeometryAttributeAuthoring, GeometryAuthoringBatch,
    GeometryLogicalMeshAuthoring, GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring,
    GeometryTopologyAuthoring, LogicalMeshLocalId, MetadataAuthoringBatch, MetadataAuthoringEntry,
    NamespacedName, NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId, Presence,
    ProfileAuthoringBatch, ProfileOwner, SceneAuthoringBatch, SceneSpace, SpatialAuthoringBatch,
};
use baozi_import::{
    DiagnosticByteRange, DiagnosticCode, ImportWorkClass, MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS,
    MeteredString, MeteredVec, ParseContext, ParseFailure, ParseResult, SourceScopeEntityKind,
    TextConformanceViolation, TextConformanceViolationKind, TextDecodingMode,
    TextDiagnosticLocation, TextInputOptions, TextInputRecordCursor,
};
use std::cell::RefCell;

const TEXT_SCAN_QUANTUM: usize = 4 * 1024;
const MAX_NUMERIC_LITERAL_BYTES: usize = TEXT_SCAN_QUANTUM;
const MESH_NAME: &str = "PLY Mesh";
const NODE_NAME: &str = "PLY";

pub(crate) fn read_ply(context: &mut ParseContext<'_, '_>) -> ParseResult<()> {
    let limits = context.limits();
    let bytes = context.primary_bytes();
    let source = context.diagnostic_source();
    let options = TextInputOptions::new(TextDecodingMode::RejectInvalid, "ply-text-input")
        .with_decoded_resource("ply-decoded-text-record")
        .with_line_resource("max_line_bytes")
        .with_line_index_resource("ply-line-index-bytes");
    let mut text = match context.text_input_record_cursor(source, options)? {
        Ok(text) => text,
        Err(violation) => {
            return Err(text_conformance_failure(
                context,
                AsciiTextSurface::Header,
                violation,
            ));
        }
    };
    let header = parse_header(context, bytes, &mut text)?;
    let decoded_utf8_bytes = match header.format {
        PlyFormat::Ascii => bytes.len(),
        PlyFormat::BinaryLittleEndian | PlyFormat::BinaryBigEndian => header.data_start,
    };
    context.enforce_resource_limit(
        "ply-decoded-utf8-bytes",
        usize_amount(context, decoded_utf8_bytes, "ply-decoded-utf8-bytes")?,
        limits.max_decoded_utf8_bytes,
    )?;
    let parsed = parse_body(context, bytes, &header, &mut text)?;
    scene_from_parsed(context, header, parsed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlyFormat {
    Ascii,
    BinaryLittleEndian,
    BinaryBigEndian,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScalarType {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

enum Property<'session> {
    Scalar {
        name: MeteredString<'session>,
        ty: ScalarType,
        custom_attribute: Option<usize>,
        source_location: TextDiagnosticLocation<'session>,
    },
    List {
        name: MeteredString<'session>,
        count_ty: ScalarType,
        item_ty: ScalarType,
        source_location: TextDiagnosticLocation<'session>,
    },
}

struct Element<'session> {
    name: MeteredString<'session>,
    count: usize,
    properties: MeteredVec<'session, Property<'session>>,
    next_custom_attribute: usize,
    source_location: TextDiagnosticLocation<'session>,
}

struct Header<'session> {
    format: PlyFormat,
    elements: MeteredVec<'session, Element<'session>>,
    comments: MeteredVec<'session, MeteredString<'session>>,
    obj_infos: MeteredVec<'session, MeteredString<'session>>,
    data_start: usize,
}

struct ParsedPly<'session> {
    positions: GeometryStream<'session, 3>,
    normals: GeometryStream<'session, 3>,
    texcoords: GeometryStream<'session, 2>,
    colors: GeometryStream<'session, 4>,
    indices: MeteredVec<'session, u32>,
    face_vertex_counts: MeteredVec<'session, u32>,
    has_polygon: bool,
    custom_attributes: MeteredVec<'session, CustomAttributeAccumulator<'session>>,
    face: FaceAttributes<'session>,
}

struct FaceAttributes<'session> {
    normals: GeometryStream<'session, 3>,
    colors: GeometryStream<'session, 4>,
    texcoords: GeometryStream<'session, 2>,
    custom_attributes: MeteredVec<'session, CustomAttributeAccumulator<'session>>,
}

#[derive(Debug, Clone, Copy, Default)]
enum GeometryScalarWidth {
    #[default]
    F32,
    F64,
}

impl GeometryScalarWidth {
    fn with_component(self, ty: ScalarType) -> Self {
        match ty {
            ScalarType::F64 | ScalarType::I32 | ScalarType::U32 => Self::F64,
            ScalarType::F32
            | ScalarType::I8
            | ScalarType::U8
            | ScalarType::I16
            | ScalarType::U16 => self,
        }
    }
}

enum GeometryStream<'session, const LANES: usize> {
    F32(MeteredVec<'session, [f32; LANES]>),
    F64(MeteredVec<'session, [f64; LANES]>),
}

impl<'session, const LANES: usize> GeometryStream<'session, LANES> {
    fn new(
        ctx: &mut ParseContext<'session, '_>,
        width: GeometryScalarWidth,
        capacity: usize,
        label: &'static str,
    ) -> ParseResult<Self> {
        match width {
            GeometryScalarWidth::F32 => {
                let mut values = ctx.vec(label);
                if capacity != 0 {
                    ctx.reserve(&mut values, capacity)?;
                }
                Ok(Self::F32(values))
            }
            GeometryScalarWidth::F64 => {
                let mut values = ctx.vec(label);
                if capacity != 0 {
                    ctx.reserve(&mut values, capacity)?;
                }
                Ok(Self::F64(values))
            }
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::F32(values) => values.len(),
            Self::F64(values) => values.len(),
        }
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn reserve(
        &mut self,
        ctx: &mut ParseContext<'session, '_>,
        additional: usize,
    ) -> ParseResult<()> {
        match self {
            Self::F32(values) => {
                if values.capacity() - values.len() < additional {
                    ctx.reserve(values, additional)?;
                }
            }
            Self::F64(values) => {
                if values.capacity() - values.len() < additional {
                    ctx.reserve(values, additional)?;
                }
            }
        }
        Ok(())
    }

    fn try_push_reserved(
        &mut self,
        ctx: &mut ParseContext<'session, '_>,
        tuple: [f64; LANES],
    ) -> ParseResult<()> {
        match self {
            Self::F32(values) => {
                let output = tuple.map(|value| value as f32);
                // The declared F32/small-integer components must round-trip exactly, including -0.
                if tuple
                    .iter()
                    .zip(output)
                    .any(|(source, output)| source.to_bits() != f64::from(output).to_bits())
                {
                    return Err(format_failure(
                        ctx,
                        PlyFailureCode::InternalInvariant,
                        "PLY geometry component does not fit its declared storage width exactly",
                        None,
                        Some("geometry-scalar-width"),
                    ));
                }
                values.try_push_reserved(output)
            }
            Self::F64(values) => values.try_push_reserved(tuple),
        }
    }

    fn authoring(
        &self,
        semantic: AttributeSemantic,
        domain: AttributeDomain,
    ) -> GeometryAttributeAuthoring<'_> {
        match self {
            Self::F32(values) => GeometryAttributeAuthoring::f32(
                semantic,
                domain,
                LANES as u8,
                values.as_slice().as_flattened(),
                Presence::Absent,
            ),
            Self::F64(values) => GeometryAttributeAuthoring::f64(
                semantic,
                domain,
                LANES as u8,
                values.as_slice().as_flattened(),
            ),
        }
    }
}

struct CustomAttributeAccumulator<'session> {
    semantic: CustomAttributeSemantic,
    domain: AttributeDomain,
    data: RefCell<CustomAttributeData<'session>>,
}

enum CustomAttributeData<'session> {
    F32(MeteredVec<'session, f32>),
    F64(MeteredVec<'session, f64>),
    U32(MeteredVec<'session, u32>),
    I32(MeteredVec<'session, i32>),
}

struct CustomAttributeStorage<'session> {
    semantic: CustomAttributeSemantic,
    domain: AttributeDomain,
    data: CustomAttributeData<'session>,
}

struct PendingMetadata<'session> {
    key: MeteredString<'session>,
    value: MeteredString<'session>,
}

#[derive(Debug, Clone, Copy, Default)]
struct ElementChannels {
    normals: bool,
    texcoords: bool,
    colors: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct ElementPropertyProfile {
    channels: ElementChannels,
    position_width: GeometryScalarWidth,
    normal_width: GeometryScalarWidth,
    texcoord_width: GeometryScalarWidth,
    color_width: GeometryScalarWidth,
    custom_scalar_count: usize,
    stream_count: usize,
}

fn parse_header<'session, 'source>(
    ctx: &mut ParseContext<'session, '_>,
    bytes: &[u8],
    text: &mut TextInputRecordCursor<'session, 'source>,
) -> ParseResult<Header<'session>> {
    let limits = ctx.limits();
    let first = with_next_ascii_record(ctx, text, AsciiTextSurface::Header, |ctx, line, _, _| {
        if line != "ply" {
            return Err(ply_parse_error(
                ctx,
                PlyFailureCode::InvalidHeader,
                Some(0),
                "PLY header must start with 'ply'",
            ));
        }
        Ok(())
    })?;
    if first.is_none() {
        return Err(ply_parse_error(
            ctx,
            PlyFailureCode::InvalidHeader,
            None,
            "PLY input is empty",
        ));
    }

    let mut format = None;
    let mut elements = ctx.vec("ply-header-elements");
    let mut current_element: Option<Element<'session>> = None;
    let mut comments = ctx.vec("ply-header-comments");
    let mut obj_infos = ctx.vec("ply-header-obj-infos");
    let mut saw_vertex_element = false;
    let mut saw_face_element = false;

    let mut header_line_index = 0usize;
    loop {
        poll_collection(ctx, header_line_index)?;
        header_line_index = header_line_index
            .checked_add(1)
            .ok_or_else(|| ctx.resource_limit_exceeded("ply-header-lines", u64::MAX))?;
        let ended = with_next_ascii_record(
            ctx,
            text,
            AsciiTextSurface::Header,
            |ctx, line, line_offset, line_location| {
                if line.is_empty() {
                    return Ok(false);
                }
                if line == "end_header" {
                    if let Some(element) = current_element.take() {
                        ctx.push(&mut elements, element)?;
                    }
                    return Ok(true);
                }
                if let Some(comment) = line.strip_prefix("comment ") {
                    let comment = bounded_string(ctx, comment, "comment")?;
                    ctx.push(&mut comments, comment)?;
                    return Ok(false);
                }
                if let Some(info) = line.strip_prefix("obj_info ") {
                    let info = bounded_string(ctx, info, "obj_info")?;
                    ctx.push(&mut obj_infos, info)?;
                    return Ok(false);
                }
                let tokens = checked_tokens(ctx, line)?;
                match tokens.as_slice() {
                    ["format", value, version] => {
                        if format.is_some() {
                            return Err(ply_parse_error(
                                ctx,
                                PlyFailureCode::InvalidHeader,
                                Some(line_offset),
                                "PLY header has multiple format lines",
                            ));
                        }
                        if *version != "1.0" {
                            return Err(format_failure(
                                ctx,
                                PlyFailureCode::UnsupportedEncoding,
                                "unsupported PLY version",
                                Some(line_offset),
                                Some("format-version"),
                            ));
                        }
                        format = Some(match *value {
                            "ascii" => PlyFormat::Ascii,
                            "binary_little_endian" => PlyFormat::BinaryLittleEndian,
                            "binary_big_endian" => PlyFormat::BinaryBigEndian,
                            other => {
                                let _ = other;
                                return Err(format_failure(
                                    ctx,
                                    PlyFailureCode::UnsupportedEncoding,
                                    "unsupported PLY encoding",
                                    Some(line_offset),
                                    Some("format-encoding"),
                                ));
                            }
                        });
                    }
                    ["element", name, count] => {
                        if let Some(element) = current_element.take() {
                            ctx.push(&mut elements, element)?;
                        }
                        let count = parse_count(ctx, count, line_offset)?;
                        match *name {
                            "vertex" => {
                                if saw_vertex_element {
                                    return Err(ply_parse_error(
                                        ctx,
                                        PlyFailureCode::InvalidSchema,
                                        Some(line_offset),
                                        "multiple PLY vertex elements are not supported",
                                    ));
                                }
                                saw_vertex_element = true;
                                preflight_limit(
                                    ctx,
                                    count,
                                    limits.max_vertices,
                                    ImportWorkClass::Vertices,
                                )?;
                            }
                            "face" => {
                                if saw_face_element {
                                    return Err(ply_parse_error(
                                        ctx,
                                        PlyFailureCode::InvalidSchema,
                                        Some(line_offset),
                                        "multiple PLY face elements are not supported",
                                    ));
                                }
                                saw_face_element = true;
                                preflight_limit(
                                    ctx,
                                    count,
                                    limits.max_faces,
                                    ImportWorkClass::Faces,
                                )?;
                            }
                            _ => {}
                        }
                        current_element = Some(Element {
                            name: bounded_string(ctx, name, "element name")?,
                            count,
                            properties: ctx.vec("ply-header-properties"),
                            next_custom_attribute: 0,
                            source_location: line_location,
                        });
                    }
                    ["property", "list", count_ty, item_ty, name] => {
                        let Some(element) = current_element.as_mut() else {
                            return Err(ply_parse_error(
                                ctx,
                                PlyFailureCode::InvalidSchema,
                                Some(line_offset),
                                "PLY property appeared before an element",
                            ));
                        };
                        let property = Property::List {
                            name: bounded_string(ctx, name, "property name")?,
                            count_ty: parse_scalar_type(ctx, count_ty, line_offset)?,
                            item_ty: parse_scalar_type(ctx, item_ty, line_offset)?,
                            source_location: line_location,
                        };
                        ctx.push(&mut element.properties, property)?;
                    }
                    ["property", ty, name] => {
                        let Some(element) = current_element.as_mut() else {
                            return Err(ply_parse_error(
                                ctx,
                                PlyFailureCode::InvalidSchema,
                                Some(line_offset),
                                "PLY property appeared before an element",
                            ));
                        };
                        let name = bounded_string(ctx, name, "property name")?;
                        let custom_attribute = if matches!(element.name.as_str(), "vertex" | "face")
                            && !is_builtin_property(element.name.as_str(), name.as_str())
                        {
                            let slot = element.next_custom_attribute;
                            element.next_custom_attribute = {
                                slot.checked_add(1).ok_or_else(|| {
                                    resource_limit_failure(
                                        ctx,
                                        "max_vertex_attribute_streams_per_mesh",
                                        limits.max_vertex_attribute_streams_per_mesh,
                                    )
                                })?
                            };
                            Some(slot)
                        } else {
                            None
                        };
                        let property = Property::Scalar {
                            name,
                            ty: parse_scalar_type(ctx, ty, line_offset)?,
                            custom_attribute,
                            source_location: line_location,
                        };
                        ctx.push(&mut element.properties, property)?;
                    }
                    _ => {
                        return Err(format_failure(
                            ctx,
                            PlyFailureCode::InvalidHeader,
                            "unsupported PLY header line",
                            Some(line_offset),
                            Some("header-line"),
                        ));
                    }
                }
                Ok(false)
            },
        )?;
        let Some(ended) = ended else {
            return Err(ply_parse_error(
                ctx,
                PlyFailureCode::InvalidHeader,
                None,
                "PLY header has no end_header",
            ));
        };
        if ended {
            break;
        }
    }

    let offset = raw_offset_usize(ctx, text.raw_offset(), "ply-header-data-offset")?;

    validate_face_topology_schemas(ctx, elements.as_slice())?;

    let format = format.ok_or_else(|| {
        ply_parse_error(
            ctx,
            PlyFailureCode::InvalidHeader,
            None,
            "PLY header has no format line",
        )
    })?;
    if format != PlyFormat::Ascii {
        validate_binary_record_schema(ctx, elements.as_slice())?;
    }
    validate_record_budget(ctx, elements.as_slice())?;
    if format != PlyFormat::Ascii {
        validate_binary_minimum_payload(ctx, bytes, offset, elements.as_slice())?;
    }

    Ok(Header {
        format,
        elements,
        comments,
        obj_infos,
        data_start: offset,
    })
}

fn validate_face_topology_schemas(
    ctx: &mut ParseContext<'_, '_>,
    elements: &[Element],
) -> ParseResult<()> {
    for (element_index, element) in elements.iter().enumerate() {
        poll_collection(ctx, element_index)?;
        if element.name.as_str() != "face" {
            continue;
        }
        let mut topology_properties = 0usize;
        let mut topology_types = None;
        for (property_index, property) in element.properties.as_slice().iter().enumerate() {
            poll_collection(ctx, property_index)?;
            let Property::List {
                name,
                count_ty,
                item_ty,
                ..
            } = property
            else {
                continue;
            };
            if name.as_str() != "vertex_indices" && name.as_str() != "vertex_index" {
                continue;
            }
            topology_properties = topology_properties.checked_add(1).ok_or_else(|| {
                resource_limit_failure(ctx, "ply-face-topology-properties", usize::MAX)
            })?;
            topology_types.get_or_insert((*count_ty, *item_ty));
        }
        if topology_properties != 1 {
            return Err(ply_parse_error(
                ctx,
                PlyFailureCode::InvalidSchema,
                None,
                "PLY face element must declare exactly one topology list property ('vertex_indices' or 'vertex_index')",
            ));
        }
        let Some((count_ty, item_ty)) = topology_types else {
            return Err(format_failure(
                ctx,
                PlyFailureCode::InternalInvariant,
                "PLY topology schema disappeared after validation",
                None,
                Some("face-topology-schema"),
            ));
        };
        if !is_integer_scalar(count_ty) || !is_integer_scalar(item_ty) {
            return Err(format_failure(
                ctx,
                PlyFailureCode::InvalidSchema,
                "PLY face topology count and indices must use integer scalar types",
                None,
                Some("face-topology-types"),
            ));
        }
    }
    Ok(())
}

fn is_integer_scalar(ty: ScalarType) -> bool {
    !matches!(ty, ScalarType::F32 | ScalarType::F64)
}

fn validate_binary_record_schema(
    ctx: &mut ParseContext<'_, '_>,
    elements: &[Element],
) -> ParseResult<()> {
    for (element_index, element) in elements.iter().enumerate() {
        poll_collection(ctx, element_index)?;
        if element.count != 0 && element.properties.is_empty() {
            return Err(format_failure(
                ctx,
                PlyFailureCode::InvalidSchema,
                "PLY binary element with records has no properties",
                None,
                Some("zero-width-binary-element"),
            ));
        }
    }
    Ok(())
}

fn validate_record_budget(ctx: &mut ParseContext<'_, '_>, elements: &[Element]) -> ParseResult<()> {
    let limits = ctx.limits();
    let limit = usize_amount(ctx, limits.max_records, "ply-record-limit")?;
    let mut declared_records = 0_u64;
    for (element_index, element) in elements.iter().enumerate() {
        poll_collection(ctx, element_index)?;
        let count = usize_amount(ctx, element.count, "ply-record-count")?;
        let Some(next) = declared_records.checked_add(count) else {
            return Err(ctx.resource_limit_exceeded("max_records", limit));
        };
        declared_records = next;
    }
    ctx.enforce_resource_limit("max_records", declared_records, limit)
}

fn validate_binary_minimum_payload(
    ctx: &mut ParseContext<'_, '_>,
    bytes: &[u8],
    data_start: usize,
    elements: &[Element],
) -> ParseResult<()> {
    let mut minimum_payload_bytes = 0usize;

    for (element_index, element) in elements.iter().enumerate() {
        poll_collection(ctx, element_index)?;
        let mut minimum_record_bytes = 0usize;
        for (property_index, property) in element.properties.as_slice().iter().enumerate() {
            poll_collection(ctx, property_index)?;
            let property_bytes = match property {
                Property::Scalar { ty, .. } => scalar_width(*ty),
                Property::List { count_ty, .. } => scalar_width(*count_ty),
            };
            minimum_record_bytes = minimum_record_bytes
                .checked_add(property_bytes)
                .ok_or_else(|| {
                    resource_limit_failure(ctx, "ply-binary-payload-bytes", bytes.len())
                })?;
        }
        let element_bytes = minimum_record_bytes
            .checked_mul(element.count)
            .ok_or_else(|| resource_limit_failure(ctx, "ply-binary-payload-bytes", bytes.len()))?;
        minimum_payload_bytes = minimum_payload_bytes
            .checked_add(element_bytes)
            .ok_or_else(|| resource_limit_failure(ctx, "ply-binary-payload-bytes", bytes.len()))?;
    }

    let payload_bytes = bytes.len().checked_sub(data_start).ok_or_else(|| {
        ply_parse_error(
            ctx,
            PlyFailureCode::TruncatedPayload,
            Some(data_start),
            "PLY binary payload starts outside the input",
        )
    })?;
    if minimum_payload_bytes > payload_bytes {
        return Err(ply_parse_error(
            ctx,
            PlyFailureCode::TruncatedPayload,
            Some(data_start),
            "PLY binary payload is shorter than the declared element records require",
        ));
    }
    Ok(())
}

fn scalar_width(ty: ScalarType) -> usize {
    match ty {
        ScalarType::I8 | ScalarType::U8 => 1,
        ScalarType::I16 | ScalarType::U16 => 2,
        ScalarType::I32 | ScalarType::U32 | ScalarType::F32 => 4,
        ScalarType::F64 => 8,
    }
}

fn parse_body<'session, 'source>(
    ctx: &mut ParseContext<'session, '_>,
    bytes: &[u8],
    header: &Header<'session>,
    text: &mut TextInputRecordCursor<'session, 'source>,
) -> ParseResult<ParsedPly<'session>> {
    let limits = ctx.limits();
    let mut vertex_element = None;
    let mut face_element = None;
    for (element_index, element) in header.elements.as_slice().iter().enumerate() {
        poll_collection(ctx, element_index)?;
        match element.name.as_str() {
            "vertex" => vertex_element = Some(element),
            "face" => face_element = Some(element),
            _ => {}
        }
    }
    let Some(vertex_element) = vertex_element else {
        return Err(ply_parse_error(
            ctx,
            PlyFailureCode::InvalidSchema,
            None,
            "PLY has no vertex element",
        ));
    };
    if vertex_element.count == 0 {
        return Err(ply_parse_error(
            ctx,
            PlyFailureCode::InvalidSchema,
            None,
            "PLY vertex element is empty",
        ));
    }
    preflight_limit(ctx, 1, limits.max_meshes, ImportWorkClass::Meshes)?;
    preflight_limit(ctx, 1, limits.max_primitives, ImportWorkClass::Primitives)?;

    let vertex_count = vertex_element.count;
    let vertex_profile = element_property_profile(ctx, vertex_element, AttributeDomain::Vertex)?;
    let face_count = face_element.map_or(0, |element| element.count);
    let face_profile = match face_element.filter(|element| element.count != 0) {
        Some(element) => element_property_profile(ctx, element, AttributeDomain::Face)?,
        None => ElementPropertyProfile::default(),
    };
    let fixed_face_streams =
        face_profile.stream_count - usize::from(face_profile.channels.texcoords);
    validate_attribute_budget(
        ctx,
        vertex_count,
        vertex_profile.stream_count,
        face_count,
        fixed_face_streams,
        usize::from(face_profile.channels.texcoords),
    )?;
    let channels = vertex_profile.channels;
    let positions = GeometryStream::new(
        ctx,
        vertex_profile.position_width,
        vertex_count,
        "ply-positions",
    )?;
    let normals = GeometryStream::new(
        ctx,
        vertex_profile.normal_width,
        if channels.normals { vertex_count } else { 0 },
        "ply-normals",
    )?;
    let texcoords = GeometryStream::new(
        ctx,
        vertex_profile.texcoord_width,
        if channels.texcoords { vertex_count } else { 0 },
        "ply-texcoords",
    )?;
    let colors = GeometryStream::new(
        ctx,
        vertex_profile.color_width,
        if channels.colors { vertex_count } else { 0 },
        "ply-colors",
    )?;
    let mut face_vertex_counts = ctx.vec("ply-face-counts");
    ctx.reserve(&mut face_vertex_counts, face_count)?;
    let custom_attributes = custom_accumulators(
        ctx,
        vertex_element,
        vertex_profile.custom_scalar_count,
        AttributeDomain::Vertex,
    )?;
    let face_custom_attributes = match face_element.filter(|element| element.count != 0) {
        Some(element) => custom_accumulators(
            ctx,
            element,
            face_profile.custom_scalar_count,
            AttributeDomain::Face,
        )?,
        None => ctx.vec("ply-face-custom-attributes"),
    };
    let face_normals = GeometryStream::new(
        ctx,
        face_profile.normal_width,
        if face_profile.channels.normals {
            face_count
        } else {
            0
        },
        "ply-face-normals",
    )?;
    let face_colors = GeometryStream::new(
        ctx,
        face_profile.color_width,
        if face_profile.channels.colors {
            face_count
        } else {
            0
        },
        "ply-face-colors",
    )?;
    let corner_texcoords =
        GeometryStream::new(ctx, face_profile.texcoord_width, 0, "ply-corner-texcoords")?;
    let mut parsed = ParsedPly {
        positions,
        normals,
        texcoords,
        colors,
        indices: ctx.vec("ply-indices"),
        face_vertex_counts,
        has_polygon: false,
        custom_attributes,
        face: FaceAttributes {
            normals: face_normals,
            colors: face_colors,
            texcoords: corner_texcoords,
            custom_attributes: face_custom_attributes,
        },
    };
    match header.format {
        PlyFormat::Ascii => parse_ascii_body(ctx, header, &mut parsed, text)?,
        PlyFormat::BinaryLittleEndian => parse_binary_body(ctx, bytes, header, false, &mut parsed)?,
        PlyFormat::BinaryBigEndian => parse_binary_body(ctx, bytes, header, true, &mut parsed)?,
    }
    Ok(parsed)
}

fn parse_ascii_body<'session, 'source>(
    ctx: &mut ParseContext<'session, '_>,
    header: &Header<'_>,
    parsed: &mut ParsedPly<'session>,
    text: &mut TextInputRecordCursor<'session, 'source>,
) -> ParseResult<()> {
    for (element_index, element) in header.elements.as_slice().iter().enumerate() {
        poll_collection(ctx, element_index)?;
        check_element_schema(ctx, element)?;
        for _ in 0..element.count {
            charge_rows(ctx, element, 1)?;
            let line_offset = raw_offset_usize(ctx, text.raw_offset(), "ply-text-byte-offset")?;
            let record = with_next_ascii_record(
                ctx,
                text,
                AsciiTextSurface::Body,
                |ctx, line, line_offset, _line_location| {
                    let mut cursor = AsciiRow::new(line, line_offset);
                    parse_row(ctx, element, &mut cursor, parsed)?;
                    cursor.finish(ctx)
                },
            )?;
            if record.is_none() {
                return Err(format_failure(
                    ctx,
                    PlyFailureCode::TruncatedPayload,
                    "PLY ended inside an element",
                    Some(line_offset),
                    Some("ascii-element-row"),
                ));
            }
            #[cfg(test)]
            if element.name.as_str() == "face" {
                crate::control_tests::face_row_completed(parsed.face_vertex_counts.len());
            }
        }
    }
    Ok(())
}

fn parse_binary_body<'session>(
    ctx: &mut ParseContext<'session, '_>,
    bytes: &[u8],
    header: &Header<'_>,
    big_endian: bool,
    parsed: &mut ParsedPly<'session>,
) -> ParseResult<()> {
    let mut cursor = BinaryCursor::new(bytes, header.data_start, big_endian);
    for (element_index, element) in header.elements.as_slice().iter().enumerate() {
        poll_collection(ctx, element_index)?;
        check_element_schema(ctx, element)?;
        let row_batch =
            (MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS / element.properties.len().max(1)).max(1);
        for record_index in 0..element.count {
            if record_index.is_multiple_of(row_batch) {
                charge_rows(ctx, element, row_batch.min(element.count - record_index))?;
            }
            parse_row(ctx, element, &mut cursor, parsed)?;
            #[cfg(test)]
            if element.name.as_str() == "face" {
                crate::control_tests::face_row_completed(parsed.face_vertex_counts.len());
            }
        }
    }
    Ok(())
}

fn charge_rows(
    ctx: &mut ParseContext<'_, '_>,
    element: &Element<'_>,
    count: usize,
) -> ParseResult<()> {
    let count = usize_amount(ctx, count, "ply-record-batch")?;
    ctx.charge_batch([
        (ImportWorkClass::Records, count),
        (
            ImportWorkClass::Vertices,
            if element.name.as_str() == "vertex" {
                count
            } else {
                0
            },
        ),
        (
            ImportWorkClass::Faces,
            if element.name.as_str() == "face" {
                count
            } else {
                0
            },
        ),
    ])
}

fn parse_row<'session>(
    ctx: &mut ParseContext<'session, '_>,
    element: &Element,
    reader: &mut dyn RowReader,
    parsed: &mut ParsedPly<'session>,
) -> ParseResult<()> {
    match element.name.as_str() {
        "vertex" => parse_vertex_row(ctx, element, reader, parsed),
        "face" => parse_face_row(ctx, element, reader, parsed),
        _ => skip_unknown_row(ctx, element, reader),
    }
}

fn check_element_schema(ctx: &mut ParseContext<'_, '_>, element: &Element) -> ParseResult<()> {
    if element.count == 0 {
        return Ok(());
    }
    let vertex = element.name.as_str() == "vertex";
    if !vertex && element.name.as_str() != "face" {
        return record_schema_loss(
            ctx,
            "ply.element_ignored",
            element.name.as_str(),
            None,
            element.source_location,
            "unsupported element",
        );
    }
    let mut normals = [false; 3];
    let mut texcoords = [false; 2];
    let mut colors = [false; 4];
    for (property_index, property) in element.properties.as_slice().iter().enumerate() {
        poll_collection(ctx, property_index)?;
        match property {
            Property::Scalar { name, .. } => match name.as_str() {
                "nx" => normals[0] = true,
                "ny" => normals[1] = true,
                "nz" => normals[2] = true,
                "s" | "u" | "texture_u" if vertex => texcoords[0] = true,
                "t" | "v" | "texture_v" if vertex => texcoords[1] = true,
                "red" | "r" => colors[0] = true,
                "green" | "g" => colors[1] = true,
                "blue" | "b" => colors[2] = true,
                "alpha" | "a" => colors[3] = true,
                _ => {}
            },
            Property::List { name, .. }
                if !vertex
                    && matches!(
                        name.as_str(),
                        "vertex_indices" | "vertex_index" | "texcoord"
                    ) => {}
            Property::List {
                name,
                source_location,
                ..
            } => record_schema_loss(
                ctx,
                if vertex {
                    "ply.vertex_list_property_ignored"
                } else {
                    "ply.face_list_property_ignored"
                },
                element.name.as_str(),
                Some(name.as_str()),
                *source_location,
                "unsupported list property",
            )?,
        }
    }
    for (present, complete, code, channel) in [
        (
            normals.iter().any(|&present| present),
            normals.into_iter().all(|present| present),
            "ply.partial_normals_ignored",
            "normal",
        ),
        (
            texcoords.iter().any(|&present| present),
            texcoords.into_iter().all(|present| present),
            "ply.partial_texcoords_ignored",
            "texcoord",
        ),
        (
            colors.iter().any(|&present| present),
            colors[..3].iter().all(|&present| present),
            "ply.partial_colors_ignored",
            "color",
        ),
    ] {
        if present && !complete {
            record_schema_loss(
                ctx,
                code,
                element.name.as_str(),
                Some(channel),
                element.source_location,
                "partial attribute channel",
            )?;
        }
    }
    Ok(())
}

fn record_schema_loss(
    ctx: &mut ParseContext<'_, '_>,
    code: &'static str,
    element: &str,
    property: Option<&str>,
    location: TextDiagnosticLocation<'_>,
    reason: &'static str,
) -> ParseResult<()> {
    let mut object_path = ctx.string("ply-schema-loss-object-path");
    ctx.write_fmt(&mut object_path, format_args!("/elements/{element}"))?;
    if let Some(property) = property {
        ctx.write_fmt(&mut object_path, format_args!("/properties/{property}"))?;
    }
    ctx.record_source_semantic_loss(
        DiagnosticCode::new(code).expect("static PLY diagnostic code must be valid"),
        SourceScopeEntityKind::Mesh,
        object_path.as_str(),
        |details| {
            details.string("element", element);
            if let Some(property) = property {
                details.string("property", property);
            }
            details.unsigned("byte_offset", location.byte_range().start());
            details.unsigned(
                "byte_length",
                location.byte_range().end() - location.byte_range().start(),
            );
            details.unsigned("line", location.line_column().line());
            details.unsigned("column", location.line_column().column());
        },
        format_args!("PLY {reason}; omission requires explicit source semantic loss authority"),
    )
}

fn element_property_profile(
    ctx: &mut ParseContext<'_, '_>,
    element: &Element,
    domain: AttributeDomain,
) -> ParseResult<ElementPropertyProfile> {
    let mut profile = ElementPropertyProfile::default();
    let mut normal_components = [false; 3];
    let mut texcoord_components = [false; 2];
    let mut color_components = [false; 3];
    let vertex = domain == AttributeDomain::Vertex;
    for (property_index, property) in element.properties.as_slice().iter().enumerate() {
        poll_collection(ctx, property_index)?;
        match property {
            Property::Scalar {
                name,
                ty,
                custom_attribute,
                ..
            } => {
                match name.as_str() {
                    "x" | "y" | "z" if vertex => {
                        profile.position_width = profile.position_width.with_component(*ty)
                    }
                    "nx" | "ny" | "nz" => {
                        let component = match name.as_str() {
                            "nx" => 0,
                            "ny" => 1,
                            _ => 2,
                        };
                        normal_components[component] = true;
                        profile.normal_width = profile.normal_width.with_component(*ty);
                    }
                    "s" | "u" | "texture_u" if vertex => {
                        texcoord_components[0] = true;
                        profile.texcoord_width = profile.texcoord_width.with_component(*ty);
                    }
                    "t" | "v" | "texture_v" if vertex => {
                        texcoord_components[1] = true;
                        profile.texcoord_width = profile.texcoord_width.with_component(*ty);
                    }
                    "red" | "r" | "green" | "g" | "blue" | "b" | "alpha" | "a" => {
                        match name.as_str() {
                            "red" | "r" => color_components[0] = true,
                            "green" | "g" => color_components[1] = true,
                            "blue" | "b" => color_components[2] = true,
                            _ => {}
                        }
                        if *ty == ScalarType::F64 {
                            profile.color_width = GeometryScalarWidth::F64;
                        }
                    }
                    _ => {}
                }
                profile.custom_scalar_count += usize::from(custom_attribute.is_some());
            }
            Property::List {
                name,
                count_ty,
                item_ty,
                ..
            } if !vertex && name.as_str() == "texcoord" => {
                if profile.channels.texcoords
                    || !is_integer_scalar(*count_ty)
                    || !matches!(item_ty, ScalarType::F32 | ScalarType::F64)
                {
                    return Err(format_failure(
                        ctx,
                        PlyFailureCode::InvalidSchema,
                        "PLY face.texcoord must be one floating scalar list with an integer count",
                        None,
                        Some("face.texcoord"),
                    ));
                }
                profile.channels.texcoords = true;
                profile.texcoord_width = profile.texcoord_width.with_component(*item_ty);
            }
            Property::List { .. } => {}
        }
    }
    profile.channels.normals = normal_components.into_iter().all(|present| present);
    profile.channels.colors = color_components.into_iter().all(|present| present);
    if vertex {
        profile.channels.texcoords = texcoord_components.into_iter().all(|present| present);
    }
    profile.stream_count = usize::from(vertex)
        + usize::from(profile.channels.normals)
        + usize::from(profile.channels.colors)
        + usize::from(profile.channels.texcoords)
        + profile.custom_scalar_count;
    Ok(profile)
}

fn parse_vertex_row<'session>(
    ctx: &mut ParseContext<'session, '_>,
    element: &Element,
    reader: &mut dyn RowReader,
    parsed: &mut ParsedPly<'session>,
) -> ParseResult<()> {
    let mut x = None;
    let mut y = None;
    let mut z = None;
    let mut nx = None;
    let mut ny = None;
    let mut nz = None;
    let mut s = None;
    let mut t = None;
    let mut red = None;
    let mut green = None;
    let mut blue = None;
    let mut alpha = None;

    for (property_index, property) in element.properties.as_slice().iter().enumerate() {
        if property_index != 0 {
            poll_collection(ctx, property_index)?;
        }
        match property {
            Property::Scalar {
                name,
                ty,
                custom_attribute,
                ..
            } => {
                let value = reader.read_scalar(ctx, *ty)?;
                match name.as_str() {
                    "x" => x = Some(value.to_f64(ctx, "x")?),
                    "y" => y = Some(value.to_f64(ctx, "y")?),
                    "z" => z = Some(value.to_f64(ctx, "z")?),
                    "nx" => nx = Some(value.to_f64(ctx, "nx")?),
                    "ny" => ny = Some(value.to_f64(ctx, "ny")?),
                    "nz" => nz = Some(value.to_f64(ctx, "nz")?),
                    "s" | "u" | "texture_u" => s = Some(value.to_f64(ctx, name.as_str())?),
                    "t" | "v" | "texture_v" => t = Some(value.to_f64(ctx, name.as_str())?),
                    "red" | "r" => red = Some(value.to_color_component(ctx, *ty, name.as_str())?),
                    "green" | "g" => {
                        green = Some(value.to_color_component(ctx, *ty, name.as_str())?)
                    }
                    "blue" | "b" => {
                        blue = Some(value.to_color_component(ctx, *ty, name.as_str())?)
                    }
                    "alpha" | "a" => {
                        alpha = Some(value.to_color_component(ctx, *ty, name.as_str())?)
                    }
                    _ => {
                        let Some(attribute_index) = *custom_attribute else {
                            return Err(format_failure(
                                ctx,
                                PlyFailureCode::InternalInvariant,
                                "PLY custom property has no bound attribute slot",
                                None,
                                Some("custom-attribute-slot"),
                            ));
                        };
                        push_custom_scalar(
                            ctx,
                            &parsed.custom_attributes,
                            attribute_index,
                            name.as_str(),
                            value,
                        )?;
                    }
                }
            }
            Property::List {
                count_ty, item_ty, ..
            } => {
                skip_list(ctx, reader, *count_ty, *item_ty)?;
            }
        }
    }

    let position = [
        x.ok_or_else(|| parse_error(ctx, None, "PLY vertex is missing x"))?,
        y.ok_or_else(|| parse_error(ctx, None, "PLY vertex is missing y"))?,
        z.ok_or_else(|| parse_error(ctx, None, "PLY vertex is missing z"))?,
    ];
    if !position.iter().all(|component| component.is_finite()) {
        return Err(ply_parse_error(
            ctx,
            PlyFailureCode::InvalidScalar,
            None,
            "PLY vertex position contains a non-finite value",
        ));
    }
    parsed.positions.try_push_reserved(ctx, position)?;
    if let (Some(nx), Some(ny), Some(nz)) = (nx, ny, nz) {
        parsed.normals.try_push_reserved(ctx, [nx, ny, nz])?;
    }
    if let (Some(s), Some(t)) = (s, t) {
        parsed.texcoords.try_push_reserved(ctx, [s, t])?;
    }
    if let (Some(red), Some(green), Some(blue)) = (red, green, blue) {
        parsed
            .colors
            .try_push_reserved(ctx, [red, green, blue, alpha.unwrap_or(1.0)])?;
    }
    Ok(())
}

fn parse_face_row<'session>(
    ctx: &mut ParseContext<'session, '_>,
    element: &Element,
    reader: &mut dyn RowReader,
    parsed: &mut ParsedPly<'session>,
) -> ParseResult<()> {
    let limits = ctx.limits();
    let mut face_vertex_count = None;
    let mut uv_scalar_count = None;
    let mut normal = [None; 3];
    let mut color = [None; 4];
    for (property_index, property) in element.properties.as_slice().iter().enumerate() {
        if property_index != 0 {
            poll_collection(ctx, property_index)?;
        }
        match property {
            Property::List {
                name,
                count_ty,
                item_ty,
                ..
            } if matches!(name.as_str(), "vertex_indices" | "vertex_index") => {
                let count = read_list_count(ctx, reader, *count_ty)?;
                face_vertex_count = Some(count);
                if count < 3 {
                    return Err(ply_parse_error(
                        ctx,
                        PlyFailureCode::InvalidTopology,
                        None,
                        "PLY face has fewer than three vertices",
                    ));
                }
                if let Some(actual) = uv_scalar_count {
                    validate_texcoord_cardinality(ctx, count, actual)?;
                }
                let next_indices = parsed.indices.len().checked_add(count).ok_or_else(|| {
                    resource_limit_failure(
                        ctx,
                        "max_total_topology_cells",
                        limits.max_total_topology_cells,
                    )
                })?;
                let next_face_counts = parsed
                    .face_vertex_counts
                    .len()
                    .checked_add(1)
                    .ok_or_else(|| resource_limit_failure(ctx, "max_faces", limits.max_faces))?;
                let has_polygon = parsed.has_polygon || count != 3;
                let face_count_cells = if !parsed.has_polygon && count != 3 {
                    next_face_counts
                } else {
                    usize::from(parsed.has_polygon)
                };
                let canonical_cells = next_indices
                    .checked_add(if has_polygon { next_face_counts } else { 0 })
                    .ok_or_else(|| {
                        resource_limit_failure(
                            ctx,
                            "max_total_topology_cells",
                            limits.max_total_topology_cells,
                        )
                    })?;
                preflight_limit(
                    ctx,
                    canonical_cells,
                    limits.max_total_topology_cells,
                    ImportWorkClass::TopologyCells,
                )?;
                let charged_cells = count.checked_add(face_count_cells).ok_or_else(|| {
                    resource_limit_failure(
                        ctx,
                        "max_total_topology_cells",
                        limits.max_total_topology_cells,
                    )
                })?;
                ctx.charge(
                    ImportWorkClass::TopologyCells,
                    usize_amount(ctx, charged_cells, "ply-topology-cells")?,
                )?;
                if parsed.indices.capacity() - parsed.indices.len() < count {
                    ctx.reserve(&mut parsed.indices, count)?;
                }
                parsed.face_vertex_counts.try_push_reserved(count as u32)?;
                for position in 0..count {
                    poll_collection(ctx, position)?;
                    let index = reader
                        .read_scalar(ctx, *item_ty)?
                        .to_u32(ctx, name.as_str())?;
                    parsed.indices.try_push_reserved(index)?;
                    #[cfg(test)]
                    crate::control_tests::face_index_completed(parsed.indices.len(), index);
                }
                parsed.has_polygon = has_polygon;
            }
            Property::List {
                name,
                count_ty,
                item_ty,
                ..
            } if name.as_str() == "texcoord" => {
                let scalar_count = reader.read_list_count(ctx, *count_ty)?;
                uv_scalar_count = Some(scalar_count);
                if let Some(count) = face_vertex_count {
                    validate_texcoord_cardinality(ctx, count, scalar_count)?;
                } else if scalar_count % 2 != 0 {
                    return Err(texcoord_cardinality_failure(ctx));
                }
                let count = scalar_count / 2;
                preflight_limit(ctx, count, limits.max_vertices, ImportWorkClass::Vertices)?;
                ctx.charge(
                    ImportWorkClass::AttributeCells,
                    usize_amount(ctx, count, "ply-corner-attribute-cells")?,
                )?;
                parsed.face.texcoords.reserve(ctx, count)?;
                for corner in 0..count {
                    poll_collection(ctx, corner)?;
                    let u = reader
                        .read_scalar(ctx, *item_ty)?
                        .to_f64(ctx, "face.texcoord")?;
                    let v = reader
                        .read_scalar(ctx, *item_ty)?
                        .to_f64(ctx, "face.texcoord")?;
                    parsed.face.texcoords.try_push_reserved(ctx, [u, v])?;
                }
            }
            Property::List {
                count_ty, item_ty, ..
            } => skip_list(ctx, reader, *count_ty, *item_ty)?,
            Property::Scalar {
                name,
                ty,
                custom_attribute,
                ..
            } => {
                let value = reader.read_scalar(ctx, *ty)?;
                match name.as_str() {
                    "nx" => normal[0] = Some(value.to_f64(ctx, "nx")?),
                    "ny" => normal[1] = Some(value.to_f64(ctx, "ny")?),
                    "nz" => normal[2] = Some(value.to_f64(ctx, "nz")?),
                    "red" | "r" | "green" | "g" | "blue" | "b" | "alpha" | "a" => {
                        let component = match name.as_str() {
                            "red" | "r" => 0,
                            "green" | "g" => 1,
                            "blue" | "b" => 2,
                            _ => 3,
                        };
                        color[component] =
                            Some(value.to_color_component(ctx, *ty, name.as_str())?);
                    }
                    _ => {
                        let attribute_index = custom_attribute.ok_or_else(|| {
                            format_failure(
                                ctx,
                                PlyFailureCode::InternalInvariant,
                                "PLY Face custom property has no bound attribute slot",
                                None,
                                Some("custom-attribute-slot"),
                            )
                        })?;
                        push_custom_scalar(
                            ctx,
                            &parsed.face.custom_attributes,
                            attribute_index,
                            name.as_str(),
                            value,
                        )?;
                    }
                }
            }
        }
    }
    if let [Some(nx), Some(ny), Some(nz)] = normal {
        parsed.face.normals.try_push_reserved(ctx, [nx, ny, nz])?;
    }
    if let [Some(red), Some(green), Some(blue), alpha] = color {
        parsed
            .face
            .colors
            .try_push_reserved(ctx, [red, green, blue, alpha.unwrap_or(1.0)])?;
    }
    Ok(())
}

fn validate_texcoord_cardinality(
    ctx: &mut ParseContext<'_, '_>,
    vertices: usize,
    scalars: usize,
) -> ParseResult<()> {
    if vertices.checked_mul(2) != Some(scalars) {
        return Err(texcoord_cardinality_failure(ctx));
    }
    Ok(())
}

fn texcoord_cardinality_failure(ctx: &mut ParseContext<'_, '_>) -> ParseFailure {
    format_failure(
        ctx,
        PlyFailureCode::InvalidTexcoordCardinality,
        "PLY face.texcoord must contain exactly two scalars per face vertex",
        None,
        Some("face.texcoord"),
    )
}

fn skip_unknown_row(
    ctx: &mut ParseContext<'_, '_>,
    element: &Element,
    reader: &mut dyn RowReader,
) -> ParseResult<()> {
    for (property_index, property) in element.properties.as_slice().iter().enumerate() {
        poll_collection(ctx, property_index)?;
        match property {
            Property::Scalar { ty, .. } => {
                let _ = reader.read_scalar(ctx, *ty)?;
            }
            Property::List {
                count_ty, item_ty, ..
            } => skip_list(ctx, reader, *count_ty, *item_ty)?,
        }
    }
    Ok(())
}

fn scene_from_parsed<'session>(
    ctx: &mut ParseContext<'session, '_>,
    header: Header<'session>,
    parsed: ParsedPly<'session>,
) -> ParseResult<()> {
    let ParsedPly {
        positions,
        normals,
        texcoords,
        colors,
        indices,
        face_vertex_counts,
        has_polygon: keep_face_counts,
        custom_attributes,
        face,
    } = parsed;
    let limits = ctx.limits();
    preflight_limit(ctx, 2, limits.max_graph_nodes, ImportWorkClass::GraphNodes)?;
    preflight_limit(ctx, 1, limits.max_graph_edges, ImportWorkClass::GraphEdges)?;
    preflight_limit(ctx, 2, limits.max_graph_depth, ImportWorkClass::GraphDepth)?;
    if positions.is_empty() {
        return Err(ply_parse_error(
            ctx,
            PlyFailureCode::InvalidTopology,
            None,
            "PLY produced no vertices",
        ));
    }
    preflight_limit(
        ctx,
        positions.len(),
        limits.max_vertices,
        ImportWorkClass::Vertices,
    )?;
    preflight_limit(
        ctx,
        face_vertex_counts.len(),
        limits.max_faces,
        ImportWorkClass::Faces,
    )?;
    for chunk in indices
        .as_slice()
        .chunks(MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS)
    {
        ctx.charge(
            ImportWorkClass::WorkUnits,
            usize_amount(ctx, chunk.len(), "ply-index-validation-work")?,
        )?;
        for index in chunk {
            if *index as usize >= positions.len() {
                return Err(ply_parse_error(
                    ctx,
                    PlyFailureCode::InvalidTopology,
                    None,
                    "PLY face index references a missing vertex",
                ));
            }
        }
    }
    let topology_cells = indices
        .len()
        .checked_add(if keep_face_counts {
            face_vertex_counts.len()
        } else {
            0
        })
        .ok_or_else(|| {
            resource_limit_failure(
                ctx,
                "max_total_topology_cells",
                limits.max_total_topology_cells,
            )
        })?;
    preflight_limit(
        ctx,
        topology_cells,
        limits.max_total_topology_cells,
        ImportWorkClass::TopologyCells,
    )?;

    let canonical_string_bytes = canonical_string_bytes(ctx, &header)?;
    if canonical_string_bytes > limits.max_canonical_string_bytes {
        ctx.poll()?;
        return Err(resource_limit_failure(
            ctx,
            "max_canonical_string_bytes",
            limits.max_canonical_string_bytes,
        ));
    }
    let metadata_count = metadata_entry_count(ctx, &header)?;
    ctx.charge(
        ImportWorkClass::WorkUnits,
        usize_amount(ctx, metadata_count, "ply-metadata-append-work")?,
    )?;
    let mut pending_metadata = ctx.vec("ply-complete-batch-pending-metadata");
    ctx.reserve(&mut pending_metadata, metadata_count)?;
    // Fixed keys and disjoint indexed prefixes make every generated key unique.
    append_string_metadata(
        ctx,
        &mut pending_metadata,
        "ply:format",
        match header.format {
            PlyFormat::Ascii => "ascii",
            PlyFormat::BinaryLittleEndian => "binary_little_endian",
            PlyFormat::BinaryBigEndian => "binary_big_endian",
        },
    )?;
    append_string_metadata(
        ctx,
        &mut pending_metadata,
        "ply:source",
        ctx.source().as_str(),
    )?;
    for (index, comment) in header.comments.as_slice().iter().enumerate() {
        poll_collection(ctx, index)?;
        append_indexed_string_metadata(
            ctx,
            &mut pending_metadata,
            "ply:comment_",
            index,
            comment.as_str(),
        )?;
    }
    for (index, info) in header.obj_infos.as_slice().iter().enumerate() {
        poll_collection(ctx, index)?;
        append_indexed_string_metadata(
            ctx,
            &mut pending_metadata,
            "ply:obj_info_",
            index,
            info.as_str(),
        )?;
    }
    let mut mesh_name = ctx.string("ply-mesh-name");
    ctx.append(&mut mesh_name, MESH_NAME)?;
    let mut node_name = ctx.string("ply-node-name");
    ctx.append(&mut node_name, NODE_NAME)?;
    drop(header);
    order_metadata(ctx, &mut pending_metadata)?;
    let mut canonical_custom = ctx.vec("ply-complete-batch-custom-attributes");
    let custom_count = custom_attributes
        .len()
        .checked_add(face.custom_attributes.len())
        .ok_or_else(|| ctx.allocation_failure("ply-custom-attribute-count"))?;
    if custom_count != 0 {
        ctx.reserve(&mut canonical_custom, custom_count)?;
    }
    finish_custom_attributes(ctx, custom_attributes, &mut canonical_custom)?;
    finish_custom_attributes(ctx, face.custom_attributes, &mut canonical_custom)?;
    let mut custom_attributes = canonical_custom;
    order_custom_attributes(ctx, &mut custom_attributes)?;

    let builtin_attribute_count = 1usize
        .checked_add(usize::from(!normals.is_empty()))
        .and_then(|count| count.checked_add(usize::from(!texcoords.is_empty())))
        .and_then(|count| count.checked_add(usize::from(!colors.is_empty())))
        .and_then(|count| count.checked_add(usize::from(!face.normals.is_empty())))
        .and_then(|count| count.checked_add(usize::from(!face.texcoords.is_empty())))
        .and_then(|count| count.checked_add(usize::from(!face.colors.is_empty())))
        .ok_or_else(|| ctx.allocation_failure("ply-authoring-attribute-count"))?;
    let attribute_count = builtin_attribute_count
        .checked_add(custom_attributes.len())
        .ok_or_else(|| ctx.allocation_failure("ply-authoring-attribute-count"))?;
    let mut attributes = ctx.vec("ply-complete-batch-attributes");
    ctx.reserve(&mut attributes, attribute_count)?;
    attributes.try_push_reserved(
        positions.authoring(AttributeSemantic::Position, AttributeDomain::Vertex),
    )?;
    if !normals.is_empty() {
        attributes.try_push_reserved(
            normals.authoring(AttributeSemantic::Normal, AttributeDomain::Vertex),
        )?;
    }
    if !face.normals.is_empty() {
        attributes.try_push_reserved(
            face.normals
                .authoring(AttributeSemantic::Normal, AttributeDomain::Face),
        )?;
    }
    if !texcoords.is_empty() {
        attributes.try_push_reserved(
            texcoords.authoring(AttributeSemantic::Texcoord(0), AttributeDomain::Vertex),
        )?;
    }
    if !face.texcoords.is_empty() {
        attributes.try_push_reserved(
            face.texcoords
                .authoring(AttributeSemantic::Texcoord(0), AttributeDomain::Corner),
        )?;
    }
    if !colors.is_empty() {
        attributes.try_push_reserved(
            colors.authoring(AttributeSemantic::Color(0), AttributeDomain::Vertex),
        )?;
    }
    if !face.colors.is_empty() {
        attributes.try_push_reserved(
            face.colors
                .authoring(AttributeSemantic::Color(0), AttributeDomain::Face),
        )?;
    }
    for (index, custom) in custom_attributes.as_slice().iter().enumerate() {
        poll_collection(ctx, index)?;
        attributes.try_push_reserved(custom.authoring())?;
    }
    let attribute_count = canonical_u32(ctx, attributes.len(), "ply-authoring-attribute-count")?;
    let mut metadata_keys = ctx.vec("ply-complete-batch-metadata-keys");
    ctx.reserve(&mut metadata_keys, pending_metadata.len())?;
    for (index, metadata) in pending_metadata.as_slice().iter().enumerate() {
        poll_collection(ctx, index)?;
        let key = NamespacedName::new(metadata.key.as_str())
            .map_err(|_| canonical_contract_failure(ctx, "ply-complete-batch-metadata-key"))?;
        metadata_keys.try_push_reserved(key)?;
    }
    let topology = if indices.is_empty() {
        GeometryTopologyAuthoring::Points
    } else if keep_face_counts {
        GeometryTopologyAuthoring::Polygons(face_vertex_counts.as_slice())
    } else {
        GeometryTopologyAuthoring::TriangleList
    };
    let index_presence = if indices.is_empty() {
        Presence::Absent
    } else {
        Presence::Present(indices.as_slice())
    };
    let logical_meshes =
        [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))
            .with_name(mesh_name.as_str())];
    let primitives = [GeometryPrimitiveAuthoring::new(
        topology,
        index_presence,
        baozi_import::authoring::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, attribute_count),
    )];
    let mesh_instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Absent,
        Presence::Absent,
    )
    .with_name(node_name.as_str())];
    let mut metadata_entries = ctx.vec("ply-complete-batch-metadata-authoring");
    ctx.reserve(&mut metadata_entries, pending_metadata.len())?;
    for (index, (metadata, key)) in pending_metadata
        .as_slice()
        .iter()
        .zip(metadata_keys.as_slice())
        .enumerate()
    {
        poll_collection(ctx, index)?;
        metadata_entries.try_push_reserved(MetadataAuthoringEntry::new(
            ProfileOwner::LogicalMesh(0),
            key,
            ExtensionValueRef::String(metadata.value.as_str()),
        ))?;
    }
    ctx.charge_batch([
        (ImportWorkClass::Meshes, 1),
        (ImportWorkClass::Primitives, 1),
        (ImportWorkClass::GraphNodes, 2),
        (ImportWorkClass::GraphEdges, 1),
        (ImportWorkClass::GraphDepth, 2),
    ])?;
    let geometry = GeometryAuthoringBatch::new(
        &logical_meshes,
        &primitives,
        attributes.as_mut_slice(),
        &mesh_instances,
    );
    let node_batch = NodeAuthoringBatch::new(Presence::Present(&roots), &nodes);
    let profile = ProfileAuthoringBatch::empty()
        .with_metadata(MetadataAuthoringBatch::new(metadata_entries.as_slice()));
    let scene_space = SceneSpace::UNKNOWN;
    ctx.submit_complete(SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&scene_space, &[], &[]),
        node_batch,
        AppearanceAuthoringBatch::empty(),
        geometry,
        DeformationAuthoringBatch::empty(),
        AnimationAuthoringBatch::empty(),
        profile,
    ))
}

trait RowReader {
    fn read_scalar(
        &mut self,
        ctx: &mut ParseContext<'_, '_>,
        ty: ScalarType,
    ) -> ParseResult<ScalarValue>;

    fn read_list_count(
        &mut self,
        ctx: &mut ParseContext<'_, '_>,
        ty: ScalarType,
    ) -> ParseResult<usize> {
        self.read_scalar(ctx, ty)?
            .unsigned_index()
            .map(|count| count as usize)
            .map_err(|failure| ctx.format_failure(failure))
    }
}

const ASCII_TOKEN_BATCH: usize = 64;

struct AsciiRow<'line> {
    line: &'line str,
    byte_index: usize,
    line_offset: usize,
    tokens: [&'line str; ASCII_TOKEN_BATCH],
    token_index: usize,
    token_count: usize,
}

impl<'line> AsciiRow<'line> {
    fn new(line: &'line str, line_offset: usize) -> Self {
        Self {
            line,
            byte_index: 0,
            line_offset,
            tokens: [""; ASCII_TOKEN_BATCH],
            token_index: 0,
            token_count: 0,
        }
    }

    fn finish(&mut self, ctx: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        if self.next_token(ctx)?.is_some() {
            return Err(format_failure(
                ctx,
                PlyFailureCode::InvalidRecord,
                "PLY row has trailing tokens",
                Some(self.line_offset),
                Some("ascii-row"),
            ));
        }
        Ok(())
    }

    fn next_token(&mut self, ctx: &mut ParseContext<'_, '_>) -> ParseResult<Option<&'line str>> {
        if self.token_index == self.token_count {
            self.token_index = 0;
            self.token_count = 0;
            let mut token_bytes = 0;
            // Admit a fixed token block once before numeric decoding, with no per-scalar region.
            while self.token_count < ASCII_TOKEN_BATCH {
                let Some(range) = scan_ascii_token_range(ctx, self.line, &mut self.byte_index)?
                else {
                    break;
                };
                ctx.enforce_resource_limit(
                    "token-bytes",
                    usize_amount(ctx, range.len(), "ply-token-bytes")?,
                    usize_amount(ctx, ctx.limits().max_token_bytes, "ply-token-byte-limit")?,
                )?;
                token_bytes += range.len();
                self.tokens[self.token_count] =
                    ascii_token(self.line, range).map_err(|failure| ctx.format_failure(failure))?;
                self.token_count += 1;
            }
            if self.token_count == 0 {
                return Ok(None);
            }
            ctx.charge_batch([
                (ImportWorkClass::Tokens, self.token_count as u64),
                (
                    ImportWorkClass::WorkUnits,
                    usize_amount(ctx, token_bytes, "ply-token-bytes")?,
                ),
            ])?;
        }
        let token = self.tokens[self.token_index];
        self.token_index += 1;
        Ok(Some(token))
    }
}

impl RowReader for AsciiRow<'_> {
    fn read_scalar(
        &mut self,
        ctx: &mut ParseContext<'_, '_>,
        ty: ScalarType,
    ) -> ParseResult<ScalarValue> {
        let token = self.next_token(ctx)?.ok_or_else(|| {
            ply_parse_error(
                ctx,
                PlyFailureCode::TruncatedPayload,
                Some(self.line_offset),
                "PLY ASCII row ended before all properties were read",
            )
        })?;
        parse_ascii_scalar(token, ty, self.line_offset)
            .map_err(|failure| ctx.format_failure(failure))
    }
}

struct BinaryCursor<'a> {
    bytes: &'a [u8],
    offset: usize,
    big_endian: bool,
}

impl<'a> BinaryCursor<'a> {
    fn new(bytes: &'a [u8], offset: usize, big_endian: bool) -> Self {
        Self {
            bytes,
            offset,
            big_endian,
        }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], PlyFailure> {
        let end = self.offset.checked_add(len).ok_or_else(|| {
            PlyFailure::new(
                PlyFailureCode::TruncatedPayload,
                "PLY binary payload offset overflowed",
            )
            .at_byte(u64::try_from(self.offset).unwrap_or(u64::MAX))
            .with_context("binary-offset")
        })?;
        let slice = self.bytes.get(self.offset..end).ok_or_else(|| {
            PlyFailure::new(
                PlyFailureCode::TruncatedPayload,
                "PLY binary payload ended inside a property",
            )
            .at_byte(u64::try_from(self.offset).unwrap_or(u64::MAX))
        })?;
        self.offset = end;
        Ok(slice)
    }
    fn scalar(&mut self, ty: ScalarType) -> Result<ScalarValue, PlyFailure> {
        let value = match ty {
            ScalarType::I8 => ScalarValue::I32(i8::from_ne_bytes([self.take(1)?[0]]) as i32),
            ScalarType::U8 => ScalarValue::U32(self.take(1)?[0] as u32),
            ScalarType::I16 => {
                let bytes = array2(self.take(2)?);
                ScalarValue::I32(if self.big_endian {
                    i16::from_be_bytes(bytes)
                } else {
                    i16::from_le_bytes(bytes)
                } as i32)
            }
            ScalarType::U16 => {
                let bytes = array2(self.take(2)?);
                ScalarValue::U32(if self.big_endian {
                    u16::from_be_bytes(bytes)
                } else {
                    u16::from_le_bytes(bytes)
                } as u32)
            }
            ScalarType::I32 => {
                let bytes = array4(self.take(4)?);
                ScalarValue::I32(if self.big_endian {
                    i32::from_be_bytes(bytes)
                } else {
                    i32::from_le_bytes(bytes)
                })
            }
            ScalarType::U32 => {
                let bytes = array4(self.take(4)?);
                ScalarValue::U32(if self.big_endian {
                    u32::from_be_bytes(bytes)
                } else {
                    u32::from_le_bytes(bytes)
                })
            }
            ScalarType::F32 => {
                let bytes = array4(self.take(4)?);
                ScalarValue::F64(if self.big_endian {
                    f32::from_be_bytes(bytes)
                } else {
                    f32::from_le_bytes(bytes)
                } as f64)
            }
            ScalarType::F64 => {
                let bytes = array8(self.take(8)?);
                ScalarValue::F64(if self.big_endian {
                    f64::from_be_bytes(bytes)
                } else {
                    f64::from_le_bytes(bytes)
                })
            }
        };
        Ok(value)
    }
}

impl RowReader for BinaryCursor<'_> {
    fn read_scalar(
        &mut self,
        ctx: &mut ParseContext<'_, '_>,
        ty: ScalarType,
    ) -> ParseResult<ScalarValue> {
        self.scalar(ty)
            .map_err(|failure| ctx.format_failure(failure))
    }
}

#[derive(Debug, Clone, Copy)]
enum ScalarValue {
    I32(i32),
    U32(u32),
    F64(f64),
}

impl ScalarValue {
    fn to_f64(self, ctx: &mut ParseContext<'_, '_>, name: &str) -> ParseResult<f64> {
        let value = match self {
            Self::I32(value) => f64::from(value),
            Self::U32(value) => f64::from(value),
            Self::F64(value) => value,
        };
        if value.is_finite() {
            Ok(value)
        } else {
            let _ = name;
            Err(format_failure(
                ctx,
                PlyFailureCode::InvalidScalar,
                "PLY property contains a non-finite value",
                None,
                Some("scalar"),
            ))
        }
    }

    fn to_f32(self, ctx: &mut ParseContext<'_, '_>, name: &str) -> ParseResult<f32> {
        let value = match self {
            Self::I32(value) => value as f32,
            Self::U32(value) => value as f32,
            Self::F64(value) => value as f32,
        };
        if value.is_finite() {
            Ok(value)
        } else {
            let _ = name;
            Err(format_failure(
                ctx,
                PlyFailureCode::InvalidScalar,
                "PLY property contains a non-finite value",
                None,
                Some("scalar"),
            ))
        }
    }

    fn to_u32(self, ctx: &mut ParseContext<'_, '_>, name: &str) -> ParseResult<u32> {
        let _ = name;
        self.unsigned_index()
            .map_err(|failure| ctx.format_failure(failure))
    }

    fn unsigned_index(self) -> Result<u32, PlyFailure> {
        match self {
            Self::U32(value) => Ok(value),
            Self::I32(value) if value >= 0 => Ok(value as u32),
            Self::I32(_) | Self::F64(_) => Err(PlyFailure::new(
                PlyFailureCode::InvalidScalar,
                "PLY property is not a valid unsigned index",
            )
            .with_context("unsigned-index")),
        }
    }

    fn to_color_component(
        self,
        ctx: &mut ParseContext<'_, '_>,
        ty: ScalarType,
        name: &str,
    ) -> ParseResult<f64> {
        let value = self.to_f64(ctx, name)?;
        let normalized = match ty {
            ScalarType::U8 => value / 255.0,
            ScalarType::U16 => value / 65535.0,
            ScalarType::U32 => value / f64::from(u32::MAX),
            ScalarType::F32 | ScalarType::F64 if (0.0..=1.0).contains(&value) => {
                return Ok(value);
            }
            ScalarType::F32 | ScalarType::F64 => {
                return Err(format_failure(
                    ctx,
                    PlyFailureCode::InvalidScalar,
                    "PLY floating color must be within [0, 1]",
                    None,
                    Some("color-component"),
                ));
            }
            ScalarType::I8 | ScalarType::I16 | ScalarType::I32 => {
                return Err(format_failure(
                    ctx,
                    PlyFailureCode::InvalidScalar,
                    "PLY signed color scalars have no admitted interpretation",
                    None,
                    Some("color-component"),
                ));
            }
        };
        // Integer colors keep the normalized F32 profile, including in a mixed F64 stream.
        Ok(f64::from(normalized as f32))
    }
}

fn read_list_count(
    ctx: &mut ParseContext<'_, '_>,
    reader: &mut dyn RowReader,
    count_ty: ScalarType,
) -> ParseResult<usize> {
    let count = reader.read_list_count(ctx, count_ty)?;
    let limits = ctx.limits();
    preflight_limit(ctx, count, limits.max_vertices, ImportWorkClass::Vertices)?;
    Ok(count)
}

fn skip_list(
    ctx: &mut ParseContext<'_, '_>,
    reader: &mut dyn RowReader,
    count_ty: ScalarType,
    item_ty: ScalarType,
) -> ParseResult<()> {
    let count = read_list_count(ctx, reader, count_ty)?;
    ctx.charge(
        ImportWorkClass::WorkUnits,
        usize_amount(ctx, count, "ply-list-work")?,
    )?;
    for index in 0..count {
        poll_collection(ctx, index)?;
        let _ = reader.read_scalar(ctx, item_ty)?;
    }
    Ok(())
}

fn custom_accumulators<'session>(
    ctx: &mut ParseContext<'session, '_>,
    element: &Element<'session>,
    custom_scalar_count: usize,
    domain: AttributeDomain,
) -> ParseResult<MeteredVec<'session, CustomAttributeAccumulator<'session>>> {
    let mut attributes = ctx.vec("ply-custom-attributes");
    if custom_scalar_count != 0 {
        ctx.reserve(&mut attributes, custom_scalar_count)?;
    }
    for (property_index, property) in element.properties.as_slice().iter().enumerate() {
        poll_collection(ctx, property_index)?;
        let Property::Scalar {
            name,
            ty,
            custom_attribute: Some(attribute_index),
            source_location,
        } = property
        else {
            continue;
        };
        if *attribute_index != attributes.len() {
            return Err(format_failure(
                ctx,
                PlyFailureCode::InternalInvariant,
                "PLY custom property has an invalid attribute slot",
                None,
                Some("custom-attribute-slot"),
            ));
        }
        ctx.charge(
            ImportWorkClass::WorkUnits,
            usize_amount(ctx, name.len(), "ply-custom-attribute-name")?,
        )?;
        let mut semantic_name = ctx.string("ply-custom-attribute-semantic");
        ctx.append(&mut semantic_name, "ply:")?;
        ctx.append(&mut semantic_name, name.as_str())?;
        let semantic = CustomAttributeSemantic::new(semantic_name.as_str()).map_err(|_| {
            ctx.format_failure(PlyFailure::new(
                PlyFailureCode::InvalidSchema,
                "PLY custom property name exceeds the admitted custom attribute identity profile",
            ).with_context("custom-attribute-name").at_byte(source_location.byte_range().start()))
        })?;
        let data = match ty {
            ScalarType::F32 => {
                let mut values = ctx.vec("ply-custom-f32-values");
                ctx.reserve(&mut values, element.count)?;
                CustomAttributeData::F32(values)
            }
            ScalarType::F64 => {
                let mut values = ctx.vec("ply-custom-f64-values");
                ctx.reserve(&mut values, element.count)?;
                CustomAttributeData::F64(values)
            }
            ScalarType::U8 | ScalarType::U16 | ScalarType::U32 => {
                let mut values = ctx.vec("ply-custom-u32-values");
                ctx.reserve(&mut values, element.count)?;
                CustomAttributeData::U32(values)
            }
            ScalarType::I8 | ScalarType::I16 | ScalarType::I32 => {
                let mut values = ctx.vec("ply-custom-i32-values");
                ctx.reserve(&mut values, element.count)?;
                CustomAttributeData::I32(values)
            }
        };
        attributes.try_push_reserved(CustomAttributeAccumulator {
            semantic,
            domain,
            data: RefCell::new(data),
        })?;
    }
    Ok(attributes)
}

fn finish_custom_attributes<'session>(
    ctx: &mut ParseContext<'session, '_>,
    attributes: MeteredVec<'session, CustomAttributeAccumulator<'session>>,
    canonical: &mut MeteredVec<'session, CustomAttributeStorage<'session>>,
) -> ParseResult<()> {
    let mut attribute_index = 0;
    attributes.try_for_each_owned(|attribute| {
        poll_collection(ctx, attribute_index)?;
        canonical.try_push_reserved(CustomAttributeStorage {
            semantic: attribute.semantic,
            domain: attribute.domain,
            data: attribute.data.into_inner(),
        })?;
        attribute_index += 1;
        Ok(())
    })
}

impl CustomAttributeStorage<'_> {
    fn authoring(&self) -> GeometryAttributeAuthoring<'_> {
        let semantic = AttributeSemantic::Custom(self.semantic.clone());
        match &self.data {
            CustomAttributeData::F32(values) => GeometryAttributeAuthoring::f32(
                semantic,
                self.domain,
                1,
                values.as_slice(),
                Presence::Absent,
            ),
            CustomAttributeData::F64(values) => {
                GeometryAttributeAuthoring::f64(semantic, self.domain, 1, values.as_slice())
            }
            CustomAttributeData::U32(values) => {
                GeometryAttributeAuthoring::u32(semantic, self.domain, 1, values.as_slice())
            }
            CustomAttributeData::I32(values) => {
                GeometryAttributeAuthoring::i32(semantic, self.domain, 1, values.as_slice())
            }
        }
    }
}

fn validate_attribute_budget(
    ctx: &mut ParseContext<'_, '_>,
    vertex_count: usize,
    vertex_streams: usize,
    face_count: usize,
    face_streams: usize,
    corner_streams: usize,
) -> ParseResult<()> {
    let limits = ctx.limits();
    let stream_count = vertex_streams
        .checked_add(face_streams)
        .and_then(|count| count.checked_add(corner_streams))
        .ok_or_else(|| {
            resource_limit_failure(
                ctx,
                "max_vertex_attribute_streams_per_mesh",
                limits.max_vertex_attribute_streams_per_mesh,
            )
        })?;
    ctx.enforce_resource_limit(
        "max_vertex_attribute_streams_per_mesh",
        usize_amount(ctx, stream_count, "ply-attribute-stream-count")?,
        usize_amount(
            ctx,
            limits.max_vertex_attribute_streams_per_mesh,
            "ply-attribute-stream-limit",
        )?,
    )?;
    let cells = vertex_streams
        .checked_mul(vertex_count)
        .and_then(|cells| {
            face_streams
                .checked_mul(face_count)
                .and_then(|face_cells| cells.checked_add(face_cells))
        })
        .ok_or_else(|| {
            resource_limit_failure(
                ctx,
                "max_total_vertex_attribute_cells",
                limits.max_total_vertex_attribute_cells,
            )
        })?;
    ctx.charge_batch([
        (
            ImportWorkClass::AttributeStreams,
            usize_amount(ctx, stream_count, "ply-attribute-stream-count")?,
        ),
        (
            ImportWorkClass::AttributeCells,
            usize_amount(ctx, cells, "ply-attribute-cell-count")?,
        ),
    ])
}

fn push_custom_scalar<'session>(
    ctx: &mut ParseContext<'session, '_>,
    attributes: &MeteredVec<'session, CustomAttributeAccumulator<'session>>,
    attribute_index: usize,
    name: &str,
    value: ScalarValue,
) -> ParseResult<()> {
    let Some(attribute) = attributes.as_slice().get(attribute_index) else {
        let _ = name;
        return Err(format_failure(
            ctx,
            PlyFailureCode::InternalInvariant,
            "PLY custom property references a missing attribute slot",
            None,
            Some("custom-attribute-slot"),
        ));
    };
    let mut data = attribute.data.try_borrow_mut().map_err(|_| {
        format_failure(
            ctx,
            PlyFailureCode::InternalInvariant,
            "PLY custom attribute storage was reentered",
            None,
            Some("custom-attribute-storage"),
        )
    })?;
    match (&mut *data, value) {
        (CustomAttributeData::F32(values), value) => {
            values.try_push_reserved(value.to_f32(ctx, name)?)?
        }
        (CustomAttributeData::F64(values), value) => {
            values.try_push_reserved(value.to_f64(ctx, name)?)?
        }
        (CustomAttributeData::U32(values), ScalarValue::U32(value)) => {
            values.try_push_reserved(value)?
        }
        (CustomAttributeData::U32(values), ScalarValue::I32(value)) if value >= 0 => {
            values.try_push_reserved(value as u32)?
        }
        (CustomAttributeData::I32(values), ScalarValue::I32(value)) => {
            values.try_push_reserved(value)?
        }
        _ => {
            let _ = name;
            return Err(format_failure(
                ctx,
                PlyFailureCode::InternalInvariant,
                "PLY custom property value does not match its declared type",
                None,
                Some("custom-attribute-type"),
            ));
        }
    }
    Ok(())
}

fn is_builtin_property(element: &str, name: &str) -> bool {
    matches!(
        name,
        "nx" | "ny" | "nz" | "red" | "r" | "green" | "g" | "blue" | "b" | "alpha" | "a"
    ) || (element == "vertex"
        && matches!(
            name,
            "x" | "y" | "z" | "s" | "t" | "u" | "v" | "texture_u" | "texture_v"
        ))
}

fn parse_ascii_scalar(
    token: &str,
    ty: ScalarType,
    line_offset: usize,
) -> Result<ScalarValue, PlyFailure> {
    match ty {
        ScalarType::I8 => parse_ascii_number::<i8>(token, line_offset, "signed-integer")
            .map(|value| ScalarValue::I32(value as i32)),
        ScalarType::I16 => parse_ascii_number::<i16>(token, line_offset, "signed-integer")
            .map(|value| ScalarValue::I32(value as i32)),
        ScalarType::I32 => {
            parse_ascii_number::<i32>(token, line_offset, "signed-integer").map(ScalarValue::I32)
        }
        ScalarType::U8 => parse_ascii_number::<u8>(token, line_offset, "unsigned-integer")
            .map(|value| ScalarValue::U32(value as u32)),
        ScalarType::U16 => parse_ascii_number::<u16>(token, line_offset, "unsigned-integer")
            .map(|value| ScalarValue::U32(value as u32)),
        ScalarType::U32 => {
            parse_ascii_number::<u32>(token, line_offset, "unsigned-integer").map(ScalarValue::U32)
        }
        ScalarType::F32 => parse_ascii_number::<f32>(token, line_offset, "float")
            .map(|value| ScalarValue::F64(value as f64)),
        ScalarType::F64 => {
            parse_ascii_number::<f64>(token, line_offset, "float").map(ScalarValue::F64)
        }
    }
}

fn parse_ascii_number<T>(
    token: &str,
    line_offset: usize,
    context: &'static str,
) -> Result<T, PlyFailure>
where
    T: std::str::FromStr,
{
    if token.len() > MAX_NUMERIC_LITERAL_BYTES {
        return Err(
            PlyFailure::new(PlyFailureCode::InvalidScalar, "invalid PLY scalar value")
                .at_byte(u64::try_from(line_offset).unwrap_or(u64::MAX))
                .with_context(context),
        );
    }
    token.parse::<T>().map_err(|_| {
        PlyFailure::new(PlyFailureCode::InvalidScalar, "invalid PLY scalar value")
            .at_byte(u64::try_from(line_offset).unwrap_or(u64::MAX))
            .with_context(context)
    })
}

fn parse_scalar_type(
    ctx: &mut ParseContext<'_, '_>,
    token: &str,
    line_offset: usize,
) -> ParseResult<ScalarType> {
    match token {
        "char" | "int8" => Ok(ScalarType::I8),
        "uchar" | "uint8" => Ok(ScalarType::U8),
        "short" | "int16" => Ok(ScalarType::I16),
        "ushort" | "uint16" => Ok(ScalarType::U16),
        "int" | "int32" => Ok(ScalarType::I32),
        "uint" | "uint32" => Ok(ScalarType::U32),
        "float" | "float32" => Ok(ScalarType::F32),
        "double" | "float64" => Ok(ScalarType::F64),
        other => {
            let _ = other;
            Err(format_failure(
                ctx,
                PlyFailureCode::InvalidSchema,
                "unsupported PLY scalar type",
                Some(line_offset),
                Some("scalar-type"),
            ))
        }
    }
}

fn parse_count(
    ctx: &mut ParseContext<'_, '_>,
    token: &str,
    line_offset: usize,
) -> ParseResult<usize> {
    if token.len() > MAX_NUMERIC_LITERAL_BYTES {
        return Err(ply_parse_error(
            ctx,
            PlyFailureCode::InvalidSchema,
            Some(line_offset),
            "invalid PLY element count",
        ));
    }
    ctx.poll()?;
    token.parse::<usize>().map_err(|_| {
        ply_parse_error(
            ctx,
            PlyFailureCode::InvalidSchema,
            Some(line_offset),
            "invalid PLY element count",
        )
    })
}

struct CheckedTokens<'line, 'session> {
    values: MeteredVec<'session, &'line str>,
}

impl<'line> CheckedTokens<'line, '_> {
    fn as_slice(&self) -> &[&'line str] {
        self.values.as_slice()
    }
}

fn checked_tokens<'line, 'session>(
    ctx: &mut ParseContext<'session, '_>,
    line: &'line str,
) -> ParseResult<CheckedTokens<'line, 'session>> {
    let mut values = ctx.vec("ply-tokens");
    let mut row = AsciiRow::new(line, 0);
    while let Some(token) = row.next_token(ctx)? {
        ctx.push(&mut values, token)?;
    }
    Ok(CheckedTokens { values })
}

fn scan_ascii_token_range(
    ctx: &mut ParseContext<'_, '_>,
    line: &str,
    byte_index: &mut usize,
) -> ParseResult<Option<std::ops::Range<usize>>> {
    let bytes = line.as_bytes();
    while bytes
        .get(*byte_index)
        .is_some_and(|byte| byte.is_ascii_whitespace())
    {
        *byte_index += 1;
        if (*byte_index).is_multiple_of(TEXT_SCAN_QUANTUM) {
            ctx.poll()?;
        }
    }
    if *byte_index == bytes.len() {
        return Ok(None);
    }
    let token_start = *byte_index;
    while bytes
        .get(*byte_index)
        .is_some_and(|byte| !byte.is_ascii_whitespace())
    {
        *byte_index += 1;
        if (*byte_index).is_multiple_of(TEXT_SCAN_QUANTUM) {
            ctx.poll()?;
        }
    }
    Ok(Some(token_start..*byte_index))
}

fn ascii_token(line: &str, range: std::ops::Range<usize>) -> Result<&str, PlyFailure> {
    line.get(range).ok_or_else(|| {
        PlyFailure::new(
            PlyFailureCode::InternalInvariant,
            "PLY token range is not a valid ASCII boundary",
        )
        .with_context("ascii-token-range")
    })
}

fn bounded_string<'session>(
    ctx: &mut ParseContext<'session, '_>,
    value: &str,
    label: &'static str,
) -> ParseResult<MeteredString<'session>> {
    let limit = ctx.limits().max_string_bytes;
    if value.len() > limit {
        ctx.poll()?;
        return Err(resource_limit_failure(ctx, "string-bytes", limit));
    }
    ctx.charge(
        ImportWorkClass::WorkUnits,
        usize_amount(ctx, value.len(), "ply-string-bytes")?,
    )?;
    if value.is_empty() {
        return Err(format_failure(
            ctx,
            PlyFailureCode::InvalidSchema,
            "PLY named header value must not be empty",
            None,
            Some(label),
        ));
    }
    let mut output = ctx.string("ply-header-string");
    ctx.append(&mut output, value)?;
    Ok(output)
}

#[derive(Debug, Clone, Copy)]
enum AsciiTextSurface {
    Header,
    Body,
}

impl AsciiTextSurface {
    const fn failure_code(self) -> PlyFailureCode {
        match self {
            Self::Header => PlyFailureCode::InvalidHeader,
            Self::Body => PlyFailureCode::InvalidRecord,
        }
    }

    const fn ascii_context(self) -> &'static str {
        match self {
            Self::Header => "header-ascii",
            Self::Body => "ascii-body",
        }
    }

    const fn newline_context(self) -> &'static str {
        match self {
            Self::Header => "header-newline",
            Self::Body => "ascii-body-newline",
        }
    }

    const fn control_context(self) -> &'static str {
        match self {
            Self::Header => "header-control",
            Self::Body => "ascii-body-control",
        }
    }
}

fn with_next_ascii_record<'session, 'inv: 'session, 'source, T>(
    ctx: &mut ParseContext<'session, 'inv>,
    text: &mut TextInputRecordCursor<'session, 'source>,
    surface: AsciiTextSurface,
    action: impl for<'line> FnOnce(
        &mut ParseContext<'session, 'inv>,
        &'line str,
        usize,
        TextDiagnosticLocation<'session>,
    ) -> ParseResult<T>,
) -> ParseResult<Option<T>> {
    match text.with_next_record(ctx, |ctx, input, _recoveries| {
        let mut lines = input.lines();
        let Some(line) = lines.next(ctx)? else {
            return Err(ctx.format_failure(PlyFailure::new(
                PlyFailureCode::InternalInvariant,
                "PLY text record produced no shared line view",
            )));
        };
        if lines.next(ctx)?.is_some() {
            return Err(ctx.format_failure(PlyFailure::new(
                PlyFailureCode::InternalInvariant,
                "PLY text record produced multiple shared line views",
            )));
        }
        let line_offset = raw_offset_usize(
            ctx,
            line.raw_content_range().start(),
            "ply-text-byte-offset",
        )?;
        action(
            ctx,
            line.text(),
            line_offset,
            line.start_diagnostic_location(),
        )
    })? {
        Ok(value) => Ok(value),
        Err(violation) => Err(text_conformance_failure(ctx, surface, violation)),
    }
}

fn text_conformance_failure(
    ctx: &mut ParseContext<'_, '_>,
    surface: AsciiTextSurface,
    violation: TextConformanceViolation,
) -> ParseFailure {
    let raw_offset = violation.raw_range().map(DiagnosticByteRange::start);
    match violation.kind() {
        TextConformanceViolationKind::ForbiddenBom => match raw_offset {
            Some(offset) => ctx.format_failure(
                PlyFailure::new(
                    PlyFailureCode::InvalidHeader,
                    "PLY text profile forbids a UTF-8 byte order mark",
                )
                .with_context("header-bom")
                .at_byte(offset),
            ),
            None => internal_text_conformance_failure(ctx, "forbidden-bom-range-missing"),
        },
        TextConformanceViolationKind::InvalidUtf8 | TextConformanceViolationKind::NonAscii => {
            byte_text_conformance_failure(ctx, surface, raw_offset, surface.ascii_context())
        }
        TextConformanceViolationKind::UnsupportedNewline => {
            byte_text_conformance_failure(ctx, surface, raw_offset, surface.newline_context())
        }
        TextConformanceViolationKind::ForbiddenControl => {
            byte_text_conformance_failure(ctx, surface, raw_offset, surface.control_context())
        }
        TextConformanceViolationKind::MissingTextProfile => {
            internal_text_conformance_failure(ctx, "missing-text-profile")
        }
        TextConformanceViolationKind::UnsupportedSourceEncoding => {
            internal_text_conformance_failure(ctx, "unsupported-source-encoding")
        }
        TextConformanceViolationKind::DecodingModeNotDeclared => {
            internal_text_conformance_failure(ctx, "decoding-mode-not-declared")
        }
        _ => internal_text_conformance_failure(ctx, "unknown-violation"),
    }
}

fn byte_text_conformance_failure(
    ctx: &mut ParseContext<'_, '_>,
    surface: AsciiTextSurface,
    raw_offset: Option<u64>,
    context: &'static str,
) -> ParseFailure {
    match raw_offset {
        Some(offset) => ctx.format_failure(
            PlyFailure::new(
                surface.failure_code(),
                "PLY input violates its ASCII text profile",
            )
            .with_context(context)
            .at_byte(offset),
        ),
        None => internal_text_conformance_failure(ctx, "text-violation-range-missing"),
    }
}

fn internal_text_conformance_failure(
    ctx: &mut ParseContext<'_, '_>,
    context: &'static str,
) -> ParseFailure {
    ctx.format_failure(
        PlyFailure::new(
            PlyFailureCode::InternalInvariant,
            "PLY shared text conformance contract failed",
        )
        .with_context(context),
    )
}

fn ply_parse_error(
    ctx: &mut ParseContext<'_, '_>,
    code: PlyFailureCode,
    byte_offset: Option<usize>,
    message: &'static str,
) -> ParseFailure {
    let mut failure = PlyFailure::new(code, message);
    if let Some(offset) = byte_offset {
        failure = failure.at_byte(u64::try_from(offset).unwrap_or(u64::MAX));
    }
    ctx.format_failure(failure)
}

fn format_failure(
    ctx: &mut ParseContext<'_, '_>,
    code: PlyFailureCode,
    message: &'static str,
    byte_offset: Option<usize>,
    context: Option<&'static str>,
) -> ParseFailure {
    let mut failure = PlyFailure::new(code, message);
    if let Some(offset) = byte_offset {
        failure = failure.at_byte(u64::try_from(offset).unwrap_or(u64::MAX));
    }
    if let Some(context) = context {
        failure = failure.with_context(context);
    }
    ctx.format_failure(failure)
}

fn parse_error(
    ctx: &mut ParseContext<'_, '_>,
    byte_offset: Option<usize>,
    message: &'static str,
) -> ParseFailure {
    ply_parse_error(ctx, PlyFailureCode::InvalidRecord, byte_offset, message)
}

fn usize_amount(
    ctx: &ParseContext<'_, '_>,
    value: usize,
    resource: &'static str,
) -> ParseResult<u64> {
    u64::try_from(value).map_err(|_| ctx.resource_limit_exceeded(resource, u64::MAX))
}

fn raw_offset_usize(
    ctx: &ParseContext<'_, '_>,
    value: u64,
    resource: &'static str,
) -> ParseResult<usize> {
    usize::try_from(value).map_err(|_| ctx.resource_limit_exceeded(resource, u64::MAX))
}

fn canonical_u32(
    ctx: &ParseContext<'_, '_>,
    value: usize,
    resource: &'static str,
) -> ParseResult<u32> {
    u32::try_from(value).map_err(|_| ctx.allocation_failure(resource))
}

fn canonical_contract_failure(
    ctx: &mut ParseContext<'_, '_>,
    subject: &'static str,
) -> ParseFailure {
    format_failure(
        ctx,
        PlyFailureCode::InternalInvariant,
        "PLY complete-batch authoring violates its canonical contract",
        None,
        Some(subject),
    )
}

fn decimal_digits(value: usize) -> usize {
    value
        .checked_ilog10()
        .map_or(1, |exponent| exponent as usize + 1)
}

fn resource_limit_failure(
    ctx: &ParseContext<'_, '_>,
    resource: &'static str,
    limit: usize,
) -> ParseFailure {
    let limit = u64::try_from(limit).unwrap_or(u64::MAX);
    ctx.resource_limit_exceeded(resource, limit)
}

fn preflight_limit(
    ctx: &mut ParseContext<'_, '_>,
    amount: usize,
    maximum: usize,
    class: ImportWorkClass,
) -> ParseResult<()> {
    if amount > maximum {
        ctx.charge(class, usize_amount(ctx, amount, "ply-limit-amount")?)?;
        return Err(resource_limit_failure(ctx, "ply-limit-amount", maximum));
    }
    Ok(())
}

fn metadata_entry_count(ctx: &ParseContext<'_, '_>, header: &Header<'_>) -> ParseResult<usize> {
    let limits = ctx.limits();
    2usize
        .checked_add(header.comments.len())
        .and_then(|count| count.checked_add(header.obj_infos.len()))
        .ok_or_else(|| ctx.resource_limit_exceeded("max_work_units", limits.max_work_units))
}

fn append_string_metadata<'session>(
    ctx: &mut ParseContext<'session, '_>,
    metadata: &mut MeteredVec<'session, PendingMetadata<'session>>,
    key: &str,
    value: &str,
) -> ParseResult<()> {
    let mut key_storage = ctx.string("ply-metadata-key");
    ctx.append(&mut key_storage, key)?;
    let mut value_storage = ctx.string("ply-metadata-value");
    ctx.append(&mut value_storage, value)?;
    metadata.try_push_reserved(PendingMetadata {
        key: key_storage,
        value: value_storage,
    })
}

fn append_indexed_string_metadata<'session>(
    ctx: &mut ParseContext<'session, '_>,
    metadata: &mut MeteredVec<'session, PendingMetadata<'session>>,
    prefix: &str,
    index: usize,
    value: &str,
) -> ParseResult<()> {
    let mut key = ctx.string("ply-metadata-key");
    ctx.append(&mut key, prefix)?;
    ctx.write_fmt(&mut key, format_args!("{index}"))?;
    let mut value_storage = ctx.string("ply-metadata-value");
    ctx.append(&mut value_storage, value)?;
    metadata.try_push_reserved(PendingMetadata {
        key,
        value: value_storage,
    })
}

fn order_metadata(
    ctx: &mut ParseContext<'_, '_>,
    metadata: &mut MeteredVec<'_, PendingMetadata<'_>>,
) -> ParseResult<()> {
    let batch_size = metadata.len().clamp(1, MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS);
    let mut comparison_index = 0;
    metadata.try_sort_unstable_by(|left, right| {
        if comparison_index == 0 {
            ctx.charge(ImportWorkClass::WorkUnits, batch_size as u64)?;
        }
        comparison_index = (comparison_index + 1) % batch_size;
        // Generated keys have fixed prefixes and at most usize::MAX's decimal digits.
        Ok(left.key.as_str().cmp(right.key.as_str()))
    })
}

fn order_custom_attributes(
    ctx: &mut ParseContext<'_, '_>,
    attributes: &mut MeteredVec<'_, CustomAttributeStorage<'_>>,
) -> ParseResult<()> {
    let batch_size = attributes
        .len()
        .clamp(1, MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS);
    let mut comparison_index = 0;
    attributes.try_sort_unstable_by(|left, right| {
        if comparison_index == 0 {
            ctx.charge(ImportWorkClass::WorkUnits, batch_size as u64)?;
        }
        comparison_index = (comparison_index + 1) % batch_size;
        Ok((&left.semantic, left.domain).cmp(&(&right.semantic, right.domain)))
    })
}

fn canonical_string_bytes(
    ctx: &mut ParseContext<'_, '_>,
    header: &Header<'_>,
) -> ParseResult<usize> {
    let limits = ctx.limits();
    let format_len = match header.format {
        PlyFormat::Ascii => "ascii".len(),
        PlyFormat::BinaryLittleEndian => "binary_little_endian".len(),
        PlyFormat::BinaryBigEndian => "binary_big_endian".len(),
    };
    let mut total = "ply:format"
        .len()
        .checked_add(format_len)
        .and_then(|value| value.checked_add("ply:source".len()))
        .and_then(|value| value.checked_add(ctx.source().as_str().len()))
        .and_then(|value| value.checked_add(MESH_NAME.len()))
        .and_then(|value| value.checked_add(NODE_NAME.len()))
        .ok_or_else(|| {
            resource_limit_failure(
                ctx,
                "max_canonical_string_bytes",
                limits.max_canonical_string_bytes,
            )
        })?;
    for (index, comment) in header.comments.as_slice().iter().enumerate() {
        poll_collection(ctx, index)?;
        let key_len = "ply:comment_"
            .len()
            .checked_add(decimal_digits(index))
            .ok_or_else(|| {
                resource_limit_failure(
                    ctx,
                    "max_canonical_string_bytes",
                    limits.max_canonical_string_bytes,
                )
            })?;
        total = total
            .checked_add(key_len)
            .and_then(|value| value.checked_add(comment.len()))
            .ok_or_else(|| {
                resource_limit_failure(
                    ctx,
                    "max_canonical_string_bytes",
                    limits.max_canonical_string_bytes,
                )
            })?;
    }
    for (index, info) in header.obj_infos.as_slice().iter().enumerate() {
        poll_collection(ctx, index)?;
        let key_len = "ply:obj_info_"
            .len()
            .checked_add(decimal_digits(index))
            .ok_or_else(|| {
                resource_limit_failure(
                    ctx,
                    "max_canonical_string_bytes",
                    limits.max_canonical_string_bytes,
                )
            })?;
        total = total
            .checked_add(key_len)
            .and_then(|value| value.checked_add(info.len()))
            .ok_or_else(|| {
                resource_limit_failure(
                    ctx,
                    "max_canonical_string_bytes",
                    limits.max_canonical_string_bytes,
                )
            })?;
    }
    Ok(total)
}

fn poll_collection(ctx: &mut ParseContext<'_, '_>, index: usize) -> ParseResult<()> {
    if index.is_multiple_of(MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS) {
        ctx.poll()?;
    }
    Ok(())
}

fn array2(bytes: &[u8]) -> [u8; 2] {
    [bytes[0], bytes[1]]
}

fn array4(bytes: &[u8]) -> [u8; 4] {
    [bytes[0], bytes[1], bytes[2], bytes[3]]
}

fn array8(bytes: &[u8]) -> [u8; 8] {
    [
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]
}
