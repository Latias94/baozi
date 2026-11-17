use crate::GltfFailure;
use baozi_import::ParseContext;
use baozi_import::{ImportWorkClass, MeteredVec, ParseFailure, ParseResult};
use std::cmp::Ordering;

#[cfg(test)]
#[path = "json_syntax/control_tests.rs"]
mod control_tests;

const UTF8_BOM: &[u8; 3] = &[0xef, 0xbb, 0xbf];
const SCAN_CHUNK_BYTES: usize = 4 * 1024;
const KEY_COMPARE_CHUNK_BYTES: usize = SCAN_CHUNK_BYTES / 2;
const MAX_JSON_NESTING_DEPTH: usize = 256;

type ScanResult<T> = ParseResult<T>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ValueKind {
    Object,
    Array,
    String,
    Number,
    Bool,
    Null,
}

/// A single lexical event. Containers carry only their opening offset until close.
#[derive(Clone, Copy)]
pub(crate) struct Token {
    pub(crate) kind: ValueKind,
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) escaped: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Key {
    pub(crate) member: Option<SourceMember>,
    pub(crate) token: Token,
}

#[derive(Clone, Copy)]
pub(crate) enum Event {
    Value(Token),
    Key(Key),
    End(Token),
}

fn publish_ledger_limit<T>(
    ctx: &mut ParseContext<'_, '_>,
    class: ImportWorkClass,
    attempted: u64,
) -> ParseResult<T> {
    ctx.charge(class, attempted)?;
    Err(ctx.format_failure(GltfFailure::internal(
        "JSON scanner predicted a limit that the session accepted",
    )))
}

#[derive(Clone, Copy)]
struct JsonStats {
    tokens: u64,
    containers: u64,
}

