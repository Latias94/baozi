//! Typed declarations consume the reader's current event; no structural replay is retained.

use super::schema::*;
use crate::GltfFailure;
use crate::json_syntax::{DecodedScalars, Event, Key, Reader, SourceMember, Token, ValueKind};
use crate::source_map::{
    SourceEntityId, SourceEntityKind, SourceExtensionKind, SourcePayload, SourcePayloadKind,
    SourcePayloadSite, SourcePayloads, SourceRange,
};
use baozi_import::authoring::AlphaMode as MaterialAlphaMode;
use baozi_import::{ImportWorkClass, ParseContext, ParseFailure, ParseResult};

#[cfg(test)]
mod tests;

pub(super) enum DecodeError {
    Content(SemanticIssue),
    Abort(ParseFailure),
}

pub(super) type DecodeResult<T> = Result<T, DecodeError>;

impl DecodeError {
    pub(super) fn invalid(reason: &'static str) -> Self {
        Self::Content(SemanticIssue {
            reason,
            unsupported: None,
        })
    }

    fn unsupported(subject: &'static str, reason: &'static str) -> Self {
        Self::Content(SemanticIssue {
            reason,
            unsupported: Some(subject),
        })
    }

    pub(super) fn failure(self, ctx: &mut ParseContext<'_, '_>) -> ParseFailure {
        match self {
            Self::Content(issue) => issue.failure(ctx),
            Self::Abort(failure) => failure,
        }
    }
}

impl From<ParseFailure> for DecodeError {
    fn from(failure: ParseFailure) -> Self {
        Self::Abort(failure)
    }
}

#[derive(Clone, Copy)]
struct Scope {
    owner: SourceEntityId,
    site: SourcePayloadSite,
}

impl Scope {
    fn entity(kind: SourceEntityKind, parent_index: Option<usize>, source_index: usize) -> Self {
        Self {
            owner: SourceEntityId {
                kind,
                parent_index,
                source_index,
            },
            site: SourcePayloadSite::Entity,
        }
    }

    fn at(self, site: SourcePayloadSite) -> Self {
        Self { site, ..self }
    }

    fn strict(self) -> bool {
        use SourcePayloadSite::*;
        self.owner.kind == SourceEntityKind::Light
            || matches!(
                self.site,
                MaterialUnlit
                    | MaterialEmissiveStrength
                    | MaterialClearcoat
                    | MaterialSheen
                    | ClearcoatTexture
                    | ClearcoatRoughnessTexture
                    | ClearcoatNormalTexture
                    | SheenColorTexture
                    | SheenRoughnessTexture
                    | ClearcoatTextureTransform
                    | ClearcoatRoughnessTextureTransform
                    | ClearcoatNormalTextureTransform
                    | SheenColorTextureTransform
                    | SheenRoughnessTextureTransform
                    | DocumentPunctualLights
                    | NodePunctualLight
            )
    }
}

#[derive(Default)]
struct ExtensionValues {
    unlit: Option<Deferred<()>>,
    strength: Option<Deferred<f32>>,
    clearcoat: Option<Deferred<Clearcoat>>,
    sheen: Option<Deferred<Sheen>>,
    transform: Option<Deferred<extensions::texture::TextureTransform>>,
    light: Option<Deferred<Index>>,
    animation_pointer: bool,
}

pub(crate) struct Declarations<'scope> {
    pub(crate) tables: Tables<'scope>,
    pub(crate) source_range: SourceRange,
    pub(crate) payloads: SourcePayloads<'scope>,
}

pub(crate) fn read<'scope>(
    ctx: &mut ParseContext<'scope, '_>,
    bytes: &'scope [u8],
    raw_base: u64,
    is_glb: bool,
) -> ParseResult<Declarations<'scope>> {
    let reader = Reader::new(ctx, bytes, raw_base, is_glb)?;
    let mut decoder = Decoder {
        bytes,
        raw_base,
        reader,
        payloads: SourcePayloads::new(ctx),
        deferring: false,
        issue: None,
    };
    let parsed = (|| {
        let root = decoder.value(ctx)?;
        let tables = decoder.root(ctx, root)?;
        let source_range = decoder.range(root.start, decoder.reader.cursor(), ctx)?;
        if decoder.reader.next(ctx)?.is_some() {
            return Err(DecodeError::invalid(
                "glTF JSON has an unexpected event after its root",
            ));
        }
        Ok((tables, source_range))
    })();
    let (tables, source_range) = parsed.map_err(|error: DecodeError| error.failure(ctx))?;
    let Decoder {
        reader,
        mut payloads,
        ..
    } = decoder;
    drop(reader);
    payloads.finish(ctx)?;
    Ok(Declarations {
        tables,
        source_range,
        payloads,
    })
}

struct Decoder<'scope> {
    bytes: &'scope [u8],
    raw_base: u64,
    reader: Reader<'scope, 'scope>,
    payloads: SourcePayloads<'scope>,
    deferring: bool,
    issue: Option<SemanticIssue>,
}

impl<'scope> Decoder<'scope> {
    fn value(&mut self, ctx: &mut ParseContext<'scope, '_>) -> DecodeResult<Token> {
        match self.reader.next(ctx)? {
            Some(Event::Value(token)) => Ok(token),
            _ => Err(DecodeError::invalid("glTF schema expected a value")),
        }
    }

    fn kind(&self, token: Token, kind: ValueKind, reason: &'static str) -> DecodeResult<()> {
        if token.kind == kind {
            Ok(())
        } else {
            Err(DecodeError::invalid(reason))
        }
    }

    fn range(
        &self,
        start: usize,
        end: usize,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> DecodeResult<SourceRange> {
        SourceRange::from_json_offsets(self.raw_base, start, end)
            .ok_or_else(|| ctx.allocation_failure("gltf-source-byte-range").into())
    }

    fn required<T>(value: Option<T>, member: SourceMember) -> DecodeResult<T> {
        value.ok_or_else(|| DecodeError::invalid(member.as_str()))
    }

    /// Only opaque descendants use this loop. It consumes grammar events without storing them.
    fn skip(&mut self, ctx: &mut ParseContext<'scope, '_>, token: Token) -> DecodeResult<()> {
        if matches!(token.kind, ValueKind::Object | ValueKind::Array) {
            let base = self.reader.depth().saturating_sub(1);
            self.drain(ctx, base)?;
        }
        Ok(())
    }

    fn drain(&mut self, ctx: &mut ParseContext<'scope, '_>, depth: usize) -> DecodeResult<()> {
        while self.reader.depth() > depth {
            if self.reader.next(ctx)?.is_none() {
                return Err(DecodeError::invalid("glTF JSON ended inside a value"));
            }
        }
        Ok(())
    }

    fn object(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        mut member: impl FnMut(&mut Self, &mut ParseContext<'scope, '_>, Key, Token) -> DecodeResult<()>,
    ) -> DecodeResult<()> {
        self.kind(
            token,
            ValueKind::Object,
            "glTF schema field requires an object",
        )?;
        self.reader.require_unique_object_keys(ctx)?;
        loop {
            match self.reader.next(ctx)? {
                Some(Event::End(end)) => {
                    debug_assert_eq!(end.start, token.start);
                    return Ok(());
                }
                Some(Event::Key(key)) => {
                    let value = self.value(ctx)?;
                    let depth = self.reader.depth()
                        - usize::from(matches!(value.kind, ValueKind::Object | ValueKind::Array));
                    match member(self, ctx, key, value) {
                        Err(DecodeError::Content(issue)) if self.deferring => {
                            self.drain(ctx, depth)?;
                            self.issue.get_or_insert(issue);
                        }
                        result => result?,
                    }
                }
                _ => {
                    return Err(DecodeError::invalid(
                        "glTF object reader state is inconsistent",
                    ));
                }
            }
        }
    }

    fn list<T>(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        mut decode: impl FnMut(
            &mut Self,
            &mut ParseContext<'scope, '_>,
            Token,
            usize,
        ) -> DecodeResult<T>,
    ) -> DecodeResult<List<'scope, T>> {
        self.kind(
            token,
            ValueKind::Array,
            "glTF schema field requires an array",
        )?;
        let mut values = ctx.vec("gltf-document-table");
        loop {
            match self.reader.next(ctx)? {
                Some(Event::End(_)) => return Ok(List(values)),
                Some(Event::Value(value)) => {
                    u32::try_from(values.len().saturating_add(1))
                        .map_err(|_| DecodeError::invalid("glTF table exceeds the U32 domain"))?;
                    // Admission follows actual growth and precedes both construction and writes.
                    if values.len() == values.capacity() {
                        ctx.reserve(&mut values, 1)?;
                    }
                    ctx.charge(ImportWorkClass::WorkUnits, 1)?;
                    let row = decode(self, ctx, value, values.len())?;
                    values.try_push_reserved(row)?;
                }
                _ => {
                    return Err(DecodeError::invalid(
                        "glTF array reader state is inconsistent",
                    ));
                }
            }
        }
    }