impl JsonStats {
    const fn new() -> Self {
        Self {
            tokens: 0,
            containers: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct JsonKey {
    raw_start: usize,
    raw_end: usize,
    content_start: usize,
    content_end: usize,
}

#[derive(Clone, Copy)]
struct JsonFrame {
    state: FrameState,
    key_start: usize,
    raw_start: usize,
    unique_keys: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SourceMember {
    Scenes,
    Nodes,
    Meshes,
    Primitives,
    Materials,
    Textures,
    Images,
    Samplers,
    Skins,
    Buffers,
    BufferViews,
    Accessors,
    Animations,
    Channels,
    Cameras,
    Extensions,
    Extras,
    Asset,
    PbrMetallicRoughness,
    BaseColorTexture,
    MetallicRoughnessTexture,
    NormalTexture,
    OcclusionTexture,
    EmissiveTexture,
    Sparse,
    Indices,
    Values,
    Target,
    Orthographic,
    Perspective,
    KhrTextureTransform,
    KhrMaterialsUnlit,
    KhrMaterialsEmissiveStrength,
    EmissiveStrength,
    KhrMaterialsClearcoat,
    ClearcoatFactor,
    ClearcoatRoughnessFactor,
    ClearcoatTexture,
    ClearcoatRoughnessTexture,
    ClearcoatNormalTexture,
    KhrMaterialsSheen,
    SheenColorFactor,
    SheenRoughnessFactor,
    SheenColorTexture,
    SheenRoughnessTexture,
    Index,
    TexCoord,
    Offset,
    Rotation,
    Scale,
    KhrLightsPunctual,
    Lights,
    Light,
    Spot,
    Name,
    Type,
    Color,
    Intensity,
    Range,
    InnerConeAngle,
    OuterConeAngle,
    AlphaCutoff,
    AlphaMode,
    AspectRatio,
    Attributes,
    BaseColorFactor,
    Buffer,
    BufferView,
    ByteLength,
    ByteOffset,
    ByteStride,
    Camera,
    Children,
    ComponentType,
    Copyright,
    Count,
    DoubleSided,
    EmissiveFactor,
    ExtensionsRequired,
    ExtensionsUsed,
    Generator,
    Input,
    Interpolation,
    InverseBindMatrices,
    Joints,
    MagFilter,
    Material,
    Matrix,
    Max,
    Mesh,
    MetallicFactor,
    MimeType,
    Min,
    MinFilter,
    MinVersion,
    Mode,
    Node,
    Normalized,
    Output,
    Path,
    RoughnessFactor,
    Sampler,
    Scene,
    Skeleton,
    Skin,
    Source,
    Strength,
    Targets,
    Translation,
    Uri,
    Version,
    Weights,
    WrapS,
    WrapT,
    Xmag,
    Yfov,
    Ymag,
    Zfar,
    Znear,
}

impl SourceMember {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Scenes => "scenes",
            Self::Nodes => "nodes",
            Self::Meshes => "meshes",
            Self::Primitives => "primitives",
            Self::Materials => "materials",
            Self::Textures => "textures",
            Self::Images => "images",
            Self::Samplers => "samplers",
            Self::Skins => "skins",
            Self::Buffers => "buffers",
            Self::BufferViews => "bufferViews",
            Self::Accessors => "accessors",
            Self::Animations => "animations",
            Self::Channels => "channels",
            Self::Cameras => "cameras",
            Self::Extensions => "extensions",
            Self::Extras => "extras",
            Self::Asset => "asset",
            Self::PbrMetallicRoughness => "pbrMetallicRoughness",
            Self::BaseColorTexture => "baseColorTexture",
            Self::MetallicRoughnessTexture => "metallicRoughnessTexture",
            Self::NormalTexture => "normalTexture",
            Self::OcclusionTexture => "occlusionTexture",
            Self::EmissiveTexture => "emissiveTexture",
            Self::Sparse => "sparse",
            Self::Indices => "indices",
            Self::Values => "values",
            Self::Target => "target",
            Self::Orthographic => "orthographic",
            Self::Perspective => "perspective",
            Self::KhrTextureTransform => "KHR_texture_transform",
            Self::KhrMaterialsUnlit => "KHR_materials_unlit",
            Self::KhrMaterialsEmissiveStrength => "KHR_materials_emissive_strength",
            Self::EmissiveStrength => "emissiveStrength",
            Self::KhrMaterialsClearcoat => "KHR_materials_clearcoat",
            Self::ClearcoatFactor => "clearcoatFactor",
            Self::ClearcoatRoughnessFactor => "clearcoatRoughnessFactor",
            Self::ClearcoatTexture => "clearcoatTexture",
            Self::ClearcoatRoughnessTexture => "clearcoatRoughnessTexture",
            Self::ClearcoatNormalTexture => "clearcoatNormalTexture",
            Self::KhrMaterialsSheen => "KHR_materials_sheen",
            Self::SheenColorFactor => "sheenColorFactor",
            Self::SheenRoughnessFactor => "sheenRoughnessFactor",
            Self::SheenColorTexture => "sheenColorTexture",
            Self::SheenRoughnessTexture => "sheenRoughnessTexture",
            Self::Index => "index",
            Self::TexCoord => "texCoord",
            Self::Offset => "offset",
            Self::Rotation => "rotation",
            Self::Scale => "scale",
            Self::KhrLightsPunctual => "KHR_lights_punctual",
            Self::Lights => "lights",
            Self::Light => "light",
            Self::Spot => "spot",
            Self::Name => "name",
            Self::Type => "type",
            Self::Color => "color",
            Self::Intensity => "intensity",
            Self::Range => "range",
            Self::InnerConeAngle => "innerConeAngle",
            Self::OuterConeAngle => "outerConeAngle",
            Self::AlphaCutoff => "alphaCutoff",
            Self::AlphaMode => "alphaMode",
            Self::AspectRatio => "aspectRatio",
            Self::Attributes => "attributes",
            Self::BaseColorFactor => "baseColorFactor",
            Self::Buffer => "buffer",
            Self::BufferView => "bufferView",
            Self::ByteLength => "byteLength",
            Self::ByteOffset => "byteOffset",
            Self::ByteStride => "byteStride",
            Self::Camera => "camera",
            Self::Children => "children",
            Self::ComponentType => "componentType",
            Self::Copyright => "copyright",
            Self::Count => "count",
            Self::DoubleSided => "doubleSided",
            Self::EmissiveFactor => "emissiveFactor",
            Self::ExtensionsRequired => "extensionsRequired",
            Self::ExtensionsUsed => "extensionsUsed",
            Self::Generator => "generator",
            Self::Input => "input",
            Self::Interpolation => "interpolation",
            Self::InverseBindMatrices => "inverseBindMatrices",
            Self::Joints => "joints",
            Self::MagFilter => "magFilter",
            Self::Material => "material",
            Self::Matrix => "matrix",
            Self::Max => "max",
            Self::Mesh => "mesh",
            Self::MetallicFactor => "metallicFactor",
            Self::MimeType => "mimeType",
            Self::Min => "min",
            Self::MinFilter => "minFilter",
            Self::MinVersion => "minVersion",
            Self::Mode => "mode",
            Self::Node => "node",
            Self::Normalized => "normalized",
            Self::Output => "output",
            Self::Path => "path",
            Self::RoughnessFactor => "roughnessFactor",
            Self::Sampler => "sampler",
            Self::Scene => "scene",
            Self::Skeleton => "skeleton",
            Self::Skin => "skin",
            Self::Source => "source",
            Self::Strength => "strength",
            Self::Targets => "targets",
            Self::Translation => "translation",
            Self::Uri => "uri",
            Self::Version => "version",
            Self::Weights => "weights",
            Self::WrapS => "wrapS",
            Self::WrapT => "wrapT",
            Self::Xmag => "xmag",
            Self::Yfov => "yfov",
            Self::Ymag => "ymag",
            Self::Zfar => "zfar",
            Self::Znear => "znear",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FrameState {
    ArrayValueOrEnd,
    ArrayValue,
    ArrayCommaOrEnd,
    ObjectKeyOrEnd,
    ObjectKey,
    ObjectColon,
    ObjectValue,
    ObjectCommaOrEnd,
}

pub(crate) struct Reader<'scope, 'bytes> {
    bytes: &'bytes [u8],
    raw_base: u64,
    is_glb: bool,
    cursor: usize,
    polled_cursor: usize,
    admitted_cursor: usize,
    root_started: bool,
    root_end: Option<usize>,
    frames: MeteredVec<'scope, JsonFrame>,
    keys: MeteredVec<'scope, JsonKey>,
    pending: Option<Event>,
    published: bool,
    stats: JsonStats,
}

impl<'scope, 'bytes> Reader<'scope, 'bytes> {
    pub(crate) fn new(
        ctx: &mut ParseContext<'scope, '_>,
        bytes: &'bytes [u8],
        raw_base: u64,
        is_glb: bool,
    ) -> ParseResult<Self> {
        ctx.enforce_resource_limit(
            "gltf-decoded-utf8-bytes",
            to_u64(bytes.len()),
            ctx.limits().max_decoded_utf8_bytes,
        )?;
        Ok(Self {
            bytes,
            raw_base,
            is_glb,
            cursor: 0,
            polled_cursor: 0,
            admitted_cursor: 0,
            root_started: false,
            root_end: None,
            frames: ctx.vec("gltf-json-frame-stack"),
            keys: ctx.vec("gltf-json-object-keys"),
            pending: None,
            published: false,
            stats: JsonStats::new(),
        })
    }

    pub(crate) fn cursor(&self) -> usize {
        self.cursor
    }

    pub(crate) fn depth(&self) -> usize {
        self.frames.len()
    }

    pub(crate) fn require_unique_object_keys(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<()> {
        self.active_frame_mut(ctx)?.unique_keys = true;
        Ok(())
    }

    /// Grammar remains iterative; a consumer can stop on the first schema error it knows.
    pub(crate) fn next(&mut self, ctx: &mut ParseContext<'scope, '_>) -> ScanResult<Option<Event>> {
        if !self.root_started && self.bytes.starts_with(UTF8_BOM) {
            self.consume(UTF8_BOM.len(), ctx)?;
            self.flush(ctx)?;
            return Err(ctx.format_failure(GltfFailure::forbidden_bom(self.raw_base)));
        }
        loop {
            if let Some(event) = self.pending.take() {
                return Ok(Some(event));
            }
            if self.root_end.is_some() {
                if !self.published {
                    self.scan_trailing(ctx)?;
                    self.flush(ctx)?;
                    ctx.charge_batch([
                        (ImportWorkClass::Tokens, self.stats.tokens),
                        (ImportWorkClass::Records, self.stats.containers),
                    ])?;
                    self.published = true;
                }
                return Ok(None);
            }
            self.skip_whitespace(ctx)?;
            if let Some(frame) = self.frames.as_slice().last().copied() {
                self.scan_frame(frame, ctx)?;
            } else if !self.root_started {
                if self.cursor == self.bytes.len() {
                    return self.syntax_error(
                        "json-document",
                        self.cursor,
                        0,
                        "glTF JSON is missing a root value",
                        ctx,
                    );
                }
                self.root_started = true;
                self.scan_value(ctx)?;
                if self.frames.is_empty() {
                    self.root_end = Some(self.cursor);
                }
            } else {
                return Err(ctx.format_failure(GltfFailure::internal(
                    "glTF JSON root completion state is inconsistent",
                )));
            }
        }
    }

    fn scan_frame(
        &mut self,
        frame: JsonFrame,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<()> {
        match frame.state {
            FrameState::ArrayValueOrEnd if self.peek() == Some(b']') => {
                self.close_container(b']', ctx)
            }
            FrameState::ArrayValueOrEnd | FrameState::ArrayValue => {
                if self.cursor == self.bytes.len() {
                    return self.syntax_error(
                        "json-array",
                        self.cursor,
                        0,
                        "glTF JSON array is missing a value",
                        ctx,
                    );
                }
                self.set_frame_state(FrameState::ArrayCommaOrEnd, ctx)?;
                self.scan_value(ctx)
            }
            FrameState::ArrayCommaOrEnd => match self.peek() {
                Some(b',') => {
                    self.count_token(ctx)?;
                    self.consume(1, ctx)?;
                    self.set_frame_state(FrameState::ArrayValue, ctx)
                }
                Some(b']') => self.close_container(b']', ctx),
                Some(_) => self.syntax_error_current(
                    "json-array",
                    self.cursor,
                    "glTF JSON array expects a comma or closing bracket",
                    ctx,
                ),
                None => self.syntax_error(
                    "json-array",
                    self.cursor,
                    0,
                    "glTF JSON array is not closed",
                    ctx,
                ),
            },
            FrameState::ObjectKeyOrEnd if self.peek() == Some(b'}') => {
                self.close_container(b'}', ctx)
            }
            FrameState::ObjectKeyOrEnd | FrameState::ObjectKey => {
                if self.peek() != Some(b'"') {
                    let length = self.current_scalar_length(ctx)?;
                    return self.syntax_error(
                        "json-object",
                        self.cursor,
                        length,
                        "glTF JSON object expects a quoted object key",
                        ctx,
                    );
                }
                let key = self.scan_string(ctx)?;
                let member = if frame.unique_keys {
                    ctx.poll()?;
                    ctx.push(
                        &mut self.keys,
                        JsonKey {
                            raw_start: key.raw_start,
                            raw_end: key.raw_end,
                            content_start: key.content_start,
                            content_end: key.content_end,
                        },
                    )?;
                    source_member(self.bytes, key.content_start, key.content_end)
                } else {
                    None
                };
                self.active_frame_mut(ctx)?.state = FrameState::ObjectColon;
                self.pending = Some(Event::Key(Key {
                    member,
                    token: Token {
                        kind: ValueKind::String,
                        start: key.raw_start,
                        end: key.raw_end,
                        escaped: key.escaped,
                    },
                }));
                Ok(())
            }
            FrameState::ObjectColon => match self.peek() {
                Some(b':') => {
                    self.count_token(ctx)?;
                    self.consume(1, ctx)?;
                    self.set_frame_state(FrameState::ObjectValue, ctx)
                }
                Some(_) => self.syntax_error_current(
                    "json-object",
                    self.cursor,
                    "glTF JSON object key is missing a colon",
                    ctx,
                ),
                None => self.syntax_error(
                    "json-object",
                    self.cursor,
                    0,
                    "glTF JSON object key is missing a colon",
                    ctx,
                ),
            },
            FrameState::ObjectValue => {
                if self.cursor == self.bytes.len() {
                    return self.syntax_error(
                        "json-object",
                        self.cursor,
                        0,
                        "glTF JSON object key is missing a value",
                        ctx,
                    );
                }
                self.set_frame_state(FrameState::ObjectCommaOrEnd, ctx)?;
                self.scan_value(ctx)
            }
            FrameState::ObjectCommaOrEnd => match self.peek() {
                Some(b',') => {
                    self.count_token(ctx)?;
                    self.consume(1, ctx)?;
                    self.set_frame_state(FrameState::ObjectKey, ctx)
                }
                Some(b'}') => self.close_container(b'}', ctx),
                Some(_) => self.syntax_error_current(
                    "json-object",
                    self.cursor,
                    "glTF JSON object expects a comma or closing brace",
                    ctx,
                ),
                None => self.syntax_error(
                    "json-object",
                    self.cursor,
                    0,
                    "glTF JSON object is not closed",
                    ctx,
                ),
            },
        }
    }

    fn scan_value(&mut self, ctx: &mut ParseContext<'scope, '_>) -> ScanResult<()> {
        let start = self.cursor;
        let mut escaped = false;
        let kind = match self.peek() {
            Some(b'{') => return self.open_container(FrameState::ObjectKeyOrEnd, ctx),
            Some(b'[') => return self.open_container(FrameState::ArrayValueOrEnd, ctx),
            Some(b'"') => {
                escaped = self.scan_string(ctx)?.escaped;
                ValueKind::String
            }
            Some(b't') => {
                self.scan_literal(b"true", ctx)?;
                ValueKind::Bool
            }
            Some(b'f') => {
                self.scan_literal(b"false", ctx)?;
                ValueKind::Bool
            }
            Some(b'n') => {
                self.scan_literal(b"null", ctx)?;
                ValueKind::Null
            }
            Some(b'-' | b'0'..=b'9') => {
                self.scan_number(ctx)?;
                ValueKind::Number
            }
            Some(byte) if byte >= 0x80 => {
                let length = self.valid_utf8_scalar_width(ctx)?;
                return self.syntax_error(
                    "json-document",
                    start,
                    length,
                    "glTF JSON value begins with an unexpected Unicode scalar",
                    ctx,
                );
            }
            Some(_) => {
                return self.syntax_error(
                    "json-document",
                    start,
                    1,
                    "glTF JSON value begins with an unexpected byte",
                    ctx,
                );
            }
            None => {
                return self.syntax_error(
                    "json-document",
                    start,
                    0,
                    "glTF JSON is missing a value",
                    ctx,
                );
            }
        };
        self.pending = Some(Event::Value(Token {
            kind,
            start,
            end: self.cursor,
            escaped,
        }));
        Ok(())
    }

    fn open_container(
        &mut self,
        state: FrameState,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<()> {
        let depth = self
            .frames
            .len()
            .checked_add(1)
            .ok_or_else(|| ctx.allocation_failure("gltf-json-nesting-depth"))?;
        self.enforce_usize_limit(
            "gltf-json-nesting-depth",
            depth,
            MAX_JSON_NESTING_DEPTH,
            ctx,
        )?;
        self.count_token(ctx)?;

        let containers =
            self.increment_counter(self.stats.containers, "gltf-json-containers", ctx)?;
        let record_limit = to_u64(ctx.limits().max_records);
        if containers > record_limit {
            self.flush(ctx)?;
            return publish_ledger_limit(ctx, ImportWorkClass::Records, containers);
        }
        self.stats.containers = containers;

        ctx.poll()?;
        ctx.push(
            &mut self.frames,
            JsonFrame {
                state,
                key_start: self.keys.len(),
                raw_start: self.cursor,
                unique_keys: false,
            },
        )?;
        let start = self.cursor;
        self.consume(1, ctx)?;
        self.pending = Some(Event::Value(Token {
            kind: if state == FrameState::ObjectKeyOrEnd {
                ValueKind::Object
            } else {
                ValueKind::Array
            },
            start,
            end: self.cursor,
            escaped: false,
        }));
        Ok(())
    }

    fn close_container(
        &mut self,
        expected: u8,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<()> {
        if self.peek() != Some(expected) {
            let byte_offset = self.absolute_offset(self.cursor, ctx)?;
            return Err(ctx.format_failure(GltfFailure::invalid_json(
                "json-syntax-map",
                byte_offset,
                0,
                "glTF JSON container close state is inconsistent",
            )));
        }
        self.count_token(ctx)?;
        self.consume(1, ctx)?;
        let Some(closed) = self.frames.pop() else {
            let byte_offset = self.absolute_offset(self.cursor, ctx)?;
            return Err(ctx.format_failure(GltfFailure::invalid_json(
                "json-syntax-map",
                byte_offset,
                0,
                "glTF JSON container stack underflowed",
            )));
        };
        if expected == b'}' {
            if closed.unique_keys {
                validate_duplicate_keys(
                    ctx,
                    self.bytes,
                    self.raw_base,
                    &mut self.keys,
                    closed.key_start,
                    self.stats,
                )?;
            }
            self.keys.truncate(closed.key_start);
        }
        self.pending = Some(Event::End(Token {
            kind: if expected == b'}' {
                ValueKind::Object
            } else {
                ValueKind::Array
            },
            start: closed.raw_start,
            end: self.cursor,
            escaped: false,
        }));
        if self.frames.is_empty() {
            self.root_end = Some(self.cursor);
        }
        Ok(())
    }

    fn scan_string(&mut self, ctx: &mut ParseContext<'scope, '_>) -> ScanResult<ScannedString> {
        self.count_token(ctx)?;
        let raw_start = self.cursor;
        self.consume(1, ctx)?;
        let content_start = self.cursor;
        let mut escaped = false;

        loop {
            let Some(byte) = self.peek() else {
                return self.syntax_error(
                    "json-string",
                    raw_start,
                    self.cursor - raw_start,
                    "glTF JSON string is not closed",
                    ctx,
                );
            };
            match byte {
                b'"' => {
                    let content_end = self.cursor;
                    self.consume(1, ctx)?;
                    return Ok(ScannedString {
                        raw_start,
                        raw_end: self.cursor,
                        content_start,
                        content_end,
                        escaped,
                    });
                }
                0x00..=0x1f => {
                    return self.syntax_error(
                        "json-string",
                        self.cursor,
                        1,
                        "glTF JSON string contains an unescaped control character",
                        ctx,
                    );
                }
                b'\\' => {
                    escaped = true;
                    let escape_start = self.cursor;
                    self.consume_string_bytes(content_start, 1, ctx)?;
                    let Some(escape) = self.peek() else {
                        return self.syntax_error(
                            "json-string",
                            escape_start,
                            self.cursor - escape_start,
                            "glTF JSON string ends inside an escape",
                            ctx,
                        );
                    };
                    match escape {
                        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {
                            self.consume_string_bytes(content_start, 1, ctx)?;
                        }
                        b'u' => {
                            self.consume_string_bytes(content_start, 1, ctx)?;
                            let first = self.scan_hex_quad(content_start, escape_start, ctx)?;
                            if (0xd800..=0xdbff).contains(&first) {
                                if self.peek() != Some(b'\\')
                                    || self.bytes.get(self.cursor + 1) != Some(&b'u')
                                {
                                    return self.syntax_error(
                                        "json-string",
                                        escape_start,
                                        self.cursor - escape_start,
                                        "glTF JSON high surrogate is not paired",
                                        ctx,
                                    );
                                }
                                let low_start = self.cursor;
                                self.consume_string_bytes(content_start, 2, ctx)?;
                                let low = self.scan_hex_quad(content_start, low_start, ctx)?;
                                if !(0xdc00..=0xdfff).contains(&low) {
                                    return self.syntax_error(
                                        "json-string",
                                        low_start,
                                        self.cursor - low_start,
                                        "glTF JSON high surrogate has an invalid low surrogate",
                                        ctx,
                                    );
                                }
                            } else if (0xdc00..=0xdfff).contains(&first) {
                                return self.syntax_error(
                                    "json-string",
                                    escape_start,
                                    self.cursor - escape_start,
                                    "glTF JSON contains an unpaired low surrogate",
                                    ctx,
                                );
                            }
                        }
                        _ => {
                            return self.syntax_error_current(
                                "json-string",
                                self.cursor,
                                "glTF JSON string contains an invalid escape",
                                ctx,
                            );
                        }
                    }
                }
                0x20..=0x7f => {
                    self.consume_string_bytes(content_start, 1, ctx)?;
                }
                _ => {
                    let width = self.valid_utf8_scalar_width(ctx)?;
                    self.enforce_string_bytes(content_start, width, ctx)?;
                    self.consume(width, ctx)?;
                }
            }
        }
    }

    fn scan_hex_quad(
        &mut self,
        content_start: usize,
        escape_start: usize,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<u16> {
        let mut value = 0_u16;
        for _ in 0..4 {
            let Some(byte) = self.peek() else {
                return self.syntax_error(
                    "json-string",
                    escape_start,
                    self.cursor - escape_start,
                    "glTF JSON Unicode escape is truncated",
                    ctx,
                );
            };
            let Some(digit) = hex_value(byte) else {
                return self.syntax_error_current(
                    "json-string",
                    self.cursor,
                    "glTF JSON Unicode escape contains a non-hex digit",
                    ctx,
                );
            };
            self.consume_string_bytes(content_start, 1, ctx)?;
            value = (value << 4) | u16::from(digit);
        }
        Ok(value)
    }

    fn scan_number(&mut self, ctx: &mut ParseContext<'scope, '_>) -> ScanResult<()> {
        self.count_token(ctx)?;
        let start = self.cursor;

        if self.peek() == Some(b'-') {
            self.consume_number_byte(start, ctx)?;
        }
        match self.peek() {
            Some(b'0') => {
                self.consume_number_byte(start, ctx)?;
                if self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                    return self.syntax_error(
                        "json-number",
                        self.cursor,
                        1,
                        "glTF JSON number has a leading zero",
                        ctx,
                    );
                }
            }
            Some(b'1'..=b'9') => {
                while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                    self.consume_number_byte(start, ctx)?;
                }
            }
            Some(_) => {
                return self.syntax_error_current(
                    "json-number",
                    self.cursor,
                    "glTF JSON number is missing an integer digit",
                    ctx,
                );
            }
            None => {
                return self.syntax_error(
                    "json-number",
                    self.cursor,
                    0,
                    "glTF JSON number is missing an integer digit",
                    ctx,
                );
            }
        }

        if self.peek() == Some(b'.') {
            self.consume_number_byte(start, ctx)?;
            if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                return self.syntax_error(
                    "json-number",
                    self.cursor,
                    usize::from(self.cursor < self.bytes.len()),
                    "glTF JSON number fraction is missing a digit",
                    ctx,
                );
            }
            while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                self.consume_number_byte(start, ctx)?;
            }
        }

        if self.peek().is_some_and(|byte| matches!(byte, b'e' | b'E')) {
            self.consume_number_byte(start, ctx)?;
            if self.peek().is_some_and(|byte| matches!(byte, b'+' | b'-')) {
                self.consume_number_byte(start, ctx)?;
            }
            if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                return self.syntax_error(
                    "json-number",
                    self.cursor,
                    usize::from(self.cursor < self.bytes.len()),
                    "glTF JSON number exponent is missing a digit",
                    ctx,
                );
            }
            while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                self.consume_number_byte(start, ctx)?;
            }
        }

        if self.peek().is_some_and(|byte| !is_value_delimiter(byte)) {
            return self.syntax_error_current(
                "json-number",
                self.cursor,
                "glTF JSON number has an invalid terminator",
                ctx,
            );
        }
        Ok(())
    }

    fn scan_literal(
        &mut self,
        literal: &[u8],
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<()> {
        self.count_token(ctx)?;
        let start = self.cursor;
        for expected in literal {
            let attempted = self
                .cursor
                .checked_add(1)
                .and_then(|end| end.checked_sub(start))
                .ok_or_else(|| ctx.allocation_failure("gltf-json-literal-bytes"))?;
            self.enforce_usize_limit(
                "gltf-json-literal-bytes",
                attempted,
                ctx.limits().max_token_bytes,
                ctx,
            )?;
            match self.peek() {
                Some(actual) if actual == *expected => self.consume(1, ctx)?,
                Some(_) => {
                    return self.syntax_error_current(
                        "json-literal",
                        self.cursor,
                        "glTF JSON literal is malformed",
                        ctx,
                    );
                }
                None => {
                    return self.syntax_error(
                        "json-literal",
                        start,
                        self.cursor - start,
                        "glTF JSON literal is truncated",
                        ctx,
                    );
                }
            }
        }
        if self.peek().is_some_and(|byte| !is_value_delimiter(byte)) {
            return self.syntax_error_current(
                "json-literal",
                self.cursor,
                "glTF JSON literal has an invalid terminator",
                ctx,
            );
        }
        Ok(())
    }

    fn scan_trailing(&mut self, ctx: &mut ParseContext<'scope, '_>) -> ScanResult<()> {
        self.skip_whitespace(ctx)?;
        if self.cursor == self.bytes.len() {
            return Ok(());
        }
        let length = self.current_scalar_length(ctx)?;
        let (subject, reason) = if self.is_glb {
            (
                "json-padding",
                "GLB JSON padding contains non-whitespace content",
            )
        } else {
            (
                "json-document",
                "glTF JSON contains trailing content after the root value",
            )
        };
        self.syntax_error(subject, self.cursor, length, reason, ctx)
    }

    fn skip_whitespace(&mut self, ctx: &mut ParseContext<'scope, '_>) -> ScanResult<()> {
        while self.peek().is_some_and(is_json_whitespace) {
            self.consume(1, ctx)?;
        }
        Ok(())
    }

    fn count_token(&mut self, ctx: &mut ParseContext<'scope, '_>) -> ScanResult<()> {
        let attempted = self
            .stats
            .tokens
            .checked_add(1)
            .ok_or_else(|| ctx.allocation_failure("gltf-json-token-count"))?;
        if attempted > ctx.limits().max_tokens {
            self.flush(ctx)?;
            return publish_ledger_limit(ctx, ImportWorkClass::Tokens, attempted);
        }
        self.stats.tokens = attempted;
        Ok(())
    }

    fn increment_counter(
        &self,
        current: u64,
        resource: &'static str,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<u64> {
        let attempted = current
            .checked_add(1)
            .ok_or_else(|| ctx.allocation_failure(resource))?;
        Ok(attempted)
    }

    fn consume_string_bytes(
        &mut self,
        content_start: usize,
        amount: usize,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<()> {
        self.enforce_string_bytes(content_start, amount, ctx)?;
        self.consume(amount, ctx)
    }

    fn enforce_string_bytes(
        &mut self,
        content_start: usize,
        amount: usize,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<()> {
        let end = self
            .cursor
            .checked_add(amount)
            .ok_or_else(|| ctx.allocation_failure("gltf-json-string-bytes"))?;
        let attempted = end
            .checked_sub(content_start)
            .ok_or_else(|| ctx.allocation_failure("gltf-json-string-bytes"))?;
        self.enforce_usize_limit(
            "gltf-json-string-bytes",
            attempted,
            ctx.limits().max_token_bytes,
            ctx,
        )
    }

    fn consume_number_byte(
        &mut self,
        start: usize,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<()> {
        let attempted = self
            .cursor
            .checked_add(1)
            .and_then(|end| end.checked_sub(start))
            .ok_or_else(|| ctx.allocation_failure("gltf-json-number-bytes"))?;
        self.enforce_usize_limit(
            "gltf-json-number-bytes",
            attempted,
            ctx.limits().max_token_bytes,
            ctx,
        )?;
        self.consume(1, ctx)
    }

    fn enforce_usize_limit(
        &mut self,
        resource: &'static str,
        attempted: usize,
        limit: usize,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<()> {
        if attempted > limit {
            self.flush(ctx)?;
            return Err(ctx.resource_limit_exceeded(resource, to_u64(limit)));
        }
        Ok(())
    }

    fn set_frame_state(
        &mut self,
        state: FrameState,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<()> {
        self.active_frame_mut(ctx)?.state = state;
        Ok(())
    }

    fn active_frame_mut(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<&mut JsonFrame> {
        let byte_offset = self.absolute_offset(self.cursor, ctx)?;
        let Some(frame) = self.frames.as_mut_slice().last_mut() else {
            return Err(ctx.format_failure(GltfFailure::invalid_json(
                "json-syntax-map",
                byte_offset,
                0,
                "glTF JSON frame state update has no active frame",
            )));
        };
        Ok(frame)
    }

    fn current_scalar_length(&mut self, ctx: &mut ParseContext<'scope, '_>) -> ScanResult<usize> {
        match self.peek() {
            Some(byte) if byte >= 0x80 => self.valid_utf8_scalar_width(ctx),
            Some(_) => Ok(1),
            None => Ok(0),
        }
    }

    fn valid_utf8_scalar_width(&mut self, ctx: &mut ParseContext<'scope, '_>) -> ScanResult<usize> {
        let lead = self.bytes[self.cursor];
        let width = match lead {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => 1,
        };
        // Poll before classifying this indivisible raw unit.
        if self.cursor - self.polled_cursor + width > SCAN_CHUNK_BYTES {
            self.flush(ctx)?;
        }
        let end = self.cursor.saturating_add(width).min(self.bytes.len());
        let encoded = &self.bytes[self.cursor..end];
        match std::str::from_utf8(encoded) {
            Ok(value) if value.chars().count() == 1 => Ok(width),
            Ok(_) => {
                let byte_offset = self.absolute_offset(self.cursor, ctx)?;
                Err(ctx.format_failure(GltfFailure::invalid_json(
                    "json-syntax-map",
                    byte_offset,
                    to_u64(encoded.len()),
                    "glTF JSON UTF-8 scalar probe was ambiguous",
                )))
            }
            Err(source) => {
                let byte_length = source.error_len().unwrap_or(encoded.len()).max(1);
                self.flush(ctx)?;
                let byte_offset = self.absolute_offset(self.cursor, ctx)?;
                Err(ctx.format_failure(GltfFailure::invalid_utf8(
                    source,
                    byte_offset,
                    to_u64(byte_length),
                )))
            }
        }
    }

    fn syntax_error<T>(
        &mut self,
        subject: &'static str,
        offset: usize,
        length: usize,
        reason: &'static str,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<T> {
        // Do not read a suffix solely to replace an earlier known grammar error.
        self.flush(ctx)?;
        let byte_offset = self.absolute_offset(offset, ctx)?;
        Err(ctx.format_failure(GltfFailure::invalid_json(
            subject,
            byte_offset,
            to_u64(length),
            reason,
        )))
    }

    fn syntax_error_current<T>(
        &mut self,
        subject: &'static str,
        offset: usize,
        reason: &'static str,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ScanResult<T> {
        let length = self.current_scalar_length(ctx)?;
        self.syntax_error(subject, offset, length, reason, ctx)
    }

    fn consume(&mut self, amount: usize, ctx: &mut ParseContext<'scope, '_>) -> ScanResult<()> {
        let end = self
            .cursor
            .checked_add(amount)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| ctx.allocation_failure("gltf-json-scan-offset"))?;
        while end > self.admitted_cursor {
            let len = (self.bytes.len() - self.admitted_cursor).min(SCAN_CHUNK_BYTES);
            ctx.charge(ImportWorkClass::WorkUnits, to_u64(len))?;
            self.admitted_cursor += len;
        }
        self.cursor = end;
        if self.cursor - self.polled_cursor >= SCAN_CHUNK_BYTES {
            self.flush(ctx)?;
        }
        Ok(())
    }

    fn flush(&mut self, ctx: &mut ParseContext<'scope, '_>) -> ScanResult<()> {
        ctx.poll()?;
        self.polled_cursor = self.cursor;
        Ok(())
    }

    fn absolute_offset(
        &self,
        relative: usize,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> ParseResult<u64> {
        self.raw_base
            .checked_add(
                u64::try_from(relative)
                    .map_err(|_| ctx.allocation_failure("gltf-json-byte-offset"))?,
            )
            .ok_or_else(|| ctx.allocation_failure("gltf-json-byte-offset"))
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.cursor).copied()
    }
}

struct ScannedString {
    raw_start: usize,
    raw_end: usize,
    content_start: usize,
    content_end: usize,
    escaped: bool,
}

/// Fixed schema and source-map names share tags; arbitrary keys never allocate path strings.
/// The extra decode is bounded by the longest recognized ASCII name, even for escaped keys.
fn source_member(bytes: &[u8], content_start: usize, content_end: usize) -> Option<SourceMember> {
    let mut scalars = DecodedScalars::new(bytes, content_start, content_end);
    let mut name = [0_u8; crate::document::KHR_MATERIALS_EMISSIVE_STRENGTH.len()];
    let mut length = 0;
    loop {
        match scalars.next_scalar() {
            Ok(None) => break,
            Ok(Some(scalar)) if scalar <= 0x7f && length < name.len() => {
                name[length] = scalar as u8;
                length += 1;
            }
            _ => return None,
        }
    }
    Some(match &name[..length] {
        b"scenes" => SourceMember::Scenes,
        b"nodes" => SourceMember::Nodes,
        b"meshes" => SourceMember::Meshes,
        b"primitives" => SourceMember::Primitives,
        b"materials" => SourceMember::Materials,
        b"textures" => SourceMember::Textures,
        b"images" => SourceMember::Images,
        b"samplers" => SourceMember::Samplers,
        b"skins" => SourceMember::Skins,
        b"buffers" => SourceMember::Buffers,
        b"bufferViews" => SourceMember::BufferViews,
        b"accessors" => SourceMember::Accessors,
        b"animations" => SourceMember::Animations,
        b"channels" => SourceMember::Channels,
        b"cameras" => SourceMember::Cameras,
        b"extensions" => SourceMember::Extensions,
        b"extras" => SourceMember::Extras,
        b"asset" => SourceMember::Asset,
        b"pbrMetallicRoughness" => SourceMember::PbrMetallicRoughness,
        b"baseColorTexture" => SourceMember::BaseColorTexture,
        b"metallicRoughnessTexture" => SourceMember::MetallicRoughnessTexture,
        b"normalTexture" => SourceMember::NormalTexture,
        b"occlusionTexture" => SourceMember::OcclusionTexture,
        b"emissiveTexture" => SourceMember::EmissiveTexture,
        b"sparse" => SourceMember::Sparse,
        b"indices" => SourceMember::Indices,
        b"values" => SourceMember::Values,
        b"target" => SourceMember::Target,
        b"orthographic" => SourceMember::Orthographic,
        b"perspective" => SourceMember::Perspective,
        b"KHR_texture_transform" => SourceMember::KhrTextureTransform,
        b"KHR_materials_unlit" => SourceMember::KhrMaterialsUnlit,
        b"KHR_materials_emissive_strength" => SourceMember::KhrMaterialsEmissiveStrength,
        b"emissiveStrength" => SourceMember::EmissiveStrength,
        b"KHR_materials_clearcoat" => SourceMember::KhrMaterialsClearcoat,
        b"clearcoatFactor" => SourceMember::ClearcoatFactor,
        b"clearcoatRoughnessFactor" => SourceMember::ClearcoatRoughnessFactor,
        b"clearcoatTexture" => SourceMember::ClearcoatTexture,
        b"clearcoatRoughnessTexture" => SourceMember::ClearcoatRoughnessTexture,
        b"clearcoatNormalTexture" => SourceMember::ClearcoatNormalTexture,
        b"KHR_materials_sheen" => SourceMember::KhrMaterialsSheen,
        b"sheenColorFactor" => SourceMember::SheenColorFactor,
        b"sheenRoughnessFactor" => SourceMember::SheenRoughnessFactor,
        b"sheenColorTexture" => SourceMember::SheenColorTexture,
        b"sheenRoughnessTexture" => SourceMember::SheenRoughnessTexture,
        b"index" => SourceMember::Index,
        b"texCoord" => SourceMember::TexCoord,
        b"offset" => SourceMember::Offset,
        b"rotation" => SourceMember::Rotation,
        b"scale" => SourceMember::Scale,
        b"KHR_lights_punctual" => SourceMember::KhrLightsPunctual,
        b"lights" => SourceMember::Lights,
        b"light" => SourceMember::Light,
        b"spot" => SourceMember::Spot,
        b"name" => SourceMember::Name,
        b"type" => SourceMember::Type,
        b"color" => SourceMember::Color,
        b"intensity" => SourceMember::Intensity,
        b"range" => SourceMember::Range,
        b"innerConeAngle" => SourceMember::InnerConeAngle,
        b"outerConeAngle" => SourceMember::OuterConeAngle,
        b"alphaCutoff" => SourceMember::AlphaCutoff,
        b"alphaMode" => SourceMember::AlphaMode,
        b"aspectRatio" => SourceMember::AspectRatio,
        b"attributes" => SourceMember::Attributes,
        b"baseColorFactor" => SourceMember::BaseColorFactor,
        b"buffer" => SourceMember::Buffer,
        b"bufferView" => SourceMember::BufferView,
        b"byteLength" => SourceMember::ByteLength,
        b"byteOffset" => SourceMember::ByteOffset,
        b"byteStride" => SourceMember::ByteStride,
        b"camera" => SourceMember::Camera,
        b"children" => SourceMember::Children,
        b"componentType" => SourceMember::ComponentType,
        b"copyright" => SourceMember::Copyright,
        b"count" => SourceMember::Count,
        b"doubleSided" => SourceMember::DoubleSided,
        b"emissiveFactor" => SourceMember::EmissiveFactor,
        b"extensionsRequired" => SourceMember::ExtensionsRequired,
        b"extensionsUsed" => SourceMember::ExtensionsUsed,
        b"generator" => SourceMember::Generator,
        b"input" => SourceMember::Input,
        b"interpolation" => SourceMember::Interpolation,
        b"inverseBindMatrices" => SourceMember::InverseBindMatrices,
        b"joints" => SourceMember::Joints,
        b"magFilter" => SourceMember::MagFilter,
        b"material" => SourceMember::Material,
        b"matrix" => SourceMember::Matrix,
        b"max" => SourceMember::Max,
        b"mesh" => SourceMember::Mesh,
        b"metallicFactor" => SourceMember::MetallicFactor,
        b"mimeType" => SourceMember::MimeType,
        b"min" => SourceMember::Min,
        b"minFilter" => SourceMember::MinFilter,
        b"minVersion" => SourceMember::MinVersion,
        b"mode" => SourceMember::Mode,
        b"node" => SourceMember::Node,
        b"normalized" => SourceMember::Normalized,
        b"output" => SourceMember::Output,
        b"path" => SourceMember::Path,
        b"roughnessFactor" => SourceMember::RoughnessFactor,
        b"sampler" => SourceMember::Sampler,
        b"scene" => SourceMember::Scene,
        b"skeleton" => SourceMember::Skeleton,
        b"skin" => SourceMember::Skin,
        b"source" => SourceMember::Source,
        b"strength" => SourceMember::Strength,
        b"targets" => SourceMember::Targets,
        b"translation" => SourceMember::Translation,
        b"uri" => SourceMember::Uri,
        b"version" => SourceMember::Version,
        b"weights" => SourceMember::Weights,
        b"wrapS" => SourceMember::WrapS,
        b"wrapT" => SourceMember::WrapT,
        b"xmag" => SourceMember::Xmag,
        b"yfov" => SourceMember::Yfov,
        b"ymag" => SourceMember::Ymag,
        b"zfar" => SourceMember::Zfar,
        b"znear" => SourceMember::Znear,
        _ => return None,
    })
}

fn validate_duplicate_keys(
    ctx: &mut ParseContext<'_, '_>,
    bytes: &[u8],
    raw_base: u64,
    keys: &mut MeteredVec<'_, JsonKey>,
    start: usize,
    stats: JsonStats,
) -> ParseResult<()> {
    let end = keys.len();
    if end - start < 2 {
        return Ok(());
    }
    let mut compared_bytes = 0;
    let mut duplicate: Option<JsonKey> = None;
    let mut ordered = true;
    for pair in keys.as_slice()[start..].windows(2) {
        match decoded_keys_cmp(ctx, bytes, &pair[0], &pair[1], &mut compared_bytes)? {
            Ordering::Greater => {
                ordered = false;
                break;
            }
            Ordering::Equal => {
                if duplicate.is_none_or(|current| pair[1].raw_start < current.raw_start) {
                    duplicate = Some(pair[1]);
                }
            }
            Ordering::Less => {}
        }
    }
    if !ordered {
        keys.try_sort_range_unstable_by(start..end, |left, right| {
            Ok::<_, ParseFailure>(
                decoded_keys_cmp(ctx, bytes, left, right, &mut compared_bytes)?
                    .then_with(|| left.raw_start.cmp(&right.raw_start)),
            )
        })?;
        duplicate = None;
        for pair in keys.as_slice()[start..].windows(2) {
            if decoded_keys_cmp(ctx, bytes, &pair[0], &pair[1], &mut compared_bytes)?
                == Ordering::Equal
                && duplicate.is_none_or(|current| pair[1].raw_start < current.raw_start)
            {
                duplicate = Some(pair[1]);
            }
        }
    }
    ctx.poll()?;
    if let Some(duplicate) = duplicate {
        let byte_offset = raw_base
            .checked_add(to_u64(duplicate.raw_start))
            .ok_or_else(|| ctx.allocation_failure("gltf-json-byte-offset"))?;
        let byte_length = duplicate
            .raw_end
            .checked_sub(duplicate.raw_start)
            .map(to_u64)
            .ok_or_else(|| ctx.allocation_failure("gltf-json-key-range"))?;
        // Rejection during scanning precedes admit's publication of syntax counters.
        ctx.charge_batch([
            (ImportWorkClass::Tokens, stats.tokens),
            (ImportWorkClass::Records, stats.containers),
        ])?;
        return Err(ctx.format_failure(GltfFailure::invalid_json(
            "json-object-key",
            byte_offset,
            byte_length,
            "glTF JSON object contains a duplicate key",
        )));
    }
    Ok(())
}

fn decoded_keys_cmp(
    ctx: &mut ParseContext<'_, '_>,
    bytes: &[u8],
    left: &JsonKey,
    right: &JsonKey,
    compared_bytes: &mut usize,
) -> ParseResult<Ordering> {
    ctx.charge(ImportWorkClass::WorkUnits, 1)?;
    let mut left = DecodedScalars::new(bytes, left.content_start, left.content_end);
    let mut right = DecodedScalars::new(bytes, right.content_start, right.content_end);
    let mut left_admitted = left.cursor;
    let mut right_admitted = right.cursor;
    loop {
        // Admit both raw windows before decoding even an indivisible surrogate pair.
        if left.cursor.saturating_add(12).min(left.end) > left_admitted
            || right.cursor.saturating_add(12).min(right.end) > right_admitted
        {
            let left_end = left
                .cursor
                .saturating_add(KEY_COMPARE_CHUNK_BYTES)
                .min(left.end);
            let right_end = right
                .cursor
                .saturating_add(KEY_COMPARE_CHUNK_BYTES)
                .min(right.end);
            ctx.charge(
                ImportWorkClass::WorkUnits,
                to_u64((left_end - left_admitted) + (right_end - right_admitted)),
            )?;
            left_admitted = left_end;
            right_admitted = right_end;
        }
        // A pair consumes at most 24 raw bytes, including two escaped surrogate pairs.
        if *compared_bytes > SCAN_CHUNK_BYTES - 24 {
            ctx.poll()?;
            *compared_bytes = 0;
        }
        let left_start = left.cursor;
        let right_start = right.cursor;
        let scalars = (left.next_scalar(), right.next_scalar());
        *compared_bytes += (left.cursor - left_start) + (right.cursor - right_start);
        match scalars {
            (Ok(left), Ok(right)) => {
                let ordering = left.cmp(&right);
                if ordering != Ordering::Equal || left.is_none() {
                    return Ok(ordering);
                }
            }
            _ => {
                return Err(ctx.format_failure(GltfFailure::invalid_json(
                    "json-syntax-map",
                    0,
                    0,
                    "validated JSON key could not be decoded during comparison",
                )));
            }
        }
    }
}

pub(crate) struct DecodedScalars<'bytes> {
    bytes: &'bytes [u8],
    cursor: usize,
    end: usize,
}

impl<'bytes> DecodedScalars<'bytes> {
    pub(crate) const fn new(bytes: &'bytes [u8], cursor: usize, end: usize) -> Self {
        Self { bytes, cursor, end }
    }

    pub(crate) const fn position(&self) -> usize {
        self.cursor
    }

    pub(crate) fn next_scalar(&mut self) -> Result<Option<u32>, ()> {
        if self.cursor == self.end {
            return Ok(None);
        }
        let byte = *self.bytes.get(self.cursor).ok_or(())?;
        if byte == b'\\' {
            let escape = *self.bytes.get(self.cursor + 1).ok_or(())?;
            self.cursor += 2;
            let scalar = match escape {
                b'"' | b'\\' | b'/' => u32::from(escape),
                b'b' => 0x08,
                b'f' => 0x0c,
                b'n' => 0x0a,
                b'r' => 0x0d,
                b't' => 0x09,
                b'u' => {
                    let first = self.read_hex_quad()?;
                    if (0xd800..=0xdbff).contains(&first) {
                        if self.bytes.get(self.cursor) != Some(&b'\\')
                            || self.bytes.get(self.cursor + 1) != Some(&b'u')
                        {
                            return Err(());
                        }
                        self.cursor += 2;
                        let low = self.read_hex_quad()?;
                        if !(0xdc00..=0xdfff).contains(&low) {
                            return Err(());
                        }
                        0x1_0000 + ((u32::from(first) - 0xd800) << 10) + (u32::from(low) - 0xdc00)
                    } else if (0xdc00..=0xdfff).contains(&first) {
                        return Err(());
                    } else {
                        u32::from(first)
                    }
                }
                _ => return Err(()),
            };
            return Ok(Some(scalar));
        }

        if byte < 0x80 {
            self.cursor += 1;
            return Ok(Some(u32::from(byte)));
        }
        let width = match byte {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return Err(()),
        };
        let scalar_end = self.cursor.checked_add(width).ok_or(())?;
        if scalar_end > self.end {
            return Err(());
        }
        let encoded = std::str::from_utf8(&self.bytes[self.cursor..scalar_end]).map_err(|_| ())?;
        let scalar = encoded.chars().next().ok_or(())? as u32;
        self.cursor = scalar_end;
        Ok(Some(scalar))
    }

    fn read_hex_quad(&mut self) -> Result<u16, ()> {
        let mut value = 0_u16;
        for _ in 0..4 {
            let digit = hex_value(*self.bytes.get(self.cursor).ok_or(())?).ok_or(())?;
            self.cursor += 1;
            value = (value << 4) | u16::from(digit);
        }
        Ok(value)
    }
}

const fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

const fn is_json_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

const fn is_value_delimiter(byte: u8) -> bool {
    is_json_whitespace(byte) || matches!(byte, b',' | b']' | b'}')
}

fn to_u64(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::document::decode::Declarations;
    use crate::source_map::{
        SourceEntityId, SourceEntityKind, SourceExtensionKind, SourcePayloadKind,
        SourcePayloadSite, SourcePayloads, SourceRange,
    };
    use baozi_import::{
        DetectionOutcome, DetectionResult, DetectionScope, Format, FormatDescriptor,
        FormatSelection, ImportConfigOverlay, ImportOperationControl, ImportRequest,
        ImportRequestLayer, OptionCompileLimits, Probe, ReadConfidence, ReadHint,
        RegistryBuildLimits, RegistryBuilder,
    };
    use baozi_io::AssetPath;
    use std::error::Error;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering as AtomicOrdering},
    };

    type TestResult = Result<(), Box<dyn Error>>;
    type Inspect = fn(&mut ParseContext<'_, '_>, &SourcePayloads<'_>, &Declarations<'_>);

    struct InspectAdmission {
        inspect: Inspect,
        inspected: Arc<AtomicBool>,
    }

    impl Format for InspectAdmission {
        type Options = baozi_import::NoFormatOptions;

        fn compile_defaults(
            &self,
            scope: &mut baozi_import::RegistryBuildScope<'_>,
        ) -> std::result::Result<
            baozi_import::CompiledOptions<Self::Options>,
            baozi_import::OptionCompileError,
        > {
            Self::Options::compile_defaults(scope)
        }

        fn descriptor(&self) -> FormatDescriptor {
            crate::format_descriptor()
        }

        fn detect(
            &self,
            _: &Probe<'_>,
            _: &ReadHint,
            _: &mut DetectionScope<'_, '_>,
        ) -> DetectionResult<DetectionOutcome> {
            Ok(DetectionOutcome::Match(ReadConfidence::Certain))
        }

        fn parse(
            &self,
            _: &Self::Options,
            context: &mut baozi_import::ParseContext<'_, '_>,
        ) -> ParseResult<()> {
            let surfaces = crate::admission::admit(context)?;
            let (_, declarations) = surfaces.into_parts();
            (self.inspect)(context, &declarations.payloads, &declarations);
            self.inspected.store(true, AtomicOrdering::SeqCst);
            // Inspect actual streamed declarations before relational validation and scene construction.
            Err(context.format_failure(GltfFailure::internal("source map inspection completed")))
        }
    }

    pub(super) fn admission_plan(
        inspect: Inspect,
        inspected: Arc<AtomicBool>,
    ) -> Result<baozi_import::ImportPlan, Box<dyn Error>> {
        let mut registry = RegistryBuilder::new();
        registry.register(InspectAdmission { inspect, inspected })?;
        let request = registry.freeze(RegistryBuildLimits::default())?.plan(
            &ImportRequest::from_layers(
                ImportRequestLayer::default(),
                ImportRequestLayer::new(ImportConfigOverlay::default().with_format_selection(
                    FormatSelection::Forced(baozi_import::authoring::FormatId::new(
                        crate::FORMAT_ID,
                    )?),
                )),
            ),
            OptionCompileLimits::default(),
        )?;
        Ok(request)
    }

    pub(crate) fn inspect_admission(bytes: &[u8], inspect: Inspect) -> TestResult {
        let inspected = Arc::new(AtomicBool::new(false));
        let request = admission_plan(inspect, Arc::clone(&inspected))?;
        let result = request.read_bytes(
            AssetPath::new("mapping.gltf")?,
            bytes,
            ImportOperationControl::default(),
        );
        assert!(
            inspected.load(AtomicOrdering::SeqCst),
            "admission failed before inspection"
        );
        result
            .expect_err("inspection must stop before scene construction")
            .into_operation_failure()?;
        Ok(())
    }

    fn id(
        kind: SourceEntityKind,
        parent_index: Option<usize>,
        source_index: usize,
    ) -> SourceEntityId {
        SourceEntityId {
            kind,
            parent_index,
            source_index,
        }
    }

    fn assert_raw(scope: &mut ParseContext<'_, '_>, range: SourceRange, expected: &str) {
        let raw = range.raw_range();
        let start = usize::try_from(raw.start).expect("fixture offset fits usize");
        let end = usize::try_from(raw.end).expect("fixture offset fits usize");
        assert_eq!(
            scope.primary_bytes().get(start..end),
            Some(expected.as_bytes())
        );
    }

    pub(super) fn glb(json: &[u8]) -> Vec<u8> {
        let json_length = (json.len() + 3) & !3;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"glTF");
        bytes.extend_from_slice(&2_u32.to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(20 + json_length).unwrap().to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(json_length).unwrap().to_le_bytes());
        bytes.extend_from_slice(b"JSON");
        bytes.extend_from_slice(json);
        bytes.resize(20 + json_length, b' ');
        bytes
    }

    #[test]
    fn raw_ranges_preserve_unicode_escaped_keys_and_glb_offsets() -> TestResult {
        let json = " \r\n{\"asset\":{\"version\":\"2.0\"},\"n\\u006fdes\":[{\"name\":\"包子🦀\",\"e\\u0078tras\": [\"原始\",{\"nodes\":[{}]}]}]}\n";
        fn inspect(
            scope: &mut ParseContext<'_, '_>,
            map: &SourcePayloads<'_>,
            declarations: &Declarations<'_>,
        ) {
            let base = if scope.primary_bytes().starts_with(b"glTF") {
                20
            } else {
                0
            };
            let document_range = declarations.source_range;
            assert_eq!(document_range.byte_offset, base + 3);
            assert_raw(
                scope,
                document_range,
                "{\"asset\":{\"version\":\"2.0\"},\"n\\u006fdes\":[{\"name\":\"包子🦀\",\"e\\u0078tras\": [\"原始\",{\"nodes\":[{}]}]}]}",
            );
            assert_raw(
                scope,
                declarations.tables.nodes[0].source_range,
                "{\"name\":\"包子🦀\",\"e\\u0078tras\": [\"原始\",{\"nodes\":[{}]}]}",
            );
            let payloads = map.payloads_for(id(SourceEntityKind::Node, None, 0));
            assert_eq!(payloads.len(), 1);
            assert_eq!(payloads[0].kind, SourcePayloadKind::Extras);
            assert_raw(scope, payloads[0].key_range, "\"e\\u0078tras\"");
            assert_raw(
                scope,
                payloads[0].member_range,
                "\"e\\u0078tras\": [\"原始\",{\"nodes\":[{}]}]",
            );
            assert_raw(
                scope,
                payloads[0].value_range,
                "[\"原始\",{\"nodes\":[{}]}]",
            );
        }
        inspect_admission(json.as_bytes(), inspect)?;
        inspect_admission(&glb(json.as_bytes()), inspect)
    }

    #[test]
    fn streamed_rows_keep_original_source_ordinals() -> TestResult {
        let json = br#"{"asset":{"version":"2.0"},"nodes":[{}, {"name":"node"}, {}],"extras":{"nodes":[{}]}}"#;
        inspect_admission(json, |scope, payloads, declarations| {
            assert_eq!(declarations.tables.nodes.len(), 3);
            assert_raw(scope, declarations.tables.nodes[0].source_range, "{}");
            assert_raw(
                scope,
                declarations.tables.nodes[1].source_range,
                r#"{"name":"node"}"#,
            );
            assert_raw(scope, declarations.tables.nodes[2].source_range, "{}");
            assert!(
                declarations.tables.nodes[0].source_range.byte_offset
                    < declarations.tables.nodes[2].source_range.byte_offset
            );
            assert_eq!(payloads.payloads().len(), 1);
        })
    }

    #[test]
    fn payloads_retain_owners_sites_unknown_names_and_all_texture_binding_locations() -> TestResult
    {
        let json = br#"{
          "asset":{"version":"2.0","extras":null},
          "materials":[{
            "extensions":{"KHR_texture_transform":{"extras":{"nodes":[{}]}}},
            "pbrMetallicRoughness":{
              "extras":true,
              "baseColorTexture":{"index":0,"extensions":{"KHR_texture_transform":{"texCoord":0,"extras":null},"VENDOR_\u0078":[]}},
              "metallicRoughnessTexture":{"index":0,"extensions":{"KHR_texture_transform":{"texCoord":1}}}
            },
            "normalTexture":{"index":0,"extensions":{"KHR_texture_transform":{"texCoord":2}}},
            "occlusionTexture":{"index":0,"extensions":{"KHR_texture_transform":{"texCoord":3}}},
            "emissiveTexture":{"index":0,"e\u0078tras":"raw", "extensions":{"KHR_texture_\u0074ransform":{"texCoord":4}}}
          }],
          "nodes":[{"extras":false,"extensions":{}},{"extensions":{"extras":0}}],
          "accessors":[{"count":1,"componentType":5126,"type":"SCALAR","sparse":{"count":1,"extras":[],"indices":{"bufferView":0,"componentType":5121,"extras":2},"values":{"bufferView":0,"extensions":{"VENDOR_sparse":{}}}}}],
          "animations":[{"channels":[{"sampler":0,"target":{"path":"translation","extras":3}}],"samplers":[{"input":0,"output":0,"extras":4}]}],
          "cameras":[{"type":"perspective","perspective":{"yfov":1,"znear":0.1,"extras":5}}]
        }"#;
        inspect_admission(json, |scope, map, _declarations| {
            let material = id(SourceEntityKind::Material, None, 0);
            let payloads = map.payloads_for(material);
            for (site, tex_coord) in [
                (SourcePayloadSite::BaseColorTexture, 0),
                (SourcePayloadSite::MetallicRoughnessTexture, 1),
                (SourcePayloadSite::NormalTexture, 2),
                (SourcePayloadSite::OcclusionTexture, 3),
                (SourcePayloadSite::EmissiveTexture, 4),
            ] {
                let payload = payloads
                    .iter()
                    .find(|payload| {
                        payload.site == site
                            && payload.kind
                                == SourcePayloadKind::Extension(
                                    SourceExtensionKind::KhrTextureTransform,
                                )
                    })
                    .unwrap();
                let expected = if tex_coord == 0 {
                    r#"{"texCoord":0,"extras":null}"#.to_owned()
                } else {
                    format!(r#"{{"texCoord":{tex_coord}}}"#)
                };
                assert_raw(scope, payload.value_range, &expected);
            }
            let unknown = payloads
                .iter()
                .find(|payload| {
                    payload.kind == SourcePayloadKind::Extension(SourceExtensionKind::Other)
                })
                .unwrap();
            assert_eq!(unknown.site, SourcePayloadSite::BaseColorTexture);
            assert_raw(scope, unknown.key_range, r#""VENDOR_\u0078""#);
            assert_raw(scope, unknown.value_range, "[]");
            let unsupported_site = payloads
                .iter()
                .find(|payload| {
                    payload.site == SourcePayloadSite::Entity
                        && payload.kind
                            == SourcePayloadKind::Extension(
                                SourceExtensionKind::KhrTextureTransform,
                            )
                })
                .unwrap();
            assert_raw(
                scope,
                unsupported_site.value_range,
                r#"{"extras":{"nodes":[{}]}}"#,
            );
            let node_payloads = map.payloads_for(id(SourceEntityKind::Node, None, 1));
            assert_eq!(node_payloads.len(), 2);
            assert_eq!(
                node_payloads[1].kind,
                SourcePayloadKind::Extension(SourceExtensionKind::Other)
            );
            assert_raw(scope, node_payloads[1].key_range, r#""extras""#);
            for (owner, site) in [
                (
                    id(SourceEntityKind::Document, None, 0),
                    SourcePayloadSite::Asset,
                ),
                (material, SourcePayloadSite::MaterialPbrMetallicRoughness),
                (material, SourcePayloadSite::EmissiveTexture),
                (material, SourcePayloadSite::BaseColorTextureTransform),
                (
                    id(SourceEntityKind::Accessor, None, 0),
                    SourcePayloadSite::AccessorSparse,
                ),
                (
                    id(SourceEntityKind::Accessor, None, 0),
                    SourcePayloadSite::AccessorSparseIndices,
                ),
                (
                    id(SourceEntityKind::AnimationChannel, Some(0), 0),
                    SourcePayloadSite::AnimationChannelTarget,
                ),
                (
                    id(SourceEntityKind::AnimationSampler, Some(0), 0),
                    SourcePayloadSite::Entity,
                ),
                (
                    id(SourceEntityKind::Camera, None, 0),
                    SourcePayloadSite::CameraPerspective,
                ),
            ] {
                assert!(
                    map.payloads_for(owner)
                        .iter()
                        .any(|payload| payload.site == site
                            && payload.kind == SourcePayloadKind::Extras),
                    "missing payload at {owner:?}/{site:?}"
                );
            }
            assert!(
                map.payloads_for(id(SourceEntityKind::Node, None, 99))
                    .is_empty()
            );
        })
    }

    #[test]
    fn material_unlit_shapes_keep_raw_ranges_and_glb_offsets() -> TestResult {
        let json = r#"{"asset":{"version":"2.0"},
            "materials":[
                {"extensions":{"KHR_materials_unlit" : {}}},
                {"extensions":{"KHR_materials_unlit" : {"extras":null}}},
                {"extensions":{"KHR_materials_unlit" : {"extras":7,"extensions":{}}}},
                {"extensions":{"KHR_materials_unlit" : {"extras":"包子🦀","extensions":null}}},
                {"extensions":{"KHR_materials_unlit" : {"extensions":false}}},
                {"extensions":{"KHR_materials_unlit" : null}},
                {"extensions":{"KHR_materials_unlit" : 7}},
                {"extensions":{"KHR_materials_unlit" : true}},
                {"extensions":{"KHR_materials_unlit" : "raw"}},
                {"extensions":{"KHR_materials_unlit" : [{"extras":false,"extensions":{"KHR_materials_unlit":{}}}]}}
            ]
        }"#;
        fn inspect(
            scope: &mut ParseContext<'_, '_>,
            map: &SourcePayloads<'_>,
            _declarations: &Declarations<'_>,
        ) {
            let expected = [
                ("{}", None, None),
                (r#"{"extras":null}"#, Some("null"), None),
                (r#"{"extras":7,"extensions":{}}"#, Some("7"), Some("{}")),
                (
                    r#"{"extras":"包子🦀","extensions":null}"#,
                    Some(r#""包子🦀""#),
                    Some("null"),
                ),
                (r#"{"extensions":false}"#, None, Some("false")),
                ("null", None, None),
                ("7", None, None),
                ("true", None, None),
                (r#""raw""#, None, None),
                (
                    r#"[{"extras":false,"extensions":{"KHR_materials_unlit":{}}}]"#,
                    None,
                    None,
                ),
            ];
            for (index, (value, extras, extensions)) in expected.into_iter().enumerate() {
                let owner = id(SourceEntityKind::Material, None, index);
                let payloads = map.payloads_for(owner);
                assert_eq!(
                    payloads.len(),
                    2 + usize::from(extras.is_some()) + usize::from(extensions.is_some())
                );
                let unlit = payloads
                    .iter()
                    .find(|payload| {
                        payload.kind
                            == SourcePayloadKind::Extension(SourceExtensionKind::KhrMaterialsUnlit)
                    })
                    .unwrap();
                assert_eq!(unlit.site, SourcePayloadSite::Entity);
                assert_raw(scope, unlit.key_range, r#""KHR_materials_unlit""#);
                assert_raw(
                    scope,
                    unlit.member_range,
                    &format!(r#""KHR_materials_unlit" : {value}"#),
                );
                assert_raw(scope, unlit.value_range, value);
                for (kind, value) in [
                    (SourcePayloadKind::Extras, extras),
                    (SourcePayloadKind::Extensions, extensions),
                ] {
                    if let Some(value) = value {
                        let payload = payloads
                            .iter()
                            .find(|payload| {
                                payload.site == SourcePayloadSite::MaterialUnlit
                                    && payload.kind == kind
                            })
                            .unwrap();
                        assert_raw(scope, payload.value_range, value);
                    }
                }
            }
        }
        inspect_admission(json.as_bytes(), inspect)?;
        inspect_admission(&glb(json.as_bytes()), inspect)
    }

    #[test]
    fn material_unlit_nested_extensions_keep_sites_and_texture_transform_ranges() -> TestResult {
        let json = br#"{"asset":{"version":"2.0"},
            "materials":[{
                "extensions":{"KHR_materials_unlit":{
                    "extras":{"nodes":[{}]},
                    "extensions":{
                        "VENDOR_nested":{"extras":0},
                        "KHR_texture_transform":{"extras":1},
                        "KHR_materials_unlit":{"extras":2}
                    }
                }},
                "pbrMetallicRoughness":{"baseColorTexture":{"index":0,"extensions":{
                    "KHR_texture_transform":{"texCoord":1,"offset":[1,2],"rotation":0.5,"scale":[2,2],"extras":null,"extensions":{"VENDOR_transform":0}}
                }}}
            }]
        }"#;
        inspect_admission(json, |scope, map, _declarations| {
            let payloads = map.payloads_for(id(SourceEntityKind::Material, None, 0));
            assert_eq!(payloads.len(), 12);
            assert_eq!(
                payloads
                    .iter()
                    .filter(|payload| payload.site == SourcePayloadSite::MaterialUnlit)
                    .count(),
                5
            );
            for (extension, key, value) in [
                (
                    SourceExtensionKind::Other,
                    "VENDOR_nested",
                    r#"{"extras":0}"#,
                ),
                (
                    SourceExtensionKind::KhrTextureTransform,
                    "KHR_texture_transform",
                    r#"{"extras":1}"#,
                ),
                (
                    SourceExtensionKind::KhrMaterialsUnlit,
                    "KHR_materials_unlit",
                    r#"{"extras":2}"#,
                ),
            ] {
                let payload = payloads
                    .iter()
                    .find(|payload| {
                        payload.site == SourcePayloadSite::MaterialUnlit
                            && payload.kind == SourcePayloadKind::Extension(extension)
                    })
                    .unwrap();
                assert_raw(scope, payload.key_range, &format!(r#""{key}""#));
                assert_raw(scope, payload.value_range, value);
            }
            let transform = payloads
                .iter()
                .find(|payload| {
                    payload.site == SourcePayloadSite::BaseColorTexture
                        && payload.kind
                            == SourcePayloadKind::Extension(
                                SourceExtensionKind::KhrTextureTransform,
                            )
                })
                .unwrap();
            let value = r#"{"texCoord":1,"offset":[1,2],"rotation":0.5,"scale":[2,2],"extras":null,"extensions":{"VENDOR_transform":0}}"#;
            assert_raw(scope, transform.key_range, r#""KHR_texture_transform""#);
            assert_raw(scope, transform.value_range, value);
            assert_raw(
                scope,
                transform.member_range,
                &format!(r#""KHR_texture_transform":{value}"#),
            );
            for (site, kind, value) in [
                (
                    SourcePayloadSite::MaterialUnlit,
                    SourcePayloadKind::Extras,
                    r#"{"nodes":[{}]}"#,
                ),
                (
                    SourcePayloadSite::BaseColorTextureTransform,
                    SourcePayloadKind::Extras,
                    "null",
                ),
                (
                    SourcePayloadSite::BaseColorTextureTransform,
                    SourcePayloadKind::Extensions,
                    r#"{"VENDOR_transform":0}"#,
                ),
                (
                    SourcePayloadSite::BaseColorTextureTransform,
                    SourcePayloadKind::Extension(SourceExtensionKind::Other),
                    "0",
                ),
            ] {
                let payload = payloads
                    .iter()
                    .find(|payload| payload.site == site && payload.kind == kind)
                    .unwrap();
                assert_raw(scope, payload.value_range, value);
            }
            assert!(
                payloads
                    .iter()
                    .all(|payload| payload.kind != SourcePayloadKind::ExtensionProperty)
            );
        })
    }

    #[test]
    fn escaped_material_unlit_keys_preserve_raw_member_ranges() -> TestResult {
        let json = r#"{"asset":{"version":"2.0"},
            "ma\u0074erials":[{
                "e\u0078tensions":{
                    "KHR_materials_un\u006cit" : {
                        "e\u0078tras":"包子🦀",
                        "e\u0078tensions":{},
                        "un\u006bnown" : [null, {"extras":0}]
                    }
                }
            }]
        }"#;
        fn inspect(
            scope: &mut ParseContext<'_, '_>,
            map: &SourcePayloads<'_>,
            _declarations: &Declarations<'_>,
        ) {
            let payloads = map.payloads_for(id(SourceEntityKind::Material, None, 0));
            assert_eq!(payloads.len(), 5);
            for (site, kind, key, member, value) in [
                (
                    SourcePayloadSite::MaterialUnlit,
                    SourcePayloadKind::Extras,
                    r#""e\u0078tras""#,
                    r#""e\u0078tras":"包子🦀""#,
                    r#""包子🦀""#,
                ),
                (
                    SourcePayloadSite::MaterialUnlit,
                    SourcePayloadKind::Extensions,
                    r#""e\u0078tensions""#,
                    r#""e\u0078tensions":{}"#,
                    "{}",
                ),
                (
                    SourcePayloadSite::MaterialUnlit,
                    SourcePayloadKind::ExtensionProperty,
                    r#""un\u006bnown""#,
                    r#""un\u006bnown" : [null, {"extras":0}]"#,
                    r#"[null, {"extras":0}]"#,
                ),
            ] {
                let payload = payloads
                    .iter()
                    .find(|payload| payload.site == site && payload.kind == kind)
                    .unwrap();
                assert_raw(scope, payload.key_range, key);
                assert_raw(scope, payload.member_range, member);
                assert_raw(scope, payload.value_range, value);
            }
            let unlit = payloads
                .iter()
                .find(|payload| {
                    payload.kind
                        == SourcePayloadKind::Extension(SourceExtensionKind::KhrMaterialsUnlit)
                })
                .unwrap();
            assert_eq!(unlit.site, SourcePayloadSite::Entity);
            assert_raw(scope, unlit.key_range, r#""KHR_materials_un\u006cit""#);
            let value = r#"{
                        "e\u0078tras":"包子🦀",
                        "e\u0078tensions":{},
                        "un\u006bnown" : [null, {"extras":0}]
                    }"#;
            assert_raw(scope, unlit.value_range, value);
            assert_raw(
                scope,
                unlit.member_range,
                &format!(r#""KHR_materials_un\u006cit" : {value}"#),
            );
        }
        inspect_admission(json.as_bytes(), inspect)?;
        inspect_admission(&glb(json.as_bytes()), inspect)
    }

    #[test]
    fn material_unlit_unknown_direct_properties_remain_observable_and_opaque() -> TestResult {
        let json = br#"{"asset":{"version":"2.0"},
            "materials":[{"extensions":{"KHR_materials_unlit":{
                "nodes":[{}],
                "normalTexture":{"extras":1,"extensions":{"KHR_materials_unlit":{}}},
                "KHR_materials_unlit":{},
                "nullable":null,
                "enabled":true,
                "number":7,
                "label":"raw"
            }}}]
        }"#;
        inspect_admission(json, |scope, map, _declarations| {
            let payloads = map.payloads_for(id(SourceEntityKind::Material, None, 0));
            let expected = [
                ("nodes", "[{}]"),
                (
                    "normalTexture",
                    r#"{"extras":1,"extensions":{"KHR_materials_unlit":{}}}"#,
                ),
                ("KHR_materials_unlit", "{}"),
                ("nullable", "null"),
                ("enabled", "true"),
                ("number", "7"),
                ("label", r#""raw""#),
            ];
            assert_eq!(payloads.len(), expected.len() + 2);
            let properties = payloads
                .iter()
                .filter(|payload| payload.site == SourcePayloadSite::MaterialUnlit);
            assert_eq!(properties.clone().count(), expected.len());
            for (payload, (key, value)) in properties.zip(expected) {
                assert_eq!(payload.kind, SourcePayloadKind::ExtensionProperty);
                assert_raw(scope, payload.key_range, &format!(r#""{key}""#));
                assert_raw(scope, payload.member_range, &format!(r#""{key}":{value}"#));
                assert_raw(scope, payload.value_range, value);
            }
        })
    }

    #[test]
    fn material_unlit_wrong_owners_and_sites_keep_raw_payloads() -> TestResult {
        let json = br#"{
            "extensions":{"KHR_materials_unlit":{"extras":0}},
            "asset":{"version":"2.0","extensions":{"KHR_materials_unlit":{"extras":1}}},
            "nodes":[{"extensions":{"KHR_materials_unlit":{"extras":2}}}],
            "textures":[{"source":0,"extensions":{"KHR_materials_unlit":{"extras":3}}}],
            "materials":[{
                "pbrMetallicRoughness":{
                    "extensions":{"KHR_materials_unlit":{"extras":4}},
                    "baseColorTexture":{"index":0,"extensions":{
                        "KHR_materials_unlit":{"extras":5},
                        "KHR_texture_transform":{"extensions":{"KHR_materials_unlit":{"extras":6}}}
                    }}
                },
                "normalTexture":{"index":0,"extensions":{"KHR_materials_unlit":{"extras":7}}},
                "extensions":{"KHR_materials_unlit":{"extensions":{"KHR_materials_unlit":{"extras":8}}}}
            }]
        }"#;
        inspect_admission(json, |scope, map, _declarations| {
            let document = id(SourceEntityKind::Document, None, 0);
            let material = id(SourceEntityKind::Material, None, 0);
            for (owner, site, marker) in [
                (document, SourcePayloadSite::Entity, 0),
                (document, SourcePayloadSite::Asset, 1),
                (
                    id(SourceEntityKind::Node, None, 0),
                    SourcePayloadSite::Entity,
                    2,
                ),
                (
                    id(SourceEntityKind::Texture, None, 0),
                    SourcePayloadSite::Entity,
                    3,
                ),
                (material, SourcePayloadSite::MaterialPbrMetallicRoughness, 4),
                (material, SourcePayloadSite::BaseColorTexture, 5),
                (material, SourcePayloadSite::BaseColorTextureTransform, 6),
                (material, SourcePayloadSite::NormalTexture, 7),
                (material, SourcePayloadSite::MaterialUnlit, 8),
            ] {
                let payload = map
                    .payloads_for(owner)
                    .iter()
                    .find(|payload| {
                        payload.site == site
                            && payload.kind
                                == SourcePayloadKind::Extension(
                                    SourceExtensionKind::KhrMaterialsUnlit,
                                )
                    })
                    .unwrap();
                assert_raw(scope, payload.key_range, r#""KHR_materials_unlit""#);
                let value = format!(r#"{{"extras":{marker}}}"#);
                assert_raw(scope, payload.value_range, &value);
                assert_raw(
                    scope,
                    payload.member_range,
                    &format!(r#""KHR_materials_unlit":{value}"#),
                );
            }
            assert_eq!(
                map.payloads()
                    .iter()
                    .filter(|payload| {
                        payload.kind
                            == SourcePayloadKind::Extension(SourceExtensionKind::KhrMaterialsUnlit)
                    })
                    .count(),
                10
            );
            assert!(map.payloads().iter().all(|payload| {
                !matches!(
                    payload.kind,
                    SourcePayloadKind::Extras | SourcePayloadKind::ExtensionProperty
                )
            }));
        })
    }

    #[test]
    fn unlit_keys_inside_extras_do_not_create_semantic_objects() -> TestResult {
        let json = br#"{"asset":{"version":"2.0"},
            "extras":{"materials":[{"extensions":{"KHR_materials_unlit":{}}}]},
            "materials":[{
                "extras":{"extensions":{"KHR_materials_unlit":{"extras":null}}},
                "extensions":{"KHR_materials_unlit":{
                    "extras":{"nodes":[{}],"materials":[{}],"extensions":{"KHR_materials_unlit":{}},"KHR_materials_unlit":{"extras":null}}
                }}
            }]
        }"#;
        inspect_admission(json, |scope, map, _declarations| {
            assert_eq!(map.payloads().len(), 5);
            let payloads = map.payloads_for(id(SourceEntityKind::Material, None, 0));
            assert_eq!(payloads.len(), 4);
            let extras = payloads
                .iter()
                .find(|payload| payload.site == SourcePayloadSite::MaterialUnlit)
                .unwrap();
            assert_eq!(extras.kind, SourcePayloadKind::Extras);
            assert_raw(
                scope,
                extras.value_range,
                r#"{"nodes":[{}],"materials":[{}],"extensions":{"KHR_materials_unlit":{}},"KHR_materials_unlit":{"extras":null}}"#,
            );
        })
    }

    #[test]
    fn clearcoat_sheen_nested_sites_keep_exact_ranges_and_material_ordinals() -> TestResult {
        let json = br#"{"asset":{"version":"2.0"},
            "materials":[{},{
                "extras":{"parent":true},
                "exte\u006esions":{
                    "KHR_materials_clearc\u006fat" : {
                        "clearcoatFac\u0074or":0,"clearcoatRoughnessFactor":0.25,
                        "extr\u0061s" : {"material":"\u0063","nodes":[{}],"extensions":{"KHR_materials_sheen":{"sheenColorTexture":{"extras":1}}}},
                        "clearcoatText\u0075re":{"index":0,"texCo\u006frd":1,"extr\u0061s" : [0],"extensions":{
                            "KHR_texture_tran\u0073form" : {"texCoord":1,"offset":[1,2],"rotation":0.5,"scale":[2,3],"extr\u0061s" : { "t" : 0 }}
                        }},
                        "clearcoatRoughnessText\u0075re":{"index":1,"extr\u0061s" : {"slot":1},"extensions":{
                            "KHR_texture_tran\u0073form" : {"extr\u0061s" : [1, 2]}
                        }},
                        "clearcoatNormalText\u0075re":{"index":2,"scale":-2,"extr\u0061s" : false,"extensions":{
                            "KHR_texture_tran\u0073form" : {"extr\u0061s" : null}
                        }}
                    },
                    "KHR_materials_sh\u0065en" : {
                        "sheenColorFac\u0074or":[0,0.5,1],"sheenRoughnessFactor":0.75,
                        "extr\u0061s" : null,
                        "sheenColorText\u0075re":{"index":3,"extr\u0061s" : "sheen","extensions":{
                            "KHR_texture_tran\u0073form" : {"extr\u0061s" : true}
                        }},
                        "sheenRoughnessText\u0075re":{"index":4,"extr\u0061s" : 7,"extensions":{
                            "KHR_texture_tran\u0073form" : {"extr\u0061s" : "tail"}
                        }}
                    }
                }
            }]
        }"#;
        fn inspect(
            scope: &mut ParseContext<'_, '_>,
            map: &SourcePayloads<'_>,
            _declarations: &Declarations<'_>,
        ) {
            use SourcePayloadSite as Site;
            let owner = id(SourceEntityKind::Material, None, 1);
            let payloads = map.payloads_for(owner);
            assert_eq!(payloads.len(), 26);
            assert_eq!(map.payloads().len(), payloads.len());
            assert!(payloads.iter().all(|payload| {
                payload.owner == owner && payload.kind != SourcePayloadKind::ExtensionProperty
            }));
            for (kind, raw_key) in [
                (
                    SourceExtensionKind::KhrMaterialsClearcoat,
                    r#""KHR_materials_clearc\u006fat""#,
                ),
                (
                    SourceExtensionKind::KhrMaterialsSheen,
                    r#""KHR_materials_sh\u0065en""#,
                ),
            ] {
                let payload = payloads
                    .iter()
                    .find(|payload| payload.kind == SourcePayloadKind::Extension(kind))
                    .unwrap();
                assert_eq!(payload.site, Site::Entity);
                assert_raw(scope, payload.key_range, raw_key);
                assert_eq!(
                    payload.value_range.byte_offset,
                    payload.member_range.byte_offset + raw_key.len() as u64 + 3,
                );
            }
            for (site, value) in [
                (
                    Site::MaterialClearcoat,
                    r#"{"material":"\u0063","nodes":[{}],"extensions":{"KHR_materials_sheen":{"sheenColorTexture":{"extras":1}}}}"#,
                ),
                (Site::MaterialSheen, "null"),
                (Site::ClearcoatTexture, "[0]"),
                (Site::ClearcoatRoughnessTexture, r#"{"slot":1}"#),
                (Site::ClearcoatNormalTexture, "false"),
                (Site::SheenColorTexture, r#""sheen""#),
                (Site::SheenRoughnessTexture, "7"),
                (Site::ClearcoatTextureTransform, "{ \"t\" : 0 }"),
                (Site::ClearcoatRoughnessTextureTransform, "[1, 2]"),
                (Site::ClearcoatNormalTextureTransform, "null"),
                (Site::SheenColorTextureTransform, "true"),
                (Site::SheenRoughnessTextureTransform, r#""tail""#),
            ] {
                let payload = payloads
                    .iter()
                    .find(|payload| {
                        payload.site == site && payload.kind == SourcePayloadKind::Extras
                    })
                    .unwrap();
                assert_raw(scope, payload.key_range, r#""extr\u0061s""#);
                assert_raw(
                    scope,
                    payload.member_range,
                    &format!(r#""extr\u0061s" : {value}"#),
                );
                assert_raw(scope, payload.value_range, value);
            }
            for (site, value) in [
                (
                    Site::ClearcoatTexture,
                    r#"{"texCoord":1,"offset":[1,2],"rotation":0.5,"scale":[2,3],"extr\u0061s" : { "t" : 0 }}"#,
                ),
                (
                    Site::ClearcoatRoughnessTexture,
                    r#"{"extr\u0061s" : [1, 2]}"#,
                ),
                (Site::ClearcoatNormalTexture, r#"{"extr\u0061s" : null}"#),
                (Site::SheenColorTexture, r#"{"extr\u0061s" : true}"#),
                (Site::SheenRoughnessTexture, r#"{"extr\u0061s" : "tail"}"#),
            ] {
                let payload = payloads
                    .iter()
                    .find(|payload| {
                        payload.site == site
                            && payload.kind
                                == SourcePayloadKind::Extension(
                                    SourceExtensionKind::KhrTextureTransform,
                                )
                    })
                    .unwrap();
                assert_raw(scope, payload.key_range, r#""KHR_texture_tran\u0073form""#);
                assert_raw(
                    scope,
                    payload.member_range,
                    &format!(r#""KHR_texture_tran\u0073form" : {value}"#),
                );
                assert_raw(scope, payload.value_range, value);
            }
        }
        inspect_admission(json, inspect)?;
        inspect_admission(&glb(json), inspect)
    }

    #[test]
    fn clearcoat_sheen_payload_shapes_keep_null_and_scalar_ranges() -> TestResult {
        let json = br#"{"asset":{"version":"2.0"},"materials":[
            {"extensions":{"KHR_materials_clearcoat" : {}}},
            {"extensions":{"KHR_materials_clearcoat" : null}},
            {"extensions":{"KHR_materials_clearcoat" : 7}},
            {"extensions":{"KHR_materials_clearcoat" : false}},
            {"extensions":{"KHR_materials_clearcoat" : "raw"}},
            {"extensions":{"KHR_materials_clearcoat" : [{"extras":1,"clearcoatTexture":{"extras":2}}]}},
            {"extensions":{"KHR_materials_sheen" : {}}},
            {"extensions":{"KHR_materials_sheen" : null}},
            {"extensions":{"KHR_materials_sheen" : 7}},
            {"extensions":{"KHR_materials_sheen" : false}},
            {"extensions":{"KHR_materials_sheen" : "raw"}},
            {"extensions":{"KHR_materials_sheen" : [{"extras":1,"sheenColorTexture":{"extras":2}}]}},
            {"extensions":{
                "KHR_materials_clearcoat":{
                    "clearcoatTexture":{"extensions":{"KHR_texture_transform":null}},
                    "clearcoatRoughnessTexture":{"extensions":{"KHR_texture_transform":false}},
                    "clearcoatNormalTexture":{"extensions":{"KHR_texture_transform":7}}
                },
                "KHR_materials_sheen":{
                    "sheenColorTexture":{"extensions":{"KHR_texture_transform":"raw"}},
                    "sheenRoughnessTexture":{"extensions":{"KHR_texture_transform":[{"extras":1}]}}
                }
            }}
        ]}"#;
        fn inspect(
            scope: &mut ParseContext<'_, '_>,
            map: &SourcePayloads<'_>,
            _declarations: &Declarations<'_>,
        ) {
            assert_eq!(map.payloads().len(), 37);
            for (start, kind, name, array) in [
                (
                    0,
                    SourceExtensionKind::KhrMaterialsClearcoat,
                    "KHR_materials_clearcoat",
                    r#"[{"extras":1,"clearcoatTexture":{"extras":2}}]"#,
                ),
                (
                    6,
                    SourceExtensionKind::KhrMaterialsSheen,
                    "KHR_materials_sheen",
                    r#"[{"extras":1,"sheenColorTexture":{"extras":2}}]"#,
                ),
            ] {
                for (index, value) in ["{}", "null", "7", "false", r#""raw""#, array]
                    .into_iter()
                    .enumerate()
                {
                    let owner = id(SourceEntityKind::Material, None, start + index);
                    let payloads = map.payloads_for(owner);
                    assert_eq!(payloads.len(), 2);
                    let payload = payloads
                        .iter()
                        .find(|payload| payload.kind == SourcePayloadKind::Extension(kind))
                        .unwrap();
                    assert_eq!(payload.site, SourcePayloadSite::Entity);
                    assert_raw(scope, payload.key_range, &format!(r#""{name}""#));
                    assert_raw(
                        scope,
                        payload.member_range,
                        &format!(r#""{name}" : {value}"#),
                    );
                    assert_raw(scope, payload.value_range, value);
                }
            }
            let payloads = map.payloads_for(id(SourceEntityKind::Material, None, 12));
            for (site, value) in [
                (SourcePayloadSite::ClearcoatTexture, "null"),
                (SourcePayloadSite::ClearcoatRoughnessTexture, "false"),
                (SourcePayloadSite::ClearcoatNormalTexture, "7"),
                (SourcePayloadSite::SheenColorTexture, r#""raw""#),
                (
                    SourcePayloadSite::SheenRoughnessTexture,
                    r#"[{"extras":1}]"#,
                ),
            ] {
                let payload = payloads
                    .iter()
                    .find(|payload| {
                        payload.site == site
                            && payload.kind
                                == SourcePayloadKind::Extension(
                                    SourceExtensionKind::KhrTextureTransform,
                                )
                    })
                    .unwrap();
                assert_raw(scope, payload.key_range, r#""KHR_texture_transform""#);
                assert_raw(
                    scope,
                    payload.member_range,
                    &format!(r#""KHR_texture_transform":{value}"#),
                );
                assert_raw(scope, payload.value_range, value);
            }
            assert!(map.payloads().iter().all(|payload| {
                payload.kind != SourcePayloadKind::Extras
                    && payload.kind != SourcePayloadKind::ExtensionProperty
            }));
        }
        inspect_admission(json, inspect)?;
        inspect_admission(&glb(json), inspect)
    }

    #[test]
    fn clearcoat_sheen_unknown_direct_properties_keep_opaque_value_ranges() -> TestResult {
        let json = br#"{"asset":{"version":"2.0"},"materials":[{"extensions":{
            "KHR_materials_clearcoat":{
                "clearcoatFactor":0.5,"clearcoatRoughnessFactor":0.25,
                "sheenColorFactor" : [0,1,0],
                "clearcoatRoughnessTextureExtended" : {"extras":0,"materials":[{}]},
                "clearcoatTexture":{"index":0,"scale" : -1,"extensions":{"KHR_texture_transform":{"index" : 7}}},
                "clearcoatRoughnessTexture":{"index":1,"unexpected" : [{"extras":1}],"extensions":{"KHR_texture_transform":{"unexpected" : null}}},
                "clearcoatNormalTexture":{"index":2,"scale":-2,"strength" : false,"extensions":{"KHR_texture_transform":{"unexpected" : {"nodes":[{}],"extras":2}}}}
            },
            "KHR_materials_sheen":{
                "sheenColorFactor":[0,0.5,1],"sheenRoughnessFactor":0,
                "clearcoatFactor" : null,
                "sheenColorTexture":{"index":3,"unexpected" : "raw","extensions":{"KHR_texture_transform":{"unexpected" : [true,false]}}},
                "sheenRoughnessTexture":{"index":4,"unexpected" : 8,"extensions":{"KHR_texture_transform":{"unexpected" : true}}}
            }
        }}]}"#;
        fn inspect(
            scope: &mut ParseContext<'_, '_>,
            map: &SourcePayloads<'_>,
            _declarations: &Declarations<'_>,
        ) {
            use SourcePayloadSite as Site;
            let payloads = map.payloads_for(id(SourceEntityKind::Material, None, 0));
            let properties = payloads
                .iter()
                .filter(|payload| payload.kind == SourcePayloadKind::ExtensionProperty);
            let expected = [
                (Site::MaterialClearcoat, "sheenColorFactor", "[0,1,0]"),
                (
                    Site::MaterialClearcoat,
                    "clearcoatRoughnessTextureExtended",
                    r#"{"extras":0,"materials":[{}]}"#,
                ),
                (Site::MaterialSheen, "clearcoatFactor", "null"),
                (Site::ClearcoatTexture, "scale", "-1"),
                (
                    Site::ClearcoatRoughnessTexture,
                    "unexpected",
                    r#"[{"extras":1}]"#,
                ),
                (Site::ClearcoatNormalTexture, "strength", "false"),
                (Site::SheenColorTexture, "unexpected", r#""raw""#),
                (Site::SheenRoughnessTexture, "unexpected", "8"),
                (Site::ClearcoatTextureTransform, "index", "7"),
                (
                    Site::ClearcoatRoughnessTextureTransform,
                    "unexpected",
                    "null",
                ),
                (
                    Site::ClearcoatNormalTextureTransform,
                    "unexpected",
                    r#"{"nodes":[{}],"extras":2}"#,
                ),
                (
                    Site::SheenColorTextureTransform,
                    "unexpected",
                    "[true,false]",
                ),
                (Site::SheenRoughnessTextureTransform, "unexpected", "true"),
            ];
            assert_eq!(properties.clone().count(), expected.len());
            for (payload, (site, key, value)) in properties.zip(expected) {
                assert_eq!(payload.site, site);
                assert_raw(scope, payload.key_range, &format!(r#""{key}""#));
                assert_raw(
                    scope,
                    payload.member_range,
                    &format!(r#""{key}" : {value}"#),
                );
                assert_raw(scope, payload.value_range, value);
            }
            assert!(
                payloads
                    .iter()
                    .all(|payload| payload.kind != SourcePayloadKind::Extras)
            );
        }
        inspect_admission(json, inspect)?;
        inspect_admission(&glb(json), inspect)
    }

    #[test]
    fn clearcoat_sheen_wrong_sites_keep_raw_payloads_without_child_sites() -> TestResult {
        let json = br#"{
            "extensions":{"KHR_materials_clearc\u006fat":{"extras":0}},
            "asset":{"version":"2.0","extensions":{"KHR_materials_sheen":{"extras":1}}},
            "nodes":[{"extensions":{"KHR_materials_clearcoat":{"extras":2}}}],
            "textures":[{"source":0,"extensions":{"KHR_materials_sheen":{"extras":3}}}],
            "materials":[{
                "pbrMetallicRoughness":{"extensions":{"KHR_materials_clearcoat":{"extras":4}}},
                "normalTexture":{"index":0,"extensions":{"KHR_materials_sheen":{"extras":5}}},
                "extensions":{
                    "KHR_materials_clearcoat":{
                        "clearcoatTexture":{"extensions":{
                            "KHR_materials_sheen":{"extras":6},
                            "KHR_texture_transform":{"extensions":{"KHR_materials_clearcoat":{"extras":7}},"extras":8}
                        }},
                        "extensions":{
                            "KHR_materials_clearcoat":{"extras":9},
                            "KHR_texture_transform":{"extras":10}
                        }
                    },
                    "KHR_materials_sheen":{"extensions":{"KHR_materials_sheen":{"extras":11}}}
                }
            }]
        }"#;
        fn inspect(
            scope: &mut ParseContext<'_, '_>,
            map: &SourcePayloads<'_>,
            _declarations: &Declarations<'_>,
        ) {
            use SourceExtensionKind as Extension;
            use SourcePayloadSite as Site;
            let document = id(SourceEntityKind::Document, None, 0);
            let material = id(SourceEntityKind::Material, None, 0);
            for (owner, site, kind, name, marker) in [
                (
                    document,
                    Site::Entity,
                    Extension::KhrMaterialsClearcoat,
                    r#"KHR_materials_clearc\u006fat"#,
                    0,
                ),
                (
                    document,
                    Site::Asset,
                    Extension::KhrMaterialsSheen,
                    "KHR_materials_sheen",
                    1,
                ),
                (
                    id(SourceEntityKind::Node, None, 0),
                    Site::Entity,
                    Extension::KhrMaterialsClearcoat,
                    "KHR_materials_clearcoat",
                    2,
                ),
                (
                    id(SourceEntityKind::Texture, None, 0),
                    Site::Entity,
                    Extension::KhrMaterialsSheen,
                    "KHR_materials_sheen",
                    3,
                ),
                (
                    material,
                    Site::MaterialPbrMetallicRoughness,
                    Extension::KhrMaterialsClearcoat,
                    "KHR_materials_clearcoat",
                    4,
                ),
                (
                    material,
                    Site::NormalTexture,
                    Extension::KhrMaterialsSheen,
                    "KHR_materials_sheen",
                    5,
                ),
                (
                    material,
                    Site::ClearcoatTexture,
                    Extension::KhrMaterialsSheen,
                    "KHR_materials_sheen",
                    6,
                ),
                (
                    material,
                    Site::ClearcoatTextureTransform,
                    Extension::KhrMaterialsClearcoat,
                    "KHR_materials_clearcoat",
                    7,
                ),
                (
                    material,
                    Site::MaterialClearcoat,
                    Extension::KhrMaterialsClearcoat,
                    "KHR_materials_clearcoat",
                    9,
                ),
                (
                    material,
                    Site::MaterialClearcoat,
                    Extension::KhrTextureTransform,
                    "KHR_texture_transform",
                    10,
                ),
                (
                    material,
                    Site::MaterialSheen,
                    Extension::KhrMaterialsSheen,
                    "KHR_materials_sheen",
                    11,
                ),
            ] {
                let payload = map
                    .payloads_for(owner)
                    .iter()
                    .find(|payload| {
                        payload.site == site && payload.kind == SourcePayloadKind::Extension(kind)
                    })
                    .unwrap();
                let value = format!(r#"{{"extras":{marker}}}"#);
                assert_raw(scope, payload.key_range, &format!(r#""{name}""#));
                assert_raw(scope, payload.member_range, &format!(r#""{name}":{value}"#));
                assert_raw(scope, payload.value_range, &value);
            }
            assert_eq!(
                map.payloads()
                    .iter()
                    .filter(|payload| matches!(payload.kind, SourcePayloadKind::Extension(_)))
                    .count(),
                14,
            );
            let extras = map
                .payloads()
                .iter()
                .filter(|payload| payload.kind == SourcePayloadKind::Extras)
                .collect::<Vec<_>>();
            assert_eq!(extras.len(), 1);
            assert_eq!(extras[0].owner, material);
            assert_eq!(extras[0].site, Site::ClearcoatTextureTransform);
            assert_raw(scope, extras[0].value_range, "8");
        }
        inspect_admission(json, inspect)?;
        inspect_admission(&glb(json), inspect)
    }

    #[test]
    fn fixed_field_members_require_exact_decoded_spelling_and_token_bounds() {
        for (raw, member) in [
            (r#"vers\u0069on"#, SourceMember::Version),
            (r#"byteOffse\u0074"#, SourceMember::ByteOffset),
            (r#"attrib\u0075tes"#, SourceMember::Attributes),
            (
                r#"inverseBindMatr\u0069ces"#,
                SourceMember::InverseBindMatrices,
            ),
            (r#"aspectRat\u0069o"#, SourceMember::AspectRatio),
            (r#"interpolat\u0069on"#, SourceMember::Interpolation),
            (r#"doubleS\u0069ded"#, SourceMember::DoubleSided),
            (r#"str\u0065ngth"#, SourceMember::Strength),
        ] {
            let literal = member.as_str();
            assert_eq!(
                source_member(literal.as_bytes(), 0, literal.len()),
                Some(member)
            );
            let adjacent = format!("!{raw}suffix");
            assert_eq!(
                source_member(adjacent.as_bytes(), 1, 1 + raw.len()),
                Some(member),
            );
            assert_eq!(source_member(adjacent.as_bytes(), 1, adjacent.len()), None);
        }
        for raw in [
            "",
            "foo",
            "bar",
            "Version",
            "byteoffset",
            "attributesExtra",
            r#"byteOffset\u0058"#,
            r#"byteOffset\u0000"#,
            r#"byteOffset\u00e9"#,
            "byteOffseté",
            r#"byteOffset\uD834\uDD1E"#,
        ] {
            assert_eq!(source_member(raw.as_bytes(), 0, raw.len()), None, "{raw}");
        }
        let overlong = format!("byteOffset{}", "x".repeat(64));
        assert_eq!(source_member(overlong.as_bytes(), 0, overlong.len()), None);
    }

    #[test]
    fn clearcoat_sheen_recognition_respects_decoded_key_and_token_bounds() {
        for (raw, member) in [
            (
                r#"KHR_materials_clearc\u006fat"#,
                SourceMember::KhrMaterialsClearcoat,
            ),
            (
                r#"KHR_materials_sh\u0065en"#,
                SourceMember::KhrMaterialsSheen,
            ),
            (r#"clearcoatFac\u0074or"#, SourceMember::ClearcoatFactor),
            (
                r#"clearcoatRoughnessFac\u0074or"#,
                SourceMember::ClearcoatRoughnessFactor,
            ),
            (r#"clearcoatText\u0075re"#, SourceMember::ClearcoatTexture),
            (
                r#"clearcoatRoughnessText\u0075re"#,
                SourceMember::ClearcoatRoughnessTexture,
            ),
            (
                r#"clearcoatNormalText\u0075re"#,
                SourceMember::ClearcoatNormalTexture,
            ),
            (r#"sheenColorFac\u0074or"#, SourceMember::SheenColorFactor),
            (
                r#"sheenRoughnessFac\u0074or"#,
                SourceMember::SheenRoughnessFactor,
            ),
            (r#"sheenColorText\u0075re"#, SourceMember::SheenColorTexture),
            (
                r#"sheenRoughnessText\u0075re"#,
                SourceMember::SheenRoughnessTexture,
            ),
        ] {
            let adjacent = format!("!{raw}suffix");
            assert_eq!(
                source_member(adjacent.as_bytes(), 1, 1 + raw.len()),
                Some(member),
            );
            assert_eq!(source_member(adjacent.as_bytes(), 1, adjacent.len()), None);
        }
        for raw in [
            "KHR_materials_clearcoatExtra",
            "KHR_materials_sheenExtra",
            "clearcoatRoughnessTextureExtended",
            r#"clearcoatTexture\u0058"#,
            r#"sheenColorTexture\u00e9"#,
            "clearcoat",
            "sheen",
        ] {
            assert_eq!(source_member(raw.as_bytes(), 0, raw.len()), None);
        }
    }

    #[test]
    fn empty_tables_construct_only_typed_declarations() -> TestResult {
        inspect_admission(
            br#"{"asset":{"version":"2.0"},"scenes":[],"nodes":[],"meshes":[],"animations":[]}"#,
            |_, payloads, declarations| {
                assert!(declarations.tables.scenes.is_empty());
                assert!(declarations.tables.nodes.is_empty());
                assert!(declarations.tables.meshes.is_empty());
                assert!(declarations.tables.animations.is_empty());
                assert!(payloads.payloads().is_empty());
            },
        )
    }

    #[test]
    fn punctual_lights_inventory_and_unknown_sites_use_only_their_schema_owners() -> TestResult {
        let json = br#"{"asset":{"version":"2.0"},
            "extensions":{
                "KHR_lights_punct\u0075al":{"li\u0067hts":[{
                    "type":"spot","unknown":[{"lights":[{}]}],
                    "sp\u006ft":{"innerConeAngle":0,"outerConeAngle":1,"unknown":false,"extras":null}
                }],"unknown":true,"extras":[]},
                "VENDOR_data":{"lights":[{}],"extensions":{"KHR_lights_punctual":{"lights":[{}]}}}
            },
            "nodes":[{"extensions":{"KHR_lights_punctual":{"light":0,"unknown":17,"extras":{}}}}],
            "materials":[{"extensions":{"KHR_lights_punctual":{"lights":[{}]}}}],
            "extras":{"extensions":{"KHR_lights_punctual":{"lights":[{}]}}}
        }"#;
        fn inspect(
            scope: &mut ParseContext<'_, '_>,
            map: &SourcePayloads<'_>,
            _declarations: &Declarations<'_>,
        ) {
            assert!(
                map.payloads()
                    .iter()
                    .filter(|payload| payload.owner.kind == SourceEntityKind::Light)
                    .all(|payload| payload.owner == id(SourceEntityKind::Light, None, 0))
            );
            for (owner, site, raw) in [
                (
                    id(SourceEntityKind::Document, None, 0),
                    SourcePayloadSite::DocumentPunctualLights,
                    "true",
                ),
                (
                    id(SourceEntityKind::Node, None, 0),
                    SourcePayloadSite::NodePunctualLight,
                    "17",
                ),
                (
                    id(SourceEntityKind::Light, None, 0),
                    SourcePayloadSite::Entity,
                    r#"[{"lights":[{}]}]"#,
                ),
                (
                    id(SourceEntityKind::Light, None, 0),
                    SourcePayloadSite::LightSpot,
                    "false",
                ),
            ] {
                let payload = map
                    .payloads_for(owner)
                    .iter()
                    .find(|payload| {
                        payload.site == site && payload.kind == SourcePayloadKind::ExtensionProperty
                    })
                    .unwrap();
                assert_raw(scope, payload.key_range, r#""unknown""#);
                assert_raw(scope, payload.value_range, raw);
            }
            for (owner, site, raw) in [
                (
                    id(SourceEntityKind::Document, None, 0),
                    SourcePayloadSite::DocumentPunctualLights,
                    "[]",
                ),
                (
                    id(SourceEntityKind::Node, None, 0),
                    SourcePayloadSite::NodePunctualLight,
                    "{}",
                ),
                (
                    id(SourceEntityKind::Light, None, 0),
                    SourcePayloadSite::LightSpot,
                    "null",
                ),
            ] {
                let payload = map
                    .payloads_for(owner)
                    .iter()
                    .find(|payload| {
                        payload.site == site && payload.kind == SourcePayloadKind::Extras
                    })
                    .unwrap();
                assert_raw(scope, payload.value_range, raw);
            }
        }
        inspect_admission(json, inspect)?;
        inspect_admission(&glb(json), inspect)
    }

    #[test]
    fn raw_range_construction_rejects_reversed_or_overflowing_offsets() {
        assert_eq!(
            SourceRange::from_json_offsets(20, 3, 9)
                .unwrap()
                .raw_range(),
            23..29
        );
        assert!(SourceRange::from_json_offsets(0, 9, 3).is_none());
        assert!(SourceRange::from_json_offsets(u64::MAX, 0, 1).is_none());
    }
}