    fn empty<T>(ctx: &mut ParseContext<'scope, '_>) -> List<'scope, T> {
        List(ctx.vec("gltf-document-table"))
    }

    fn captured<T>(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        decode: impl FnOnce(&mut Self, &mut ParseContext<'scope, '_>, Token) -> DecodeResult<T>,
    ) -> DecodeResult<Deferred<T>> {
        let saved_issue = self.issue.take();
        let saved_deferring = self.deferring;
        self.deferring = true;
        let depth = self.reader.depth()
            - usize::from(matches!(token.kind, ValueKind::Object | ValueKind::Array));
        let result = decode(self, ctx, token);
        let local_issue = self.issue.take();
        self.issue = saved_issue;
        self.deferring = saved_deferring;
        let value = match result {
            Err(DecodeError::Abort(failure)) => return Err(DecodeError::Abort(failure)),
            Err(DecodeError::Content(issue)) => {
                self.drain(ctx, depth)?;
                Err(local_issue.unwrap_or(issue))
            }
            Ok(value) => local_issue.map_or(Ok(value), Err),
        };
        Ok(Deferred {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            value,
        })
    }

    fn payload<T>(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        scope: Scope,
        key: Key,
        token: Token,
        kind: SourcePayloadKind,
        decode: impl FnOnce(&mut Self, &mut ParseContext<'scope, '_>, Token) -> DecodeResult<T>,
    ) -> DecodeResult<T> {
        let key_range = self.range(key.token.start, key.token.end, ctx)?;
        let member_range = self.range(key.token.start, token.start, ctx)?;
        let value_range = self.range(token.start, token.start, ctx)?;
        let index = self.payloads.begin_payload(
            ctx,
            SourcePayload {
                owner: scope.owner,
                site: scope.site,
                kind,
                key_range,
                member_range,
                value_range,
            },
        )?;
        let depth = self.reader.depth()
            - usize::from(matches!(token.kind, ValueKind::Object | ValueKind::Array));
        let result = decode(self, ctx, token);
        match result.as_ref() {
            Err(DecodeError::Abort(_)) => return result,
            Err(DecodeError::Content(_)) if self.deferring => self.drain(ctx, depth)?,
            Err(_) => return result,
            Ok(_) => {}
        }
        let value_range = self.range(token.start, self.reader.cursor(), ctx)?;
        let member_range = self.range(key.token.start, self.reader.cursor(), ctx)?;
        let payload = self
            .payloads
            .payload_mut(index)
            .expect("payload remains owned until finish");
        payload.value_range = value_range;
        payload.member_range = member_range;
        result
    }

    fn ignored(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        scope: Scope,
        key: Key,
        token: Token,
    ) -> DecodeResult<()> {
        match key.member {
            Some(SourceMember::Extras) => self.payload(
                ctx,
                scope,
                key,
                token,
                SourcePayloadKind::Extras,
                |d, ctx, t| d.skip(ctx, t),
            ),
            Some(SourceMember::Extensions) => self
                .extensions(ctx, scope, key, token, false, None)
                .map(|_| ()),
            _ if scope.strict() => self.payload(
                ctx,
                scope,
                key,
                token,
                SourcePayloadKind::ExtensionProperty,
                |d, ctx, t| d.skip(ctx, t),
            ),
            _ => self.skip(ctx, token),
        }
    }

    fn text_leaf(&self, token: Token) -> DecodeResult<TextToken<'scope>> {
        self.kind(
            token,
            ValueKind::String,
            "glTF schema field requires a string",
        )?;
        Ok(TextToken {
            content: &self.bytes[token.start + 1..token.end - 1],
            escaped: token.escaped,
        })
    }

    fn text(&self, ctx: &mut ParseContext<'scope, '_>, token: Token) -> DecodeResult<Text<'scope>> {
        decode_text(ctx, self.text_leaf(token)?).map_err(Into::into)
    }

    fn uint(&self, ctx: &mut ParseContext<'scope, '_>, token: Token) -> DecodeResult<u64> {
        self.kind(
            token,
            ValueKind::Number,
            "glTF schema field requires an unsigned integer",
        )?;
        super::integer::unsigned(ctx, &self.bytes[token.start..token.end])
    }

    fn size(&self, ctx: &mut ParseContext<'scope, '_>, token: Token) -> DecodeResult<u64> {
        let value = self.uint(ctx, token)?;
        usize::try_from(value).map_err(|_| {
            DecodeError::invalid("glTF byte length, count or offset exceeds the host index domain")
        })?;
        Ok(value)
    }

    fn id(&self, ctx: &mut ParseContext<'scope, '_>, token: Token) -> DecodeResult<Index> {
        let value = self.uint(ctx, token)?;
        Ok(Index(u32::try_from(value).map_err(|_| {
            DecodeError::invalid("glTF reference exceeds the U32 domain")
        })?))
    }

    fn number(&self, ctx: &mut ParseContext<'scope, '_>, token: Token) -> DecodeResult<f64> {
        self.kind(
            token,
            ValueKind::Number,
            "glTF schema field requires a number",
        )?;
        let text = std::str::from_utf8(&self.bytes[token.start..token.end])
            .map_err(|_| DecodeError::invalid("invalid admitted UTF-8"))?;
        ctx.charge(ImportWorkClass::WorkUnits, text.len() as u64)?;
        let value = text
            .parse::<f64>()
            .map_err(|_| DecodeError::invalid("glTF number is invalid"))?;
        if !value.is_finite() {
            return Err(DecodeError::invalid(
                "glTF number exceeds the JSON number domain",
            ));
        }
        Ok(value)
    }

    fn float(&self, ctx: &mut ParseContext<'scope, '_>, token: Token) -> DecodeResult<f32> {
        Ok(self.number(ctx, token)? as f32)
    }

    fn boolean(&self, token: Token) -> DecodeResult<bool> {
        self.kind(
            token,
            ValueKind::Bool,
            "glTF schema field requires a boolean",
        )?;
        Ok(&self.bytes[token.start..token.end] == b"true")
    }

    fn fixed<const N: usize>(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
    ) -> DecodeResult<[f32; N]> {
        Ok(self
            .fixed_numbers::<N>(ctx, token)?
            .map(|value| value as f32))
    }

    fn fixed_numbers<const N: usize>(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
    ) -> DecodeResult<[f64; N]> {
        self.kind(
            token,
            ValueKind::Array,
            "glTF fixed vector requires an array",
        )?;
        let mut values = [0.; N];
        let mut count = 0usize;
        loop {
            match self.reader.next(ctx)? {
                Some(Event::End(_)) => break,
                Some(Event::Value(value)) => {
                    if count < N {
                        values[count] = self.number(ctx, value)?;
                    } else {
                        self.skip(ctx, value)?;
                    }
                    count = count.saturating_add(1);
                }
                _ => {
                    return Err(DecodeError::invalid(
                        "glTF fixed vector reader state is inconsistent",
                    ));
                }
            }
        }
        if count != N {
            return Err(DecodeError::invalid(
                "glTF fixed vector has the wrong length",
            ));
        }
        Ok(values)
    }

    fn enum_text<T: Copy>(
        &self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        choices: &[(&str, T)],
    ) -> DecodeResult<T> {
        let text = self.text(ctx, token)?;
        choices
            .iter()
            .find(|(key, _)| *key == text.as_str())
            .map(|(_, value)| *value)
            .ok_or_else(|| DecodeError::invalid("glTF schema string enum is invalid"))
    }

    fn enum_uint<T: Copy>(
        &self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        choices: &[(u64, T)],
    ) -> DecodeResult<T> {
        let value = self.uint(ctx, token)?;
        choices
            .iter()
            .find(|(key, _)| *key == value)
            .map(|(_, value)| *value)
            .ok_or_else(|| DecodeError::invalid("glTF schema numeric enum is invalid"))
    }

    fn component(
        &self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
    ) -> DecodeResult<accessor::ComponentType> {
        use accessor::ComponentType::*;
        self.enum_uint(
            ctx,
            token,
            &[
                (5120, I8),
                (5121, U8),
                (5122, I16),
                (5123, U16),
                (5125, U32),
                (5126, F32),
            ],
        )
    }

    fn root(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
    ) -> DecodeResult<Tables<'scope>> {
        use SourceMember::*;
        let scope = Scope::entity(SourceEntityKind::Document, None, 0);
        let mut tables = Tables {
            scene: None,
            scenes: Self::empty(ctx),
            nodes: Self::empty(ctx),
            meshes: Self::empty(ctx),
            attribute_entries: Self::empty(ctx),
            materials: Self::empty(ctx),
            textures: Self::empty(ctx),
            images: Self::empty(ctx),
            samplers: Self::empty(ctx),
            skins: Self::empty(ctx),
            buffers: Self::empty(ctx),
            buffer_views: Self::empty(ctx),
            accessors: Self::empty(ctx),
            animations: Self::empty(ctx),
            cameras: Self::empty(ctx),
            lights: Self::empty(ctx),
            extensions_used: Self::empty(ctx),
            extensions_required: Self::empty(ctx),
        };
        let mut asset = false;
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Asset) => {
                    d.asset(ctx, value, scope.at(SourcePayloadSite::Asset))?;
                    asset = true;
                }
                Some(Scene) => tables.scene = Some(d.id(ctx, value)?),
                Some(Scenes) => {
                    tables.scenes = d.list(ctx, value, |d, ctx, t, i| {
                        d.scene(ctx, t, Scope::entity(SourceEntityKind::Scene, None, i))
                    })?
                }
                Some(Nodes) => {
                    tables.nodes = d.list(ctx, value, |d, ctx, t, i| {
                        d.node(ctx, t, Scope::entity(SourceEntityKind::Node, None, i))
                    })?
                }
                Some(Meshes) => {
                    tables.meshes = d.list(ctx, value, |d, ctx, t, i| {
                        d.mesh(
                            ctx,
                            t,
                            Scope::entity(SourceEntityKind::Mesh, None, i),
                            &mut tables.attribute_entries.0,
                        )
                    })?
                }
                Some(Materials) => {
                    tables.materials = d.list(ctx, value, |d, ctx, t, i| {
                        d.material(ctx, t, Scope::entity(SourceEntityKind::Material, None, i))
                    })?
                }
                Some(Textures) => {
                    tables.textures = d.list(ctx, value, |d, ctx, t, i| {
                        d.texture(ctx, t, Scope::entity(SourceEntityKind::Texture, None, i))
                    })?
                }
                Some(Images) => {
                    tables.images = d.list(ctx, value, |d, ctx, t, i| {
                        d.image(ctx, t, Scope::entity(SourceEntityKind::Image, None, i))
                    })?
                }
                Some(Samplers) => {
                    tables.samplers = d.list(ctx, value, |d, ctx, t, i| {
                        d.sampler(ctx, t, Scope::entity(SourceEntityKind::Sampler, None, i))
                    })?
                }
                Some(Skins) => {
                    tables.skins = d.list(ctx, value, |d, ctx, t, i| {
                        d.skin(ctx, t, Scope::entity(SourceEntityKind::Skin, None, i))
                    })?
                }
                Some(Buffers) => {
                    tables.buffers = d.list(ctx, value, |d, ctx, t, i| {
                        d.buffer(ctx, t, Scope::entity(SourceEntityKind::Buffer, None, i))
                    })?
                }
                Some(BufferViews) => {
                    tables.buffer_views = d.list(ctx, value, |d, ctx, t, i| {
                        d.view(ctx, t, Scope::entity(SourceEntityKind::BufferView, None, i))
                    })?
                }
                Some(Accessors) => {
                    tables.accessors = d.list(ctx, value, |d, ctx, t, i| {
                        d.accessor(ctx, t, Scope::entity(SourceEntityKind::Accessor, None, i))
                    })?
                }
                Some(Animations) => {
                    tables.animations = d.list(ctx, value, |d, ctx, t, i| {
                        d.animation(ctx, t, Scope::entity(SourceEntityKind::Animation, None, i))
                    })?
                }
                Some(Cameras) => {
                    tables.cameras = d.list(ctx, value, |d, ctx, t, i| {
                        d.camera(ctx, t, Scope::entity(SourceEntityKind::Camera, None, i))
                    })?
                }
                Some(ExtensionsUsed) => {
                    tables.extensions_used = d.list(ctx, value, |d, ctx, t, _| d.text(ctx, t))?
                }
                Some(ExtensionsRequired) => {
                    tables.extensions_required =
                        d.list(ctx, value, |d, ctx, t, _| d.text(ctx, t))?
                }
                Some(Extensions) => {
                    d.extensions(ctx, scope, key, value, true, Some(&mut tables.lights))?;
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        if !asset {
            return Err(DecodeError::invalid("asset"));
        }
        Ok(tables)
    }

    fn asset(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<()> {
        use SourceMember::*;
        let mut version = None;
        let mut minimum = None;
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Version) => {
                    d.kind(
                        value,
                        ValueKind::String,
                        "asset.version is required and must be a string",
                    )?;
                    let text = d.text(ctx, value)?;
                    version = Some(parse_version(text.as_str().bytes().map(|byte| Ok(byte.into())))
                        .ok_or_else(|| {
                            DecodeError::invalid("asset.version must contain two decimal components in 0..=999999999")
                        })?);
                }
                Some(MinVersion) => {
                    d.kind(
                        value,
                        ValueKind::String,
                        "asset.minVersion must be a string",
                    )?;
                    let text = d.text(ctx, value)?;
                    minimum = Some(parse_version(text.as_str().bytes().map(|byte| Ok(byte.into())))
                        .ok_or_else(|| {
                            DecodeError::invalid("asset.minVersion must contain two decimal components in 0..=999999999")
                        })?);
                }
                Some(Generator | Copyright) => d.kind(
                    value,
                    ValueKind::String,
                    "glTF asset descriptive field requires a string",
                )?,
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        let version = Self::required(version, Version)?;
        if minimum.is_some_and(|minimum| minimum > version) {
            return Err(DecodeError::invalid(
                "asset.minVersion must not exceed asset.version",
            ));
        }
        if version.0 != 2 {
            return Err(DecodeError::unsupported(
                "asset.version",
                "asset.version major version is outside the glTF 2.x profile",
            ));
        }
        if minimum.is_some_and(|minimum| minimum != (2, 0)) {
            return Err(DecodeError::unsupported(
                "asset.minVersion",
                "asset.minVersion requires an unsupported glTF version; supported: 2.0",
            ));
        }
        Ok(())
    }

    fn scene(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<Scene<'scope>> {
        let mut nodes = Self::empty(ctx);
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(SourceMember::Name) => {
                    d.text(ctx, value)?;
                }
                Some(SourceMember::Nodes) => {
                    nodes = d.list(ctx, value, |d, ctx, t, _| d.id(ctx, t))?
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(Scene {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            nodes,
        })
    }

    fn node(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<Node<'scope>> {
        use SourceMember::*;
        let mut name = None;
        let mut children = Self::empty(ctx);
        let (mut mesh, mut skin, mut camera, mut punctual_light) = (None, None, None, None);
        let mut matrix = None;
        let (mut translation, mut rotation, mut scale) = ([0.; 3], [0., 0., 0., 1.], [1.; 3]);
        let mut trs = false;
        let mut weights = None;
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Name) => name = Some(d.text(ctx, value)?),
                Some(Children) => children = d.list(ctx, value, |d, ctx, t, _| d.id(ctx, t))?,
                Some(Mesh) => mesh = Some(d.id(ctx, value)?),
                Some(Skin) => skin = Some(d.id(ctx, value)?),
                Some(Camera) => camera = Some(d.id(ctx, value)?),
                Some(Matrix) => {
                    let cells = d.fixed::<16>(ctx, value)?;
                    let columns = std::array::from_fn(|column| {
                        std::array::from_fn(|row| cells[column * 4 + row])
                    });
                    ctx.charge(ImportWorkClass::WorkUnits, 22)?;
                    super::transforms::node_matrix(&columns).map_err(DecodeError::invalid)?;
                    matrix = Some(cells);
                }
                Some(Translation) => {
                    translation = d.fixed(ctx, value)?;
                    trs = true;
                }
                Some(Rotation) => {
                    let source = d.fixed_numbers::<4>(ctx, value)?;
                    if source.iter().any(|value| !(-1.0..=1.0).contains(value)) {
                        return Err(DecodeError::invalid(
                            "glTF node rotation must be unit length",
                        ));
                    }
                    rotation = source.map(|value| value as f32);
                    if !super::transforms::rotation_is_unit(rotation.map(f64::from)) {
                        return Err(DecodeError::invalid(
                            "glTF node rotation must be unit length",
                        ));
                    }
                    trs = true;
                }
                Some(Scale) => {
                    scale = d.fixed(ctx, value)?;
                    trs = true;
                }
                Some(Weights) => {
                    weights = Some(d.list(ctx, value, |d, ctx, t, _| d.float(ctx, t))?)
                }
                Some(Extensions) => {
                    punctual_light = d.extensions(ctx, scope, key, value, true, None)?.light
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        if matrix.is_some() && trs {
            return Err(DecodeError::invalid(
                "glTF node matrix and TRS properties are mutually exclusive",
            ));
        }
        Ok(super::schema::Node {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            name,
            children,
            mesh,
            skin,
            camera,
            punctual_light,
            matrix,
            translation,
            rotation,
            scale,
            weights,
        })
    }

    fn buffer(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<Buffer<'scope>> {
        let mut uri = None;
        let mut byte_length = 0;
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(SourceMember::Name) => {
                    d.text(ctx, value)?;
                }
                Some(SourceMember::Uri) => uri = Some(d.text(ctx, value)?),
                Some(SourceMember::ByteLength) => byte_length = d.size(ctx, value)?,
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(super::schema::Buffer {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            uri,
            byte_length,
        })
    }

    fn view(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<buffer::View> {
        use SourceMember::*;
        let (mut buffer, mut length, mut offset, mut stride, mut target) =
            (None, None, None, None, None);
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Name) => {
                    d.text(ctx, value)?;
                }
                Some(Buffer) => buffer = Some(d.id(ctx, value)?),
                Some(ByteLength) => length = Some(d.size(ctx, value)?),
                Some(ByteOffset) => offset = Some(d.size(ctx, value)?),
                Some(ByteStride) => {
                    let size = d.size(ctx, value)?;
                    if !(4..=252).contains(&size) {
                        return Err(DecodeError::invalid("glTF byteStride must be in 4..=252"));
                    }
                    stride = Some(size as usize);
                }
                Some(Target) => {
                    target = Some(d.enum_uint(ctx, value, &[(34962, 34962), (34963, 34963)])?)
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(buffer::View {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            buffer: Self::required(buffer, Buffer)?,
            byte_length: Self::required(length, ByteLength)?,
            byte_offset: offset,
            byte_stride: stride,
            target,
        })
    }

    fn bounds(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
    ) -> DecodeResult<accessor::Bounds> {
        self.kind(
            token,
            ValueKind::Array,
            "glTF accessor bounds require an array",
        )?;
        // Unsuitable bounds are deliberately represented by len=0. Only this fixed local
        // draft retains scalar tokens, since a seventeenth member disables conversion.
        let mut tokens = [None; 16];
        let mut count = 0usize;
        loop {
            match self.reader.next(ctx)? {
                Some(Event::End(_)) => break,
                Some(Event::Value(value)) => {
                    if count < tokens.len() {
                        tokens[count] = Some(value);
                    }
                    self.skip(ctx, value)?;
                    count = count.saturating_add(1);
                }
                _ => {
                    return Err(DecodeError::invalid(
                        "glTF bounds reader state is inconsistent",
                    ));
                }
            }
        }
        let mut bounds = accessor::Bounds {
            values: [0.; 16],
            len: 0,
        };
        if count <= 16 {
            bounds.len = count;
            for (slot, token) in bounds.values.iter_mut().zip(tokens[..count].iter()) {
                let token = token.expect("the fixed draft contains every admitted bounds element");
                if token.kind != ValueKind::Number {
                    bounds.len = 0;
                    break;
                }
                *slot = self.number(ctx, token)?;
            }
        }
        Ok(bounds)
    }

    fn accessor(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<accessor::Accessor> {
        use SourceMember::*;
        use accessor::Type as T;
        let (mut view, mut offset, mut count, mut component, mut kind) =
            (None, None, None, None, None);
        let (mut sparse, mut min, mut max) = (None, None, None);
        let mut normalized = false;
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Name) => {
                    d.text(ctx, value)?;
                }
                Some(BufferView) => view = Some(d.id(ctx, value)?),
                Some(ByteOffset) => offset = Some(d.size(ctx, value)?),
                Some(Count) => count = Some(d.size(ctx, value)?),
                Some(ComponentType) => component = Some(d.component(ctx, value)?),
                Some(Type) => {
                    kind = Some(d.enum_text(
                        ctx,
                        value,
                        &[
                            ("SCALAR", T::Scalar),
                            ("VEC2", T::Vec2),
                            ("VEC3", T::Vec3),
                            ("VEC4", T::Vec4),
                            ("MAT2", T::Mat2),
                            ("MAT3", T::Mat3),
                            ("MAT4", T::Mat4),
                        ],
                    )?)
                }
                Some(Normalized) => normalized = d.boolean(value)?,
                Some(Sparse) => {
                    sparse =
                        Some(d.sparse(ctx, value, scope.at(SourcePayloadSite::AccessorSparse))?)
                }
                Some(Min) => min = Some(d.bounds(ctx, value)?),
                Some(Max) => max = Some(d.bounds(ctx, value)?),
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(accessor::Accessor {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            buffer_view: view,
            byte_offset: offset,
            count: Self::required(count, Count)?,
            component_type: Self::required(component, ComponentType)?,
            type_: Self::required(kind, Type)?,
            normalized,
            sparse,
            min,
            max,
        })
    }

    fn sparse(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<accessor::Sparse> {
        use SourceMember::*;
        let (mut count, mut indices, mut values) = (None, None, None);
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Count) => count = Some(d.size(ctx, value)?),
                Some(Indices) => {
                    indices = Some(d.sparse_indices(
                        ctx,
                        value,
                        scope.at(SourcePayloadSite::AccessorSparseIndices),
                    )?)
                }
                Some(Values) => {
                    values = Some(d.sparse_values(
                        ctx,
                        value,
                        scope.at(SourcePayloadSite::AccessorSparseValues),
                    )?)
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(accessor::Sparse {
            count: Self::required(count, Count)?,
            indices: Self::required(indices, Indices)?,
            values: Self::required(values, Values)?,
        })
    }

    fn sparse_indices(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<accessor::Indices> {
        use SourceMember::*;
        let (mut view, mut component) = (None, None);
        let mut offset = 0;
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(BufferView) => view = Some(d.id(ctx, value)?),
                Some(ByteOffset) => offset = d.size(ctx, value)?,
                Some(ComponentType) => component = Some(d.component(ctx, value)?),
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        let component = Self::required(component, ComponentType)?;
        if !matches!(
            component,
            accessor::ComponentType::U8
                | accessor::ComponentType::U16
                | accessor::ComponentType::U32
        ) {
            return Err(DecodeError::invalid(
                "glTF sparse indices must use unsigned integer components",
            ));
        }
        Ok(accessor::Indices {
            buffer_view: Self::required(view, BufferView)?,
            byte_offset: offset,
            component_type: component,
        })
    }

    fn sparse_values(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<accessor::Values> {
        let mut view = None;
        let mut offset = 0;
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(SourceMember::BufferView) => view = Some(d.id(ctx, value)?),
                Some(SourceMember::ByteOffset) => offset = d.size(ctx, value)?,
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(accessor::Values {
            buffer_view: Self::required(view, SourceMember::BufferView)?,
            byte_offset: offset,
        })
    }

    fn mesh(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
        attribute_entries: &mut baozi_import::MeteredVec<'scope, (mesh::Semantic, Index)>,
    ) -> DecodeResult<mesh::Mesh<'scope>> {
        use SourceMember::*;
        let (mut name, mut primitives, mut weights) = (None, None, None);
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Name) => name = Some(d.text(ctx, value)?),
                Some(Primitives) => {
                    primitives = Some(d.list(ctx, value, |d, ctx, t, i| {
                        d.primitive(
                            ctx,
                            t,
                            Scope::entity(
                                SourceEntityKind::Primitive,
                                Some(scope.owner.source_index),
                                i,
                            ),
                            attribute_entries,
                        )
                    })?)
                }
                Some(Weights) => {
                    weights = Some(d.list(ctx, value, |d, ctx, t, _| d.float(ctx, t))?)
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(mesh::Mesh {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            name,
            primitives: Self::required(primitives, Primitives)?,
            weights,
        })
    }

    fn semantic(
        &self,
        ctx: &mut ParseContext<'scope, '_>,
        key: Key,
    ) -> DecodeResult<mesh::Semantic> {
        use mesh::Semantic::*;
        let key = self.text(ctx, key.token)?;
        Ok(match key.as_str() {
            "POSITION" => Positions,
            "NORMAL" => Normals,
            "TANGENT" => Tangents,
            key if key.starts_with('_') => {
                let mut qualified = ctx.string("gltf-custom-semantic");
                ctx.append(&mut qualified, "gltf:")?;
                ctx.append(&mut qualified, key)?;
                Custom(
                    baozi_import::authoring::CustomAttributeSemantic::new(qualified.as_str())
                        .map_err(|error| {
                            ctx.format_failure(GltfFailure::unsupported(
                                "custom-attribute-name",
                                format_args!(
                                    "glTF custom attribute name cannot be retained: {error}"
                                ),
                            ))
                        })?,
                )
            }
            key => {
                let (name, set) = key
                    .rsplit_once('_')
                    .ok_or_else(|| DecodeError::invalid("glTF attribute semantic is invalid"))?;
                let set = super::mesh_encoding::attribute_set_index(set).ok_or_else(|| {
                    DecodeError::invalid("glTF attribute semantic set is invalid")
                })?;
                match name {
                    "COLOR" => Colors(set),
                    "TEXCOORD" => TexCoords(set),
                    "JOINTS" => Joints(set),
                    "WEIGHTS" => Weights(set),
                    _ => return Err(DecodeError::invalid("glTF attribute semantic is invalid")),
                }
            }
        })
    }

    fn attributes(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        entries: &mut baozi_import::MeteredVec<'scope, (mesh::Semantic, Index)>,
    ) -> DecodeResult<mesh::Attributes> {
        let start = entries.len();
        let mut attributes = mesh::Attributes {
            positions: None,
            normals: None,
            tangents: None,
            other: start..start,
        };
        self.object(ctx, token, |d, ctx, key, value| {
            let semantic = d.semantic(ctx, key)?;
            let index = d.id(ctx, value)?;
            ctx.charge(ImportWorkClass::WorkUnits, 1)?;
            match semantic {
                mesh::Semantic::Positions => attributes.positions = Some(index),
                mesh::Semantic::Normals => attributes.normals = Some(index),
                mesh::Semantic::Tangents => attributes.tangents = Some(index),
                semantic => ctx.push(entries, (semantic, index))?,
            }
            Ok(())
        })?;
        attributes.other = start..entries.len();
        #[cfg(test)]
        let mut completed_comparisons = 0;
        entries.try_sort_range_unstable_by(
            attributes.other.clone(),
            |left, right| -> ParseResult<_> {
                ctx.charge(ImportWorkClass::WorkUnits, 1)?;
                let ordering = left.0.cmp(&right.0);
                #[cfg(test)]
                {
                    completed_comparisons += 1;
                    crate::control_tests::attribute_comparison_completed(completed_comparisons);
                }
                Ok(ordering)
            },
        )?;
        Ok(attributes)
    }

    fn primitive(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
        attribute_entries: &mut baozi_import::MeteredVec<'scope, (mesh::Semantic, Index)>,
    ) -> DecodeResult<mesh::Primitive<'scope>> {
        use SourceMember::*;
        use mesh::Mode as M;
        let (mut attributes, mut indices, mut material, mut targets) = (None, None, None, None);
        let mut mode = M::Triangles;
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Attributes) => {
                    attributes = Some(d.attributes(ctx, value, attribute_entries)?)
                }
                Some(Indices) => indices = Some(d.id(ctx, value)?),
                Some(Material) => material = Some(d.id(ctx, value)?),
                Some(Mode) => {
                    mode = d.enum_uint(
                        ctx,
                        value,
                        &[
                            (0, M::Points),
                            (1, M::Lines),
                            (2, M::LineLoop),
                            (3, M::LineStrip),
                            (4, M::Triangles),
                            (5, M::TriangleStrip),
                            (6, M::TriangleFan),
                        ],
                    )?
                }
                Some(Targets) => {
                    targets = Some(d.list(ctx, value, |d, ctx, t, _| d.morph_target(ctx, t))?)
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(mesh::Primitive {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            attributes: Self::required(attributes, Attributes)?,
            indices,
            material,
            mode,
            targets,
        })
    }

    fn morph_target(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
    ) -> DecodeResult<mesh::MorphTarget<'scope>> {
        let (mut positions, mut normals, mut tangents) = (None, None, None);
        let mut unknown = ctx.vec("gltf-document-morph-semantics");
        self.object(ctx, token, |d, ctx, key, value| {
            let text = d.text(ctx, key.token)?;
            let index = d.id(ctx, value)?;
            match text.as_str() {
                "POSITION" => positions = Some(index),
                "NORMAL" => normals = Some(index),
                "TANGENT" => tangents = Some(index),
                _ => ctx.push(&mut unknown, (text, index))?,
            }
            Ok(())
        })?;
        Ok(mesh::MorphTarget {
            positions,
            normals,
            tangents,
            other_attributes: mesh::UnknownAttributes(List(unknown)),
        })
    }

    fn texture_info(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
        strength_key: Option<SourceMember>,
        extension_normal: bool,
    ) -> DecodeResult<texture::Info> {
        let mut index = None;
        let mut tex_coord = 0;
        let mut strength = 1.;
        let mut transform = None;
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(SourceMember::Index) => index = Some(d.id(ctx, value)?),
                Some(SourceMember::TexCoord) => tex_coord = d.id(ctx, value)?.0,
                Some(member) if Some(member) == strength_key => {
                    strength = if extension_normal {
                        d.extension_float(ctx, value, false)?
                    } else {
                        d.float(ctx, value)?
                    }
                }
                Some(SourceMember::Extensions) => {
                    transform = d.extensions(ctx, scope, key, value, true, None)?.transform
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(texture::Info {
            index: Self::required(index, SourceMember::Index)?,
            tex_coord,
            strength,
            transform,
        })
    }

    fn default_pbr() -> Pbr {
        Pbr {
            base_color_factor: ([1.; 3], 1.),
            metallic_factor: 1.,
            roughness_factor: 1.,
            base_color_texture: None,
            metallic_roughness_texture: None,
        }
    }

    fn pbr(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<Pbr> {
        use SourceMember::*;
        let mut row = Self::default_pbr();
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(BaseColorFactor) => {
                    let [r, g, b, alpha] = d.fixed_numbers(ctx, value)?;
                    row.base_color_factor = ([r as f32, g as f32, b as f32], alpha);
                }
                Some(MetallicFactor) => row.metallic_factor = d.float(ctx, value)?,
                Some(RoughnessFactor) => row.roughness_factor = d.float(ctx, value)?,
                Some(BaseColorTexture) => {
                    row.base_color_texture = Some(d.texture_info(
                        ctx,
                        value,
                        scope.at(SourcePayloadSite::BaseColorTexture),
                        None,
                        false,
                    )?)
                }
                Some(MetallicRoughnessTexture) => {
                    row.metallic_roughness_texture = Some(d.texture_info(
                        ctx,
                        value,
                        scope.at(SourcePayloadSite::MetallicRoughnessTexture),
                        None,
                        false,
                    )?)
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(row)
    }

    fn material(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<Material<'scope>> {
        use SourceMember::*;
        #[derive(Clone, Copy)]
        enum Mode {
            Opaque,
            Mask,
            Blend,
        }
        let mut name = None;
        let mut pbr = Self::default_pbr();
        let mut emissive_factor = [0.; 3];
        let mut alpha_mode = Mode::Opaque;
        let mut alpha_cutoff = 0.5;
        let mut double_sided = false;
        let (mut normal_texture, mut occlusion_texture, mut emissive_texture) = (None, None, None);
        let mut ext = ExtensionValues::default();
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Name) => name = Some(d.text(ctx, value)?),
                Some(PbrMetallicRoughness) => {
                    pbr = d.pbr(
                        ctx,
                        value,
                        scope.at(SourcePayloadSite::MaterialPbrMetallicRoughness),
                    )?
                }
                Some(EmissiveFactor) => emissive_factor = d.fixed(ctx, value)?,
                Some(AlphaMode) => {
                    alpha_mode = d.enum_text(
                        ctx,
                        value,
                        &[
                            ("OPAQUE", Mode::Opaque),
                            ("MASK", Mode::Mask),
                            ("BLEND", Mode::Blend),
                        ],
                    )?
                }
                Some(AlphaCutoff) => alpha_cutoff = d.number(ctx, value)?,
                Some(DoubleSided) => double_sided = d.boolean(value)?,
                Some(NormalTexture) => {
                    normal_texture = Some(d.texture_info(
                        ctx,
                        value,
                        scope.at(SourcePayloadSite::NormalTexture),
                        Some(Scale),
                        false,
                    )?)
                }
                Some(OcclusionTexture) => {
                    occlusion_texture = Some(d.texture_info(
                        ctx,
                        value,
                        scope.at(SourcePayloadSite::OcclusionTexture),
                        Some(Strength),
                        false,
                    )?)
                }
                Some(EmissiveTexture) => {
                    emissive_texture = Some(d.texture_info(
                        ctx,
                        value,
                        scope.at(SourcePayloadSite::EmissiveTexture),
                        None,
                        false,
                    )?)
                }
                Some(Extensions) => ext = d.extensions(ctx, scope, key, value, true, None)?,
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        let mask = MaterialAlphaMode::mask(alpha_cutoff).map_err(|_| {
            DecodeError::invalid("glTF alpha cutoff must be finite and nonnegative")
        })?;
        Ok(super::schema::Material {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            name,
            pbr_metallic_roughness: pbr,
            emissive_factor,
            alpha_mode: match alpha_mode {
                Mode::Opaque => MaterialAlphaMode::Opaque,
                Mode::Mask => mask,
                Mode::Blend => MaterialAlphaMode::Blend,
            },
            double_sided,
            normal_texture,
            occlusion_texture,
            emissive_texture,
            unlit: ext.unlit,
            emissive_strength: ext.strength,
            clearcoat: ext.clearcoat,
            sheen: ext.sheen,
        })
    }

    fn skin(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<Skin<'scope>> {
        use SourceMember::*;
        let (mut name, mut joints, mut skeleton, mut inverse) = (None, None, None, None);
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Name) => name = Some(d.text(ctx, value)?),
                Some(Joints) => joints = Some(d.list(ctx, value, |d, ctx, t, _| d.id(ctx, t))?),
                Some(Skeleton) => skeleton = Some(d.id(ctx, value)?),
                Some(InverseBindMatrices) => inverse = Some(d.id(ctx, value)?),
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(super::schema::Skin {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            name,
            joints: Self::required(joints, Joints)?,
            skeleton,
            inverse_bind_matrices: inverse,
        })
    }

    fn image(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<Image<'scope>> {
        use SourceMember::*;
        let (mut name, mut uri, mut mime_type, mut buffer_view) = (None, None, None, None);
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Name) => name = Some(d.text(ctx, value)?),
                Some(Uri) => uri = Some(d.text(ctx, value)?),
                Some(MimeType) => mime_type = Some(d.text(ctx, value)?),
                Some(BufferView) => buffer_view = Some(d.id(ctx, value)?),
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(super::schema::Image {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            name,
            uri,
            mime_type,
            buffer_view,
        })
    }

    fn texture(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<Texture<'scope>> {
        use SourceMember::*;
        let (mut name, mut source, mut sampler) = (None, None, None);
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Name) => name = Some(d.text(ctx, value)?),
                Some(Source) => source = Some(d.id(ctx, value)?),
                Some(Sampler) => sampler = Some(d.id(ctx, value)?),
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(super::schema::Texture {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            name,
            source,
            sampler,
        })
    }

    fn sampler(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<Sampler<'scope>> {
        use SourceMember::*;
        let (mut name, mut mag_filter, mut min_filter) = (None, None, None);
        let (mut wrap_s, mut wrap_t) = (WrappingMode::Repeat, WrappingMode::Repeat);
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Name) => name = Some(d.text(ctx, value)?),
                Some(MagFilter) => {
                    mag_filter = Some(d.enum_uint(
                        ctx,
                        value,
                        &[
                            (9728, super::schema::MagFilter::Nearest),
                            (9729, super::schema::MagFilter::Linear),
                        ],
                    )?)
                }
                Some(MinFilter) => {
                    min_filter = Some(d.enum_uint(
                        ctx,
                        value,
                        &[
                            (9728, super::schema::MinFilter::Nearest),
                            (9729, super::schema::MinFilter::Linear),
                            (9984, super::schema::MinFilter::NearestMipmapNearest),
                            (9985, super::schema::MinFilter::LinearMipmapNearest),
                            (9986, super::schema::MinFilter::NearestMipmapLinear),
                            (9987, super::schema::MinFilter::LinearMipmapLinear),
                        ],
                    )?)
                }
                Some(WrapS) => {
                    wrap_s = d.enum_uint(
                        ctx,
                        value,
                        &[
                            (33071, WrappingMode::ClampToEdge),
                            (33648, WrappingMode::MirroredRepeat),
                            (10497, WrappingMode::Repeat),
                        ],
                    )?
                }
                Some(WrapT) => {
                    wrap_t = d.enum_uint(
                        ctx,
                        value,
                        &[
                            (33071, WrappingMode::ClampToEdge),
                            (33648, WrappingMode::MirroredRepeat),
                            (10497, WrappingMode::Repeat),
                        ],
                    )?
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(super::schema::Sampler {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            name,
            mag_filter,
            min_filter,
            wrap_s,
            wrap_t,
        })
    }

    fn animation(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<animation::Animation<'scope>> {
        use SourceMember::*;
        let (mut name, mut channels, mut samplers) = (None, None, None);
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Name) => name = Some(d.text(ctx, value)?),
                Some(Channels) => {
                    channels = Some(d.list(ctx, value, |d, ctx, t, i| {
                        d.channel(
                            ctx,
                            t,
                            Scope::entity(
                                SourceEntityKind::AnimationChannel,
                                Some(scope.owner.source_index),
                                i,
                            ),
                        )
                    })?)
                }
                Some(Samplers) => {
                    samplers = Some(d.list(ctx, value, |d, ctx, t, i| {
                        d.animation_sampler(
                            ctx,
                            t,
                            Scope::entity(
                                SourceEntityKind::AnimationSampler,
                                Some(scope.owner.source_index),
                                i,
                            ),
                        )
                    })?)
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(animation::Animation {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            name,
            channels: Self::required(channels, Channels)?,
            samplers: Self::required(samplers, Samplers)?,
        })
    }

    fn channel(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<animation::Channel> {
        use SourceMember::*;
        let (mut sampler, mut target) = (None, None);
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Sampler) => sampler = Some(d.id(ctx, value)?),
                Some(Target) => {
                    target = Some(d.animation_target(
                        ctx,
                        value,
                        scope.at(SourcePayloadSite::AnimationChannelTarget),
                    )?)
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(animation::Channel {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            sampler: Self::required(sampler, Sampler)?,
            target: Self::required(target, Target)?,
        })
    }

    fn animation_target(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<animation::Target> {
        use SourceMember::*;
        use animation::Property as P;
        let (mut node, mut path, mut pointer) = (None, None, false);
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Node) => node = Some(d.id(ctx, value)?),
                Some(Path) => {
                    path = Some(d.enum_text(
                        ctx,
                        value,
                        &[
                            ("translation", Some(P::Translation)),
                            ("rotation", Some(P::Rotation)),
                            ("scale", Some(P::Scale)),
                            ("weights", Some(P::MorphTargetWeights)),
                            ("pointer", None),
                        ],
                    )?)
                }
                Some(Extensions) => {
                    pointer = d
                        .extensions(ctx, scope, key, value, false, None)?
                        .animation_pointer;
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        if let Some(path) = Self::required(path, Path)? {
            if pointer {
                return Err(DecodeError::invalid(
                    "glTF KHR_animation_pointer target requires path \"pointer\"",
                ));
            }
            return Ok(animation::Target::Core { node, path });
        }
        if node.is_some() {
            return Err(DecodeError::invalid(
                "glTF KHR_animation_pointer target must omit node",
            ));
        }
        if !pointer {
            return Err(DecodeError::invalid(
                "glTF path \"pointer\" requires a KHR_animation_pointer target",
            ));
        }
        Ok(animation::Target::Pointer)
    }

    fn animation_pointer(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
    ) -> DecodeResult<()> {
        let mut pointer = None;
        self.object(ctx, token, |d, ctx, key, value| {
            if key.member == Some(SourceMember::Pointer) {
                pointer = Some(d.text(ctx, value)?);
                Ok(())
            } else {
                d.skip(ctx, value)
            }
        })?;
        let pointer = Self::required(pointer, SourceMember::Pointer)?;
        let pointer = pointer.as_str();
        let invalid =
            || DecodeError::invalid("glTF animation pointer requires a JSON Pointer to a property");
        if !pointer.starts_with('/') {
            return Err(invalid());
        }
        let mut escape = false;
        for chunk in pointer.as_bytes().chunks(crate::parser::BYTE_POLL_INTERVAL) {
            ctx.charge(ImportWorkClass::WorkUnits, chunk.len() as u64)?;
            for &byte in chunk {
                if escape && !matches!(byte, b'0' | b'1') {
                    return Err(invalid());
                }
                escape = byte == b'~';
            }
        }
        if escape {
            return Err(invalid());
        }
        Ok(())
    }

    fn animation_sampler(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<animation::Sampler> {
        use SourceMember::*;
        use animation::Interpolation as I;
        let (mut input, mut output) = (None, None);
        let mut interpolation = I::Linear;
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Input) => input = Some(d.id(ctx, value)?),
                Some(Output) => output = Some(d.id(ctx, value)?),
                Some(Interpolation) => {
                    interpolation = d.enum_text(
                        ctx,
                        value,
                        &[
                            ("LINEAR", I::Linear),
                            ("STEP", I::Step),
                            ("CUBICSPLINE", I::CubicSpline),
                        ],
                    )?
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(animation::Sampler {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            input: Self::required(input, Input)?,
            output: Self::required(output, Output)?,
            interpolation,
        })
    }

    fn camera(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<Camera<'scope>> {
        use SourceMember::*;
        let (mut name, mut kind, mut orthographic, mut perspective) = (None, None, None, None);
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Name) => name = Some(d.text(ctx, value)?),
                Some(Type) => kind = Some(d.text(ctx, value)?),
                // Both authored objects are typed, even when the discriminator selects the other.
                Some(Orthographic) => {
                    orthographic = Some(d.projection(
                        ctx,
                        value,
                        scope.at(SourcePayloadSite::CameraOrthographic),
                        false,
                    )?)
                }
                Some(Perspective) => {
                    perspective = Some(d.projection(
                        ctx,
                        value,
                        scope.at(SourcePayloadSite::CameraPerspective),
                        true,
                    )?)
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        let kind = Self::required(kind, Type)?;
        let projection = match kind.as_str() {
            "orthographic" => orthographic,
            "perspective" => perspective,
            _ => return Err(DecodeError::invalid("glTF camera type is invalid")),
        }
        .ok_or_else(|| {
            DecodeError::invalid(
                "glTF camera discriminator requires its matching projection object",
            )
        })?;
        Ok(super::schema::Camera {
            source_range: self.range(token.start, self.reader.cursor(), ctx)?,
            name,
            projection,
        })
    }

    fn projection(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
        perspective: bool,
    ) -> DecodeResult<Projection> {
        use SourceMember::*;
        let (mut xmag, mut ymag, mut znear, mut zfar, mut yfov, mut aspect_ratio) =
            (None, None, None, None, None, None);
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Xmag) if !perspective => xmag = Some(d.number(ctx, value)?),
                Some(Ymag) if !perspective => ymag = Some(d.number(ctx, value)?),
                Some(Znear) => znear = Some(d.number(ctx, value)?),
                Some(Zfar) => zfar = Some(d.number(ctx, value)?),
                Some(Yfov) if perspective => yfov = Some(d.number(ctx, value)?),
                Some(AspectRatio) if perspective => aspect_ratio = Some(d.number(ctx, value)?),
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(if perspective {
            Projection::Perspective {
                yfov: Self::required(yfov, Yfov)?,
                znear: Self::required(znear, Znear)?,
                aspect_ratio,
                zfar,
            }
        } else {
            Projection::Orthographic {
                xmag: Self::required(xmag, Xmag)?,
                ymag: Self::required(ymag, Ymag)?,
                znear: Self::required(znear, Znear)?,
                zfar: Self::required(zfar, Zfar)?,
            }
        })
    }

    fn extensions(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        scope: Scope,
        key: Key,
        token: Token,
        require_object: bool,
        mut lights: Option<&mut List<'scope, Deferred<LightDeclaration<'scope>>>>,
    ) -> DecodeResult<ExtensionValues> {
        self.payload(
            ctx,
            scope,
            key,
            token,
            SourcePayloadKind::Extensions,
            |d, ctx, token| {
                if !require_object && token.kind != ValueKind::Object {
                    d.skip(ctx, token)?;
                    return Ok(ExtensionValues::default());
                }
                let mut values = ExtensionValues::default();
                d.object(ctx, token, |d, ctx, key, token| {
                    let kind = extension_kind(key.member);
                    d.payload(
                        ctx,
                        scope,
                        key,
                        token,
                        SourcePayloadKind::Extension(kind),
                        |d, ctx, token| {
                            use SourceEntityKind as E;
                            use SourceExtensionKind as K;
                            use SourcePayloadSite as S;
                            match (scope.owner.kind, scope.site, kind) {
                                (E::Material, S::Entity, K::KhrMaterialsUnlit) => {
                                    values.unlit = Some(d.captured(ctx, token, |d, ctx, t| {
                                        d.unlit(ctx, t, scope.at(S::MaterialUnlit))
                                    })?)
                                }
                                (E::Material, S::Entity, K::KhrMaterialsEmissiveStrength) => {
                                    values.strength =
                                        Some(d.captured(ctx, token, |d, ctx, t| {
                                            d.emissive_strength(
                                                ctx,
                                                t,
                                                scope.at(S::MaterialEmissiveStrength),
                                            )
                                        })?)
                                }
                                (E::Material, S::Entity, K::KhrMaterialsClearcoat) => {
                                    values.clearcoat =
                                        Some(d.captured(ctx, token, |d, ctx, t| {
                                            d.clearcoat(ctx, t, scope.at(S::MaterialClearcoat))
                                        })?)
                                }
                                (E::Material, S::Entity, K::KhrMaterialsSheen) => {
                                    values.sheen = Some(d.captured(ctx, token, |d, ctx, t| {
                                        d.sheen(ctx, t, scope.at(S::MaterialSheen))
                                    })?)
                                }
                                (E::Material, site, K::KhrTextureTransform) => {
                                    if let Some(site) = transform_site(site) {
                                        let scope = scope.at(site);
                                        values.transform =
                                            Some(d.captured(ctx, token, |d, ctx, t| {
                                                d.transform(ctx, t, scope)
                                            })?);
                                    } else {
                                        d.skip(ctx, token)?;
                                    }
                                }
                                (E::Node, S::Entity, K::KhrLightsPunctual) => {
                                    values.light = Some(d.captured(ctx, token, |d, ctx, t| {
                                        d.light_reference(ctx, t, scope.at(S::NodePunctualLight))
                                    })?)
                                }
                                (
                                    E::AnimationChannel,
                                    S::AnimationChannelTarget,
                                    K::KhrAnimationPointer,
                                ) => {
                                    d.animation_pointer(ctx, token)?;
                                    values.animation_pointer = true;
                                }
                                (E::Document, S::Entity, K::KhrLightsPunctual) => {
                                    if let Some(lights) = lights.as_deref_mut() {
                                        *lights = d.lights(
                                            ctx,
                                            token,
                                            scope.at(S::DocumentPunctualLights),
                                        )?;
                                    } else {
                                        d.skip(ctx, token)?;
                                    }
                                }
                                _ => d.skip(ctx, token)?,
                            }
                            Ok(())
                        },
                    )
                })?;
                Ok(values)
            },
        )
    }

    fn unlit(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<()> {
        self.object(ctx, token, |d, ctx, key, value| {
            d.ignored(ctx, scope, key, value)
        })
    }

    fn nonzero_mantissa(
        &self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
    ) -> DecodeResult<bool> {
        let mut mantissa = true;
        for chunk in self.bytes[token.start..token.end].chunks(crate::parser::BYTE_POLL_INTERVAL) {
            ctx.charge(ImportWorkClass::WorkUnits, chunk.len() as u64)?;
            for &byte in chunk {
                if matches!(byte, b'e' | b'E') {
                    mantissa = false;
                }
                if mantissa && matches!(byte, b'1'..=b'9') {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn strength_number(
        &self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
    ) -> DecodeResult<f32> {
        let value = self.number(ctx, token)?;
        if value < 0.0 {
            return Err(DecodeError::invalid(
                "glTF emissiveStrength must be nonnegative",
            ));
        }
        let narrowed = value as f32;
        if !narrowed.is_finite() || (value != 0.0 && narrowed == 0.0) {
            return Err(DecodeError::invalid(
                "glTF emissiveStrength exceeds the canonical F32 domain",
            ));
        }
        if value == 0.0 && self.nonzero_mantissa(ctx, token)? {
            return Err(DecodeError::invalid(
                "glTF emissiveStrength underflows the canonical F32 domain",
            ));
        }
        Ok(narrowed)
    }

    fn emissive_strength(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<f32> {
        let mut strength = 1.;
        self.object(ctx, token, |d, ctx, key, value| {
            if key.member == Some(SourceMember::EmissiveStrength) {
                strength = d.strength_number(ctx, value)?;
            } else {
                d.ignored(ctx, scope, key, value)?;
            }
            Ok(())
        })?;
        Ok(strength)
    }

    fn extension_float(
        &self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        unit: bool,
    ) -> DecodeResult<f32> {
        let value = self.number(ctx, token)?;
        if unit && !(0.0..=1.0).contains(&value) {
            return Err(DecodeError::invalid(
                "glTF material extension factor must be in [0,1]",
            ));
        }
        let narrowed = value as f32;
        if !narrowed.is_finite() || (value != 0.0 && narrowed == 0.0) {
            return Err(DecodeError::invalid(
                "glTF material extension number exceeds the canonical F32 domain",
            ));
        }
        if value == 0.0 && self.nonzero_mantissa(ctx, token)? {
            return Err(DecodeError::invalid(
                "glTF material extension number underflows the canonical F32 domain",
            ));
        }
        Ok(narrowed)
    }

    fn clearcoat(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<Clearcoat> {
        use SourceMember::*;
        use SourcePayloadSite as S;
        let mut row = Clearcoat {
            factor: 0.,
            roughness: 0.,
            texture: None,
            roughness_texture: None,
            normal_texture: None,
        };
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(ClearcoatFactor) => row.factor = d.extension_float(ctx, value, true)?,
                Some(ClearcoatRoughnessFactor) => {
                    row.roughness = d.extension_float(ctx, value, true)?
                }
                Some(ClearcoatTexture) => {
                    row.texture = Some(d.texture_info(
                        ctx,
                        value,
                        scope.at(S::ClearcoatTexture),
                        None,
                        false,
                    )?)
                }
                Some(ClearcoatRoughnessTexture) => {
                    row.roughness_texture = Some(d.texture_info(
                        ctx,
                        value,
                        scope.at(S::ClearcoatRoughnessTexture),
                        None,
                        false,
                    )?)
                }
                Some(ClearcoatNormalTexture) => {
                    row.normal_texture = Some(d.texture_info(
                        ctx,
                        value,
                        scope.at(S::ClearcoatNormalTexture),
                        Some(Scale),
                        true,
                    )?)
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(row)
    }

    fn sheen(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<Sheen> {
        use SourceMember::*;
        use SourcePayloadSite as S;
        let mut row = Sheen {
            color: [0.; 3],
            roughness: 0.,
            color_texture: None,
            roughness_texture: None,
        };
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(SheenColorFactor) => row.color = d.unit_color(ctx, value)?,
                Some(SheenRoughnessFactor) => {
                    row.roughness = d.extension_float(ctx, value, true)?
                }
                Some(SheenColorTexture) => {
                    row.color_texture = Some(d.texture_info(
                        ctx,
                        value,
                        scope.at(S::SheenColorTexture),
                        None,
                        false,
                    )?)
                }
                Some(SheenRoughnessTexture) => {
                    row.roughness_texture = Some(d.texture_info(
                        ctx,
                        value,
                        scope.at(S::SheenRoughnessTexture),
                        None,
                        false,
                    )?)
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(row)
    }

    fn unit_color(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
    ) -> DecodeResult<[f32; 3]> {
        self.kind(
            token,
            ValueKind::Array,
            "glTF sheenColorFactor requires an array",
        )?;
        let mut values = [0.; 3];
        let mut count = 0usize;
        loop {
            match self.reader.next(ctx)? {
                Some(Event::End(_)) => break,
                Some(Event::Value(value)) => {
                    if count < 3 {
                        values[count] = self.extension_float(ctx, value, true)?;
                    } else {
                        self.skip(ctx, value)?;
                    }
                    count = count.saturating_add(1);
                }
                _ => {
                    return Err(DecodeError::invalid(
                        "glTF sheen color reader state is inconsistent",
                    ));
                }
            }
        }
        if count != 3 {
            return Err(DecodeError::invalid(
                "glTF sheenColorFactor requires three components",
            ));
        }
        Ok(values)
    }

    fn transform(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<extensions::texture::TextureTransform> {
        use SourceMember::*;
        let mut row = extensions::texture::TextureTransform {
            offset: [0.; 2],
            rotation: 0.,
            scale: [1.; 2],
            tex_coord: None,
        };
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Offset) => row.offset = d.fixed(ctx, value)?,
                Some(Rotation) => row.rotation = d.float(ctx, value)?,
                Some(Scale) => row.scale = d.fixed(ctx, value)?,
                Some(TexCoord) => row.tex_coord = Some(d.id(ctx, value)?.0),
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(row)
    }

    fn light_reference(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<Index> {
        let mut light = None;
        self.object(ctx, token, |d, ctx, key, value| {
            if key.member == Some(SourceMember::Light) {
                light = Some(d.id(ctx, value)?);
            } else {
                d.ignored(ctx, scope, key, value)?;
            }
            Ok(())
        })?;
        Self::required(light, SourceMember::Light)
    }

    fn lights(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<List<'scope, Deferred<LightDeclaration<'scope>>>> {
        let mut lights = None;
        self.object(ctx, token, |d, ctx, key, value| {
            if key.member == Some(SourceMember::Lights) {
                lights = Some(d.list(ctx, value, |d, ctx, t, i| {
                    // Inventory shape is global; interpretation of each definition is selected.
                    d.kind(t, ValueKind::Object, "glTF schema field requires an object")?;
                    let scope = Scope::entity(SourceEntityKind::Light, None, i);
                    d.captured(ctx, t, |d, ctx, t| d.light(ctx, t, scope))
                })?);
            } else {
                d.ignored(ctx, scope, key, value)?;
            }
            Ok(())
        })?;
        let lights = Self::required(lights, SourceMember::Lights)?;
        if lights.is_empty() {
            return Err(DecodeError::invalid(
                "glTF punctual lights requires a nonempty lights array",
            ));
        }
        Ok(lights)
    }

    fn light_number(&self, ctx: &mut ParseContext<'scope, '_>, token: Token) -> DecodeResult<f64> {
        let value = self.number(ctx, token)?;
        if value == 0.0 && self.nonzero_mantissa(ctx, token)? {
            return Err(DecodeError::invalid(
                "glTF light number underflows the binary64 source domain",
            ));
        }
        Ok(value)
    }

    fn light_color(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
    ) -> DecodeResult<[f64; 3]> {
        self.kind(
            token,
            ValueKind::Array,
            "glTF light color requires an array",
        )?;
        let mut values = [0.; 3];
        let mut count = 0usize;
        loop {
            match self.reader.next(ctx)? {
                Some(Event::End(_)) => break,
                Some(Event::Value(value)) => {
                    if count < 3 {
                        values[count] = self.light_number(ctx, value)?;
                    } else {
                        self.skip(ctx, value)?;
                    }
                    count = count.saturating_add(1);
                }
                _ => {
                    return Err(DecodeError::invalid(
                        "glTF light color reader state is inconsistent",
                    ));
                }
            }
        }
        if count != 3 {
            return Err(DecodeError::invalid(
                "glTF light color requires three components",
            ));
        }
        Ok(values)
    }

    fn light(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<LightDeclaration<'scope>> {
        use SourceMember::*;
        let (mut name, mut kind, mut range, mut spot) = (None, None, None, None);
        let mut color = [1.; 3];
        let mut intensity = 1.;
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(Name) => name = Some(d.text_leaf(value)?),
                Some(Type) => kind = Some(d.text_leaf(value)?),
                Some(Color) => color = d.light_color(ctx, value)?,
                Some(Intensity) => intensity = d.light_number(ctx, value)?,
                Some(Range) => range = Some(d.light_number(ctx, value)?),
                Some(Spot) => {
                    spot = Some(d.light_spot(ctx, value, scope.at(SourcePayloadSite::LightSpot))?)
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(LightDeclaration {
            name,
            kind: Self::required(kind, Type)?,
            color,
            intensity,
            range,
            spot,
        })
    }

    fn light_spot(
        &mut self,
        ctx: &mut ParseContext<'scope, '_>,
        token: Token,
        scope: Scope,
    ) -> DecodeResult<LightSpot> {
        let mut inner_cone_angle = 0.;
        let mut outer_cone_angle = std::f64::consts::FRAC_PI_4;
        self.object(ctx, token, |d, ctx, key, value| {
            match key.member {
                Some(SourceMember::InnerConeAngle) => {
                    inner_cone_angle = d.light_number(ctx, value)?
                }
                Some(SourceMember::OuterConeAngle) => {
                    outer_cone_angle = d.light_number(ctx, value)?
                }
                _ => d.ignored(ctx, scope, key, value)?,
            }
            Ok(())
        })?;
        Ok(LightSpot {
            inner_cone_angle,
            outer_cone_angle,
        })
    }
}

fn extension_kind(member: Option<SourceMember>) -> SourceExtensionKind {
    match member {
        Some(SourceMember::KhrTextureTransform) => SourceExtensionKind::KhrTextureTransform,
        Some(SourceMember::KhrTextureBasisu) => SourceExtensionKind::KhrTextureBasisu,
        Some(SourceMember::KhrMaterialsUnlit) => SourceExtensionKind::KhrMaterialsUnlit,
        Some(SourceMember::KhrMaterialsEmissiveStrength) => {
            SourceExtensionKind::KhrMaterialsEmissiveStrength
        }
        Some(SourceMember::KhrMaterialsClearcoat) => SourceExtensionKind::KhrMaterialsClearcoat,
        Some(SourceMember::KhrMaterialsSheen) => SourceExtensionKind::KhrMaterialsSheen,
        Some(SourceMember::KhrLightsPunctual) => SourceExtensionKind::KhrLightsPunctual,
        Some(SourceMember::KhrAnimationPointer) => SourceExtensionKind::KhrAnimationPointer,
        _ => SourceExtensionKind::Other,
    }
}

fn transform_site(site: SourcePayloadSite) -> Option<SourcePayloadSite> {
    use SourcePayloadSite::*;
    Some(match site {
        BaseColorTexture => BaseColorTextureTransform,
        MetallicRoughnessTexture => MetallicRoughnessTextureTransform,
        NormalTexture => NormalTextureTransform,
        OcclusionTexture => OcclusionTextureTransform,
        EmissiveTexture => EmissiveTextureTransform,
        ClearcoatTexture => ClearcoatTextureTransform,
        ClearcoatRoughnessTexture => ClearcoatRoughnessTextureTransform,
        ClearcoatNormalTexture => ClearcoatNormalTextureTransform,
        SheenColorTexture => SheenColorTextureTransform,
        SheenRoughnessTexture => SheenRoughnessTextureTransform,
        _ => return None,
    })
}

pub(crate) fn parse_version(
    mut scalars: impl Iterator<Item = Result<u32, ()>>,
) -> Option<(u32, u32)> {
    const DOT: u32 = b'.' as u32;

    fn digits(scalars: &mut impl Iterator<Item = Result<u32, ()>>) -> Option<(u32, Option<u32>)> {
        let digit = |scalar: u32| {
            scalar
                .checked_sub(u32::from(b'0'))
                .filter(|&value| value < 10)
        };
        let mut value = digit(scalars.next()?.ok()?)?;
        for scalar in scalars {
            let scalar = scalar.ok()?;
            let Some(next) = digit(scalar) else {
                return Some((value, Some(scalar)));
            };
            value = value.checked_mul(10)?.checked_add(next)?;
            if value >= 1_000_000_000 {
                return None;
            }
        }
        Some((value, None))
    }

    let (major, Some(DOT)) = digits(&mut scalars)? else {
        return None;
    };
    let (minor, None) = digits(&mut scalars)? else {
        return None;
    };
    Some((major, minor))
}

pub(super) fn decode_text<'scope, 'session: 'scope>(
    ctx: &mut ParseContext<'session, '_>,
    token: TextToken<'scope>,
) -> ParseResult<Text<'scope>> {
    const CHUNK: usize = crate::parser::BYTE_POLL_INTERVAL;
    let bytes = token.content;
    let start = 0;
    let end = bytes.len();
    let invalid = |reason, ctx: &mut ParseContext<'session, '_>| {
        ctx.format_failure(GltfFailure::invalid_document(reason))
    };
    if !token.escaped {
        return Ok(Text::Borrowed(
            std::str::from_utf8(bytes).map_err(|_| invalid("invalid admitted string", ctx))?,
        ));
    }
    let mut scalars = DecodedScalars::new(bytes, start, end);
    let mut admitted = start;
    let mut decoded_len = 0usize;
    while scalars.position() < end {
        // A surrogate pair consumes at most 12 raw bytes and stays indivisible.
        if scalars.position().saturating_add(12).min(end) > admitted {
            let len = (end - admitted).min(CHUNK);
            ctx.charge(ImportWorkClass::WorkUnits, len as u64)?;
            admitted += len;
        }
        let scalar = scalars
            .next_scalar()
            .map_err(|()| invalid("invalid admitted escape", ctx))?
            .and_then(char::from_u32)
            .ok_or_else(|| invalid("invalid admitted scalar", ctx))?;
        decoded_len = decoded_len
            .checked_add(scalar.len_utf8())
            .ok_or_else(|| ctx.allocation_failure("gltf-document-escaped-string"))?;
    }
    // Admit the exact decoded capacity before the first owned byte.
    let mut decoded = ctx.string("gltf-document-escaped-string");
    ctx.reserve_string(&mut decoded, decoded_len)?;
    let mut scalars = DecodedScalars::new(bytes, start, end);
    let mut admitted = start;
    let mut buffer = [0_u8; CHUNK];
    let mut len = 0;
    while scalars.position() < end {
        if scalars.position().saturating_add(12).min(end) > admitted {
            let count = (end - admitted).min(CHUNK);
            ctx.charge(ImportWorkClass::WorkUnits, count as u64)?;
            admitted += count;
        }
        let scalar = scalars
            .next_scalar()
            .map_err(|()| invalid("invalid admitted escape", ctx))?
            .and_then(char::from_u32)
            .ok_or_else(|| invalid("invalid admitted scalar", ctx))?;
        let mut encoded = [0; 4];
        let text = scalar.encode_utf8(&mut encoded);
        if len + text.len() > buffer.len() {
            let text = std::str::from_utf8(&buffer[..len])
                .map_err(|_| invalid("invalid decoded string", ctx))?;
            ctx.append(&mut decoded, text)?;
            len = 0;
        }
        buffer[len..len + text.len()].copy_from_slice(text.as_bytes());
        len += text.len();
    }
    let text =
        std::str::from_utf8(&buffer[..len]).map_err(|_| invalid("invalid decoded string", ctx))?;
    ctx.append(&mut decoded, text)?;
    Ok(Text::Decoded(decoded))
}
