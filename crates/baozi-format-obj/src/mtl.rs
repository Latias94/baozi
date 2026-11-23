use crate::parser;
use crate::{ObjImportOptions, material_library_role};
use baozi_import::authoring::{
    Color, ColorInterpretation, ResourceIdentityLocalId, SamplerState, TextureAddressMode,
    TextureChannelSwizzle, TextureRole, TextureSourceKey, TextureStrength, TextureTransform, Vec2,
    Vec3,
};
use baozi_import::{
    ConformedTextInput, DependencyOrigin, DependencySnapshot, DiagnosticCode, DiagnosticSeverity,
    ImportProgressPhase, ImportWorkClass, MeteredOrderedMap, MeteredString, MeteredVec,
    ParseContext, ParseFailure, ParseResult, SourceScopeEntityKind, TextInputLine,
};
use std::cmp::Ordering;
use std::fmt;

use parser::{owned_string, usize_amount};

const INTERRUPTIBLE_WORK_CHUNK: usize = 64;
const MAX_NUMERIC_LITERAL_BYTES: usize = 128;

pub(crate) fn compare<T>(
    context: &mut ParseContext<'_, '_>,
    action: impl FnOnce() -> T,
) -> ParseResult<T> {
    context.charge(ImportWorkClass::WorkUnits, 1)?;
    Ok(action())
}

pub(crate) fn compare_str(
    context: &mut ParseContext<'_, '_>,
    left: &str,
    right: &str,
) -> ParseResult<Ordering> {
    let shared = left.len().min(right.len());
    for start in (0..shared).step_by(INTERRUPTIBLE_WORK_CHUNK) {
        let end = start.saturating_add(INTERRUPTIBLE_WORK_CHUNK).min(shared);
        context.charge(ImportWorkClass::WorkUnits, (end - start) as u64)?;
        match left.as_bytes()[start..end].cmp(&right.as_bytes()[start..end]) {
            Ordering::Equal => {}
            ordering => return Ok(ordering),
        }
    }
    compare(context, || left.len().cmp(&right.len()))
}

pub(crate) fn interruptible_sort_by<'session, 'inv: 'session, T>(
    context: &mut ParseContext<'session, 'inv>,
    values: &mut MeteredVec<'_, T>,
    mut compare: impl FnMut(&mut ParseContext<'session, 'inv>, &T, &T) -> ParseResult<Ordering>,
) -> ParseResult<()> {
    values.try_sort_unstable_by(|left, right| compare(context, left, right))
}

pub(crate) fn interruptible_dedup_by<'session, 'inv: 'session, T>(
    context: &mut ParseContext<'session, 'inv>,
    values: &mut MeteredVec<'_, T>,
    mut equivalent: impl FnMut(&mut ParseContext<'session, 'inv>, &T, &T) -> ParseResult<bool>,
) -> ParseResult<()> {
    let previous_len = values.len();
    let retained_len = values
        .try_partition_dedup_by(|previous, current| equivalent(context, previous, current))?;
    for_work_chunks(
        context,
        previous_len - retained_len,
        "obj-dedup-drop-work",
        |_, range| {
            values.truncate(values.len() - range.len());
            Ok(())
        },
    )
}

pub(crate) fn interruptible_binary_search_by<'session, 'inv: 'session, T>(
    context: &mut ParseContext<'session, 'inv>,
    values: &[T],
    mut compare: impl FnMut(&mut ParseContext<'session, 'inv>, &T) -> ParseResult<Ordering>,
) -> ParseResult<Option<usize>> {
    let mut left = 0;
    let mut right = values.len();
    while left < right {
        let middle = left + (right - left) / 2;
        match compare(context, &values[middle])? {
            Ordering::Less => left = middle + 1,
            Ordering::Greater => right = middle,
            Ordering::Equal => return Ok(Some(middle)),
        }
    }
    Ok(None)
}

pub(crate) fn for_work_chunks<'session, 'inv: 'session>(
    context: &mut ParseContext<'session, 'inv>,
    len: usize,
    resource: &'static str,
    mut visit: impl FnMut(&mut ParseContext<'session, 'inv>, std::ops::Range<usize>) -> ParseResult<()>,
) -> ParseResult<()> {
    for start in (0..len).step_by(INTERRUPTIBLE_WORK_CHUNK) {
        let end = start.saturating_add(INTERRUPTIBLE_WORK_CHUNK).min(len);
        let amount = usize_amount(context, end - start, resource)?;
        context.charge(ImportWorkClass::WorkUnits, amount)?;
        visit(context, start..end)?;
    }
    context.poll()
}

pub(crate) fn interruptible_str_eq(
    context: &mut ParseContext<'_, '_>,
    left: &str,
    right: &str,
    resource: &'static str,
) -> ParseResult<bool> {
    if left.len() != right.len() {
        return Ok(false);
    }
    let left = left.as_bytes();
    let right = right.as_bytes();
    // A differing first byte resolves the name without a full comparison batch.
    if left.first() != right.first() {
        context.charge(ImportWorkClass::WorkUnits, 1)?;
        return Ok(false);
    }
    for start in (0..left.len()).step_by(parser::SCAN_CHUNK_BYTES) {
        let end = start
            .saturating_add(parser::SCAN_CHUNK_BYTES)
            .min(left.len());
        context.charge(
            ImportWorkClass::WorkUnits,
            usize_amount(context, end - start, resource)?,
        )?;
        if left[start..end] != right[start..end] {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) struct MaterialLibrary<'session> {
    materials: MeteredVec<'session, ParsedMaterial<'session>>,
    origins: MeteredVec<'session, MaterialOrigin<'session>>,
}

pub(crate) struct ParsedMaterial<'session> {
    pub name: MeteredString<'session>,
    origin: usize,
    pub base_color: Color,
    pub ambient: Vec3,
    pub specular: Vec3,
    pub emissive: Color,
    pub metadata: ParsedMetadata<'session>,
    pub source: MaterialSource,
    pub textures: MeteredVec<'session, ParsedTexture<'session>>,
}

struct MaterialOrigin<'session> {
    dependency: DependencyOrigin<'session>,
    resource: ResourceIdentityLocalId,
}

#[derive(Clone, Copy)]
pub(crate) struct MaterialSource {
    pub resource: ResourceIdentityLocalId,
    pub line: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MapKind {
    Diffuse,
    Specular,
    Opacity,
    Height,
}

impl MapKind {
    fn from_keyword(keyword: &str) -> Option<Self> {
        match keyword {
            "map_Kd" => Some(Self::Diffuse),
            "map_Ks" => Some(Self::Specular),
            "map_d" => Some(Self::Opacity),
            "bump" | "map_bump" => Some(Self::Height),
            _ => None,
        }
    }

    pub(crate) const fn role(self) -> TextureRole {
        match self {
            Self::Diffuse => TextureRole::Diffuse,
            Self::Specular => TextureRole::Specular,
            Self::Opacity => TextureRole::Opacity,
            Self::Height => TextureRole::Height,
        }
    }

    pub(crate) const fn channels(self) -> TextureChannelSwizzle {
        match self {
            Self::Diffuse => TextureChannelSwizzle::RGBA,
            Self::Specular => TextureChannelSwizzle::RGB,
            Self::Opacity | Self::Height => TextureChannelSwizzle::RED,
        }
    }

    pub(crate) const fn interpretation(self) -> ColorInterpretation {
        match self {
            Self::Diffuse | Self::Specular => ColorInterpretation::SrgbColor,
            Self::Opacity | Self::Height => ColorInterpretation::Data,
        }
    }
}

pub(crate) struct ParsedTexture<'session> {
    pub reference: MeteredString<'session>,
    pub origin: usize,
    pub source: MaterialSource,
    pub kind: MapKind,
    pub source_key: TextureSourceKey,
    pub source_text: MeteredString<'session>,
    pub transform: TextureTransform,
    pub sampler: SamplerState,
    pub strength: TextureStrength,
}

impl ParsedTexture<'_> {
    pub(crate) fn metadata_key(&self) -> &'static str {
        match self.source_key.as_str() {
            "map_Kd" => "obj:map_kd",
            "map_Ks" => "obj:map_ks",
            "map_d" => "obj:map_d",
            "map_bump" => "obj:map_bump",
            _ => "obj:bump",
        }
    }
}

pub(crate) struct ParsedMetadata<'session> {
    entries: MeteredOrderedMap<'session, ParsedString<'session>, ParsedMetadataValue<'session>>,
}

struct ParsedString<'session>(MeteredString<'session>);

#[allow(
    clippy::large_enum_variant,
    reason = "text metadata keeps its admitted session buffer and lease together without a second allocation"
)]
pub(crate) enum ParsedMetadataValue<'session> {
    I64(i64),
    F64(f64),
    String(MeteredString<'session>),
}

impl PartialEq for ParsedString<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_str() == other.0.as_str()
    }
}

impl Eq for ParsedString<'_> {}

impl PartialOrd for ParsedString<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ParsedString<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.as_str().cmp(other.0.as_str())
    }
}

impl<'session> ParsedMaterial<'session> {
    fn new(
        context: &mut ParseContext<'session, '_>,
        name: MeteredString<'session>,
        origin: usize,
        source: MaterialSource,
    ) -> Self {
        Self {
            name,
            origin,
            base_color: Color::WHITE,
            ambient: Vec3::ZERO,
            specular: Vec3::ZERO,
            emissive: Color::linear_rgba(0.0, 0.0, 0.0, 1.0),
            metadata: ParsedMetadata {
                entries: context.ordered_map("obj-mtl-metadata-entries"),
            },
            source,
            textures: context.vec("obj-mtl-texture-bindings"),
        }
    }
}

impl ParsedMetadata<'_> {
    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &ParsedMetadataValue<'_>)> {
        self.entries
            .iter()
            .map(|(key, value)| (key.0.as_str(), value))
    }
}

pub(crate) fn load_libraries<'session>(
    context: &mut ParseContext<'session, '_>,
    options: &ObjImportOptions,
    mtllibs: &[MeteredString<'session>],
) -> ParseResult<MaterialLibrary<'session>> {
    let role = material_library_role();
    let mut library = MaterialLibrary {
        materials: context.vec("obj-mtl-materials"),
        origins: context.vec("obj-mtl-resource-origins"),
    };
    context.reserve(&mut library.origins, mtllibs.len())?;
    let origin_root = context.root_origin();
    for mtllib in mtllibs {
        let outcome = context.dependency(&origin_root, &role, mtllib.as_str())?;
        match outcome.into_result() {
            Ok(snapshot) => {
                let origin = library.origins.len();
                let resource = context.resource(&snapshot)?;
                library.origins.try_push_reserved(MaterialOrigin {
                    dependency: snapshot.origin(),
                    resource,
                })?;
                let raw_limit = context.limits().max_dependency_asset_bytes;
                parser::with_obj_dependency_text_limit(
                    context,
                    options,
                    snapshot.diagnostic_source(),
                    "obj-mtl-text",
                    raw_limit,
                    |context, text, recoveries| {
                        parse_mtl(context, &snapshot, text, recoveries, origin, &mut library)
                    },
                )?;
                drop(snapshot);
            }
            Err(evidence) => push_warning(
                context,
                None,
                "obj.mtl_unavailable",
                format_args!(
                    "optional material library '{}' is unavailable; owner={:?}, cache={:?}",
                    evidence.normalized_path(),
                    evidence.owner(),
                    evidence.cache_disposition()
                ),
            )?,
        }
    }
    finalize_materials(context, &mut library)?;
    Ok(library)
}

impl<'session> MaterialLibrary<'session> {
    pub(crate) fn find<'library>(
        &'library self,
        context: &mut ParseContext<'_, '_>,
        name: &str,
    ) -> ParseResult<Option<&'library ParsedMaterial<'session>>> {
        let index = interruptible_binary_search_by(
            context,
            self.materials.as_slice(),
            |work, material| compare_str(work, material.name.as_str(), name),
        )?;
        Ok(index.map(|index| &self.materials.as_slice()[index]))
    }

    pub(crate) fn origin(&self, index: usize) -> Option<&DependencyOrigin<'session>> {
        self.origins
            .as_slice()
            .get(index)
            .map(|origin| &origin.dependency)
    }
}

fn parse_mtl<'session>(
    context: &mut ParseContext<'session, '_>,
    snapshot: &DependencySnapshot<'_>,
    text: &ConformedTextInput<'session, '_>,
    recoveries: &mut baozi_import::TextInputRecoveryTracker<'_, 'session>,
    origin: usize,
    library: &mut MaterialLibrary<'session>,
) -> ParseResult<()> {
    let resource = library.origins.as_slice()[origin].resource;
    let mut current = None;
    let mut tokens = MtlTokenBuffer {
        values: context.vec("obj-mtl-tokens"),
        comment_start: None,
    };
    let mut lines = text.lines();
    while let Some(decoded_line) = lines.next(context)? {
        let line_number = u32::try_from(decoded_line.number())
            .map_err(|_| context.resource_limit_exceeded("line-count", u64::from(u32::MAX)))?;
        let raw_line = decoded_line.text();
        tokenize_mtl(context, &decoded_line, &mut tokens)?;
        let keyword = tokens.first().map(|token| token.text);
        let allowed_value = match keyword {
            Some("newmtl") => trailing_mtl_token_range(&tokens),
            Some(keyword) if MapKind::from_keyword(keyword).is_some() => {
                recovery_map_path_range(context, &tokens[1..])?
            }
            _ => None,
        };
        parser::authorize_line_recoveries(
            context,
            recoveries,
            &decoded_line,
            allowed_value,
            tokens.comment_start,
        )?;
        let Some(keyword) = keyword else {
            continue;
        };

        match keyword {
            "newmtl" => {
                flush_material(context, library, current.take())?;
                let name = trailing_text_after_keyword(raw_line, &tokens).unwrap_or_default();
                if name.is_empty() {
                    push_dependency_warning(
                        context,
                        snapshot,
                        Some((line_number, 1)),
                        "obj.mtl_empty_name",
                        format_args!("MTL newmtl has no material name"),
                    )?;
                } else if name.len() > parser::max_text_value_bytes(context) {
                    push_dependency_warning(
                        context,
                        snapshot,
                        Some((line_number, 1)),
                        "obj.mtl_name_limit",
                        format_args!("MTL material name exceeded max_string_bytes"),
                    )?;
                } else {
                    let name = owned_string(context, name, "obj-mtl-material-name")?;
                    current = Some(ParsedMaterial::new(
                        context,
                        name,
                        origin,
                        MaterialSource {
                            resource,
                            line: line_number,
                        },
                    ));
                }
            }
            "Kd" => {
                if let Some(material) = current.as_mut()
                    && let Some(color) = parse_color(context, snapshot, &tokens, line_number, "Kd")?
                {
                    material.base_color.r = color.r;
                    material.base_color.g = color.g;
                    material.base_color.b = color.b;
                }
            }
            "d" => {
                if let Some(material) = current.as_mut()
                    && let Some(alpha) = parse_scalar(context, snapshot, &tokens, line_number, "d")?
                {
                    material.base_color.a = alpha;
                }
            }
            "Tr" => {
                if let Some(material) = current.as_mut()
                    && let Some(transparency) =
                        parse_scalar(context, snapshot, &tokens, line_number, "Tr")?
                {
                    material.base_color.a = 1.0 - transparency;
                }
            }
            "Ke" => {
                if let Some(material) = current.as_mut()
                    && let Some(color) = parse_color(context, snapshot, &tokens, line_number, "Ke")?
                {
                    material.emissive = color;
                }
            }
            "Ns" | "Ni" => {
                if let Some(material) = current.as_mut()
                    && let Some(value) =
                        parse_scalar(context, snapshot, &tokens, line_number, keyword)?
                {
                    let metadata_key = if keyword == "Ns" { "obj:ns" } else { "obj:ni" };
                    insert_metadata(
                        context,
                        material,
                        metadata_key,
                        ParsedMetadataValue::F64(value as f64),
                    )?;
                }
            }
            "illum" => {
                if let Some(material) = current.as_mut()
                    && let Some(value) =
                        parse_i64(context, snapshot, &tokens, line_number, "illum")?
                {
                    insert_metadata(
                        context,
                        material,
                        "obj:illum",
                        ParsedMetadataValue::I64(value),
                    )?;
                }
            }
            "Ka" | "Ks" => {
                if let Some(material) = current.as_mut() {
                    let color = parse_legacy_color(context, &tokens, line_number)?;
                    let metadata_key = if keyword == "Ka" { "obj:ka" } else { "obj:ks" };
                    let value = owned_string(
                        context,
                        trailing_text_after_keyword(raw_line, &tokens).unwrap_or_default(),
                        "obj-mtl-color-source",
                    )?;
                    insert_metadata(
                        context,
                        material,
                        metadata_key,
                        ParsedMetadataValue::String(value),
                    )?;
                    let mut factor = Vec3::new(color.r, color.g, color.b);
                    if color.r < 0.0 || color.g < 0.0 || color.b < 0.0 {
                        record_material_loss(
                            context,
                            snapshot,
                            line_number,
                            tokens[0],
                            if keyword == "Ka" {
                                "obj.mtl_ambient_omitted"
                            } else {
                                "obj.mtl_specular_omitted"
                            },
                            "negative-legacy-factor",
                        )?;
                        factor = Vec3::ZERO;
                    }
                    if keyword == "Ka" {
                        material.ambient = factor;
                    } else {
                        material.specular = factor;
                    }
                }
            }
            keyword if MapKind::from_keyword(keyword).is_some() => {
                let kind = MapKind::from_keyword(keyword).expect("matched finite MTL map set");
                // Validate the complete option prefix before consulting omission authority.
                let arguments = parse_map_arguments(context, &tokens[1..], line_number)?;
                if let Some(material) = current.as_mut() {
                    let (transform, sampler) = map_texture_options(
                        context,
                        snapshot,
                        &tokens[1..],
                        &arguments,
                        line_number,
                        kind,
                    )?;
                    let path = &tokens[1 + arguments.path_index..];
                    match texture_path_from_tokens(context, raw_line, path)? {
                        TexturePathOutcome::Value(texture_path) => {
                            let source_text = owned_string(
                                context,
                                trailing_text_after_keyword(raw_line, &tokens).unwrap_or_default(),
                                "obj-mtl-map-source",
                            )?;
                            let source_key = TextureSourceKey::try_new(keyword).map_err(|_| {
                                context.format_failure(crate::ObjFailure::internal(
                                    "invalid-texture-source-key",
                                ))
                            })?;
                            let strength = TextureStrength::try_new(if kind == MapKind::Height {
                                arguments.bump_multiplier
                            } else {
                                1.0
                            })
                            .map_err(|_| {
                                context.format_failure(crate::ObjFailure::internal(
                                    "invalid-texture-strength",
                                ))
                            })?;
                            // The collection contains at most one binding per admitted role.
                            // Replacing a role moves its effective statement to the end.
                            material.textures.retain(|texture| texture.kind != kind);
                            context.push(
                                &mut material.textures,
                                ParsedTexture {
                                    reference: texture_path,
                                    origin,
                                    source: MaterialSource {
                                        resource,
                                        line: line_number,
                                    },
                                    kind,
                                    source_key,
                                    source_text,
                                    transform,
                                    sampler,
                                    strength,
                                },
                            )?;
                        }
                        TexturePathOutcome::TooLong => push_dependency_warning(
                            context,
                            snapshot,
                            Some((line_number, 1)),
                            "obj.mtl_texture_path_limit",
                            format_args!("MTL {keyword} texture path exceeded max_string_bytes"),
                        )?,
                    }
                }
            }
            keyword => push_dependency_warning(
                context,
                snapshot,
                Some((line_number, 1)),
                "obj.mtl_unknown_statement",
                format_args!("MTL statement '{keyword}' is not recognized"),
            )?,
        }
    }

    drop(tokens);
    flush_material(context, library, current)
}

fn flush_material<'session>(
    context: &mut ParseContext<'session, '_>,
    library: &mut MaterialLibrary<'session>,
    material: Option<ParsedMaterial<'session>>,
) -> ParseResult<()> {
    let Some(material) = material else {
        return Ok(());
    };
    context.push(&mut library.materials, material)
}

fn finalize_materials(
    context: &mut ParseContext<'_, '_>,
    library: &mut MaterialLibrary<'_>,
) -> ParseResult<()> {
    if library.materials.len() <= 1 {
        return Ok(());
    }

    interruptible_sort_by(
        context,
        &mut library.materials,
        |work, left, right| match compare_str(work, left.name.as_str(), right.name.as_str())? {
            Ordering::Equal => compare(work, || {
                left.origin
                    .cmp(&right.origin)
                    .then_with(|| right.source.line.cmp(&left.source.line))
            }),
            ordering => Ok(ordering),
        },
    )?;
    interruptible_dedup_by(
        context,
        &mut library.materials,
        |work, previous, current| {
            let duplicate = compare(work, || previous.origin == current.origin)?
                && compare_str(work, previous.name.as_str(), current.name.as_str())?
                    == Ordering::Equal;
            if duplicate {
                push_warning(
                    work,
                    None,
                    "obj.mtl_duplicate_material",
                    format_args!(
                        "MTL material '{}' was redefined within one library; using the last definition",
                        previous.name.as_str()
                    ),
                )?;
            }
            Ok(duplicate)
        },
    )?;
    // Library precedence is a search order, independent of redefinition within each file.
    interruptible_dedup_by(
        context,
        &mut library.materials,
        |work, previous, current| {
            Ok(
                compare_str(work, previous.name.as_str(), current.name.as_str())?
                    == Ordering::Equal,
            )
        },
    )
}

fn insert_metadata<'session>(
    context: &mut ParseContext<'session, '_>,
    material: &mut ParsedMaterial<'session>,
    key: &'static str,
    value: ParsedMetadataValue<'session>,
) -> ParseResult<()> {
    let key = ParsedString(owned_string(context, key, "obj-mtl-metadata-key")?);
    drop(context.insert(&mut material.metadata.entries, key, value)?);
    Ok(())
}

#[derive(Clone, Copy)]
struct MtlToken<'input> {
    text: &'input str,
    start: usize,
    end: usize,
    column: u32,
}

struct MtlTokenBuffer<'session, 'input> {
    values: MeteredVec<'session, MtlToken<'input>>,
    comment_start: Option<usize>,
}

impl<'input> std::ops::Deref for MtlTokenBuffer<'_, 'input> {
    type Target = [MtlToken<'input>];

    fn deref(&self) -> &Self::Target {
        self.values.as_slice()
    }
}

fn tokenize_mtl<'session, 'input>(
    context: &mut ParseContext<'session, '_>,
    decoded_line: &TextInputLine<'input, '_>,
    tokens: &mut MtlTokenBuffer<'session, 'input>,
) -> ParseResult<()> {
    tokens.values.truncate(0);
    let line = decoded_line.text();
    tokens.comment_start = parser::scan_token_ranges(
        context,
        decoded_line,
        "obj-mtl-token-scan-work",
        |context, start, end| {
            let maximum = context.limits().max_token_bytes;
            if end - start > maximum {
                context.poll()?;
                return Err(context.resource_limit_exceeded("token-bytes", maximum as u64));
            }
            let column = start
                .checked_add(1)
                .and_then(|column| u32::try_from(column).ok())
                .ok_or_else(|| context.resource_limit_exceeded("line-columns", u64::MAX))?;
            context.push(
                &mut tokens.values,
                MtlToken {
                    text: &line[start..end],
                    start,
                    end,
                    column,
                },
            )
        },
    )?;
    Ok(())
}

fn parse_color(
    context: &mut ParseContext<'_, '_>,
    snapshot: &DependencySnapshot<'_>,
    tokens: &[MtlToken<'_>],
    line_number: u32,
    keyword: &str,
) -> ParseResult<Option<Color>> {
    let (minimum, required) = if keyword == "Kd" {
        (2, "one")
    } else {
        (4, "three")
    };
    if tokens.len() < minimum {
        push_dependency_warning(
            context,
            snapshot,
            Some((line_number, 1)),
            "obj.mtl_bad_color",
            format_args!("MTL {keyword} requires at least {required} color component(s)"),
        )?;
        return Ok(None);
    }
    match decode_rgb(tokens[1], &tokens[2..], |token| parse_mtl_float(token.text)) {
        Ok(color) => Ok(Some(color)),
        Err(error) => {
            warn_mtl_float(context, snapshot, line_number, keyword, error)?;
            Ok(None)
        }
    }
}

fn parse_scalar(
    context: &mut ParseContext<'_, '_>,
    snapshot: &DependencySnapshot<'_>,
    tokens: &[MtlToken<'_>],
    line_number: u32,
    keyword: &str,
) -> ParseResult<Option<f32>> {
    if tokens.len() < 2 {
        push_dependency_warning(
            context,
            snapshot,
            Some((line_number, 1)),
            "obj.mtl_bad_scalar",
            format_args!("MTL {keyword} requires one value"),
        )?;
        return Ok(None);
    }
    parse_f32_warning(context, snapshot, tokens[1].text, line_number, keyword)
}

fn parse_i64(
    context: &mut ParseContext<'_, '_>,
    snapshot: &DependencySnapshot<'_>,
    tokens: &[MtlToken<'_>],
    line_number: u32,
    keyword: &str,
) -> ParseResult<Option<i64>> {
    if tokens.len() < 2 {
        push_dependency_warning(
            context,
            snapshot,
            Some((line_number, 1)),
            "obj.mtl_bad_integer",
            format_args!("MTL {keyword} requires one integer"),
        )?;
        return Ok(None);
    }
    if tokens[1].text.len() > MAX_NUMERIC_LITERAL_BYTES {
        push_dependency_warning(
            context,
            snapshot,
            Some((line_number, 1)),
            "obj.mtl_bad_integer",
            format_args!("MTL {keyword} integer is too long"),
        )?;
        return Ok(None);
    }
    match tokens[1].text.parse::<i64>() {
        Ok(value) => Ok(Some(value)),
        Err(_) => {
            push_dependency_warning(
                context,
                snapshot,
                Some((line_number, 1)),
                "obj.mtl_bad_integer",
                format_args!("invalid MTL {keyword} integer"),
            )?;
            Ok(None)
        }
    }
}

fn parse_legacy_color(
    context: &mut ParseContext<'_, '_>,
    tokens: &[MtlToken<'_>],
    line_number: u32,
) -> ParseResult<Color> {
    if !(2..=4).contains(&tokens.len()) {
        return Err(map_syntax_failure(
            context,
            tokens[0],
            line_number,
            "legacy-color-component-count",
        ));
    }
    decode_rgb(tokens[1], &tokens[2..], |token| {
        parse_required_map_number(context, token, line_number)
    })
}

fn decode_rgb<'input, Error>(
    first: MtlToken<'input>,
    remaining: &[MtlToken<'input>],
    mut parse: impl FnMut(MtlToken<'input>) -> Result<f32, Error>,
) -> Result<Color, Error> {
    let red = parse(first)?;
    let green = remaining
        .first()
        .copied()
        .map(&mut parse)
        .transpose()?
        .unwrap_or(red);
    let blue = remaining
        .get(1)
        .copied()
        .map(parse)
        .transpose()?
        .unwrap_or(red);
    Ok(Color::linear_rgba(red, green, blue, 1.0))
}

enum MtlFloatError {
    TooLong,
    Invalid,
    NonFinite,
}

fn parse_mtl_float(text: &str) -> Result<f32, MtlFloatError> {
    if text.len() > MAX_NUMERIC_LITERAL_BYTES {
        return Err(MtlFloatError::TooLong);
    }
    let value = text.parse::<f32>().map_err(|_| MtlFloatError::Invalid)?;
    if !value.is_finite() {
        return Err(MtlFloatError::NonFinite);
    }
    Ok(value)
}

fn parse_f32_warning(
    context: &mut ParseContext<'_, '_>,
    snapshot: &DependencySnapshot<'_>,
    text: &str,
    line_number: u32,
    keyword: &str,
) -> ParseResult<Option<f32>> {
    match parse_mtl_float(text) {
        Ok(value) => Ok(Some(value)),
        Err(error) => {
            warn_mtl_float(context, snapshot, line_number, keyword, error)?;
            Ok(None)
        }
    }
}

fn warn_mtl_float(
    context: &mut ParseContext<'_, '_>,
    snapshot: &DependencySnapshot<'_>,
    line_number: u32,
    keyword: &str,
    error: MtlFloatError,
) -> ParseResult<()> {
    let reason = match error {
        MtlFloatError::TooLong => "too long",
        MtlFloatError::Invalid => "invalid",
        MtlFloatError::NonFinite => "non-finite",
    };
    push_dependency_warning(
        context,
        snapshot,
        Some((line_number, 1)),
        "obj.mtl_bad_float",
        format_args!("MTL {keyword} float is {reason}"),
    )
}

struct MapArguments {
    offset: [f32; 3],
    scale: [f32; 3],
    clamp: bool,
    bump_multiplier: f32,
    offset_index: Option<usize>,
    scale_index: Option<usize>,
    path_index: usize,
}

fn parse_map_arguments(
    context: &mut ParseContext<'_, '_>,
    tokens: &[MtlToken<'_>],
    line_number: u32,
) -> ParseResult<MapArguments> {
    let mut arguments = MapArguments {
        offset: [0.0; 3],
        scale: [1.0; 3],
        clamp: false,
        bump_multiplier: 1.0,
        offset_index: None,
        scale_index: None,
        path_index: 0,
    };
    let mut index = 0;
    while let Some(option) = tokens.get(index).copied() {
        context.poll()?;
        // A stray negative number is an extra operand, not an unknown map option.
        // Numeric filenames can be disambiguated with a prefix such as ./.
        if option.text.parse::<f32>().is_ok() {
            return Err(map_syntax_failure(
                context,
                option,
                line_number,
                "unexpected-numeric-operand",
            ));
        }
        if !option.text.starts_with('-') {
            arguments.path_index = index;
            return Ok(arguments);
        }
        let following = &tokens[index + 1..];
        let consumed = match option.text {
            "-o" | "-s" | "-t" | "-mm" | "-bm" | "-boost" => {
                let (minimum, maximum) = match option.text {
                    "-o" | "-s" | "-t" => (1, 3),
                    "-mm" => (2, 2),
                    _ => (1, 1),
                };
                if following.len() < minimum {
                    return Err(map_syntax_failure(
                        context,
                        option,
                        line_number,
                        "missing-option-operand",
                    ));
                }
                let mut values = if option.text == "-s" {
                    [1.0; 3]
                } else {
                    [0.0; 3]
                };
                let count = numeric_option_arity(following, maximum).max(minimum);
                for (value, token) in values.iter_mut().zip(following).take(count) {
                    *value = parse_required_map_number(context, *token, line_number)?;
                }
                match option.text {
                    "-o" => {
                        arguments.offset = values;
                        arguments.offset_index = Some(index);
                    }
                    "-s" => {
                        arguments.scale = values;
                        arguments.scale_index = Some(index);
                    }
                    "-bm" => arguments.bump_multiplier = values[0],
                    "-boost" if values[0] < 0.0 => {
                        return Err(map_syntax_failure(
                            context,
                            option,
                            line_number,
                            "negative-boost",
                        ));
                    }
                    _ => {}
                }
                count
            }
            "-clamp" | "-type" | "-texres" => {
                let operand = following.first().copied().ok_or_else(|| {
                    map_syntax_failure(context, option, line_number, "missing-option-operand")
                })?;
                let valid = match option.text {
                    "-clamp" => {
                        arguments.clamp = operand.text == "on";
                        matches!(operand.text, "on" | "off")
                    }
                    "-type" => matches!(
                        operand.text,
                        "sphere"
                            | "cube_top"
                            | "cube_bottom"
                            | "cube_front"
                            | "cube_back"
                            | "cube_left"
                            | "cube_right"
                    ),
                    "-texres" => {
                        enforce_map_numeric_limit(context, operand.text)?;
                        operand.text.parse::<u32>().is_ok_and(|value| value > 0)
                    }
                    _ => false,
                };
                if !valid {
                    return Err(map_syntax_failure(
                        context,
                        operand,
                        line_number,
                        "invalid-option-operand",
                    ));
                }
                1
            }
            _ => {
                // Unknown options retain the existing warning-only, one-operand profile.
                // The finite recognized branch list below is governed by semantic loss.
                if following
                    .first()
                    .is_none_or(|token| token.text.starts_with('-'))
                {
                    return Err(map_syntax_failure(
                        context,
                        option,
                        line_number,
                        "missing-option-operand",
                    ));
                }
                1
            }
        };
        index += 1 + consumed;
    }
    Err(context.format_failure(crate::ObjFailure::statement(
        "mtl-material",
        "missing-texture-path",
        line_number,
        1,
    )))
}

fn enforce_map_numeric_limit(context: &mut ParseContext<'_, '_>, text: &str) -> ParseResult<()> {
    context.enforce_resource_limit(
        "obj-mtl-number-bytes",
        usize_amount(context, text.len(), "obj-mtl-number-bytes")?,
        MAX_NUMERIC_LITERAL_BYTES as u64,
    )
}

fn parse_required_map_number(
    context: &mut ParseContext<'_, '_>,
    token: MtlToken<'_>,
    line_number: u32,
) -> ParseResult<f32> {
    enforce_map_numeric_limit(context, token.text)?;
    let value = token
        .text
        .parse::<f32>()
        .map_err(|_| map_syntax_failure(context, token, line_number, "invalid-numeric-operand"))?;
    if !value.is_finite() {
        return Err(map_syntax_failure(
            context,
            token,
            line_number,
            "non-finite-numeric-operand",
        ));
    }
    Ok(value)
}

fn map_syntax_failure(
    context: &mut ParseContext<'_, '_>,
    token: MtlToken<'_>,
    line_number: u32,
    reason: &'static str,
) -> ParseFailure {
    context.format_failure(crate::ObjFailure::statement(
        "mtl-material",
        reason,
        line_number,
        token.column,
    ))
}

fn map_texture_options(
    context: &mut ParseContext<'_, '_>,
    snapshot: &DependencySnapshot<'_>,
    tokens: &[MtlToken<'_>],
    arguments: &MapArguments,
    line_number: u32,
    kind: MapKind,
) -> ParseResult<(TextureTransform, SamplerState)> {
    let mut index = 0;
    while index < arguments.path_index {
        context.poll()?;
        let option = tokens[index];
        let code = match option.text {
            "-t" => Some("obj.mtl_texture_turbulence_omitted"),
            "-mm" => Some("obj.mtl_texture_range_omitted"),
            "-bm" if kind != MapKind::Height => Some("obj.mtl_texture_bump_multiplier_omitted"),
            "-boost" => Some("obj.mtl_texture_boost_omitted"),
            "-type" => Some("obj.mtl_texture_type_omitted"),
            "-texres" => Some("obj.mtl_texture_resolution_omitted"),
            _ => None,
        };
        if let Some(code) = code {
            record_material_loss(
                context,
                snapshot,
                line_number,
                option,
                code,
                "unsupported-option",
            )?;
        } else if !is_known_map_option(option.text) {
            push_dependency_warning(
                context,
                snapshot,
                Some((line_number, option.column)),
                "obj.mtl_unsupported_texture_option",
                format_args!("MTL texture option '{}' is not supported", option.text),
            )?;
        }
        index += 1 + map_option_arity(option.text, &tokens[index + 1..]);
    }

    for (nonneutral, option_index, code) in [
        (
            arguments.offset[2] != 0.0,
            arguments.offset_index,
            "obj.mtl_texture_offset_w_omitted",
        ),
        (
            arguments.scale[2] != 1.0,
            arguments.scale_index,
            "obj.mtl_texture_scale_w_omitted",
        ),
    ] {
        if nonneutral && let Some(index) = option_index {
            record_material_loss(
                context,
                snapshot,
                line_number,
                tokens[index],
                code,
                "nonrepresentable-third-component",
            )?;
        }
    }

    // Baozi OBJ/MTL UV Sampling Profile: q = offset + scale * p. Retain authored UV
    // components directly; the original manual does not uniquely specify this equation.
    let scale = Vec2::new(arguments.scale[0], arguments.scale[1]);
    let offset = Vec2::new(arguments.offset[0], arguments.offset[1]);
    let transform = TextureTransform::try_new(offset, 0.0, scale).map_err(|_| {
        context.format_failure(crate::ObjFailure::internal("invalid-texture-transform"))
    })?;
    let default = SamplerState::CANONICAL_DEFAULT;
    let address = if arguments.clamp {
        // The manual leaves the underlying material unchanged outside the single map copy.
        TextureAddressMode::Decal
    } else {
        TextureAddressMode::Repeat
    };
    let sampler = SamplerState::new(
        default.minification(),
        default.magnification(),
        default.mipmap(),
        address,
        address,
        default.address_w(),
    );
    Ok((transform, sampler))
}

fn record_material_loss(
    context: &mut ParseContext<'_, '_>,
    snapshot: &DependencySnapshot<'_>,
    line_number: u32,
    token: MtlToken<'_>,
    code: &'static str,
    reason: &'static str,
) -> ParseResult<()> {
    let source = snapshot.diagnostic_source();
    let path = owned_format(
        context,
        format_args!(
            "/dependencies/{}/records/{line_number}/{}",
            source.path().as_str(),
            token.text,
        ),
    )?;
    let code = DiagnosticCode::new(code).expect("static OBJ diagnostic code must be valid");
    context.record_source_semantic_loss(
        code,
        SourceScopeEntityKind::Material,
        path.as_str(),
        |details| {
            details.string("dependency", source.path().as_str());
            details.unsigned("line", u64::from(line_number));
            details.unsigned("column", u64::from(token.column));
            details.string("option", token.text);
            details.string("reason", reason);
        },
        format_args!(
            "MTL '{}' at line {line_number} has unrepresented '{}' semantics ({reason}); omission requires explicit source semantic loss authorization",
            source.path().as_str(), token.text,
        ),
    )
}

fn texture_path_from_tokens<'session>(
    context: &mut ParseContext<'session, '_>,
    raw_line: &str,
    tokens: &[MtlToken<'_>],
) -> ParseResult<TexturePathOutcome<'session>> {
    let first = tokens.first().ok_or_else(|| {
        context.format_failure(crate::ObjFailure::internal("missing-map-path-token"))
    })?;
    let last = tokens.last().ok_or_else(|| {
        context.format_failure(crate::ObjFailure::internal("missing-map-path-token"))
    })?;
    let path = &raw_line[first.start..last.end];
    if path.len() > parser::max_text_value_bytes(context) {
        return Ok(TexturePathOutcome::TooLong);
    }
    owned_string(context, path, "obj-mtl-texture-path").map(TexturePathOutcome::Value)
}

#[allow(
    clippy::large_enum_variant,
    reason = "the metered string retains its reservation inline; boxing would add unmetered allocation"
)]
enum TexturePathOutcome<'session> {
    TooLong,
    Value(MeteredString<'session>),
}

fn owned_format<'session>(
    context: &mut ParseContext<'session, '_>,
    arguments: fmt::Arguments<'_>,
) -> ParseResult<MeteredString<'session>> {
    use fmt::Write as _;

    let mut counter = FormatByteCounter::default();
    counter
        .write_fmt(arguments)
        .map_err(|_| context.allocation_failure("obj-mtl-formatted-string-length"))?;
    parser::enforce_text_value_limit(context, counter.bytes, "obj-mtl-formatted-string-bytes")?;
    let amount = usize_amount(context, counter.bytes, "obj-mtl-formatted-string-bytes")?;
    context.charge(ImportWorkClass::WorkUnits, amount)?;
    let mut output = context.string("obj-mtl-formatted-string");
    context.reserve_string(&mut output, counter.bytes)?;
    context.write_fmt(&mut output, arguments)?;
    Ok(output)
}

#[derive(Default)]
struct FormatByteCounter {
    bytes: usize,
}

impl fmt::Write for FormatByteCounter {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        self.bytes = self.bytes.checked_add(value.len()).ok_or(fmt::Error)?;
        Ok(())
    }
}

fn is_known_map_option(option: &str) -> bool {
    matches!(
        option,
        "-s" | "-o" | "-t" | "-mm" | "-bm" | "-boost" | "-clamp" | "-type" | "-texres"
    )
}

fn map_option_arity(option: &str, following: &[MtlToken<'_>]) -> usize {
    match option {
        "-s" | "-o" | "-t" => numeric_option_arity(following, 3),
        "-mm" => numeric_option_arity(following, 2),
        "-bm" | "-boost" | "-clamp" | "-type" | "-texres" => 1,
        _ => 1,
    }
}

fn numeric_option_arity(tokens: &[MtlToken<'_>], max: usize) -> usize {
    tokens
        .iter()
        .take(max)
        .take_while(|token| {
            token.text.len() <= MAX_NUMERIC_LITERAL_BYTES && token.text.parse::<f32>().is_ok()
        })
        .count()
}

fn trailing_text_after_keyword<'line>(
    line: &'line str,
    tokens: &[MtlToken<'line>],
) -> Option<&'line str> {
    let first_value = tokens.get(1)?;
    let last_value = tokens.last()?;
    line.get(first_value.start..last_value.end)
}

fn trailing_mtl_token_range(tokens: &[MtlToken<'_>]) -> Option<std::ops::Range<usize>> {
    let first_value = tokens.get(1)?;
    let last_value = tokens.last()?;
    Some(first_value.start..last_value.end)
}

fn recovery_map_path_range(
    context: &mut ParseContext<'_, '_>,
    tokens: &[MtlToken<'_>],
) -> ParseResult<Option<std::ops::Range<usize>>> {
    let mut index = 0usize;
    while let Some(token) = tokens.get(index) {
        context.poll()?;
        if !token.text.starts_with('-') {
            let last = tokens.last().ok_or_else(|| {
                context.format_failure(crate::ObjFailure::internal("missing-map-path-token"))
            })?;
            return Ok(Some(token.start..last.end));
        }

        let following = tokens.get(index + 1..).unwrap_or_default();
        let consumed = match map_option_recovery_arity(token.text) {
            MapOptionRecoveryArity::Numeric { minimum, maximum } => {
                if following.len() < minimum
                    || following.iter().take(minimum).any(|value| {
                        value.text.len() > MAX_NUMERIC_LITERAL_BYTES
                            || value.text.parse::<f32>().is_err()
                    })
                {
                    return Ok(None);
                }
                numeric_option_arity(following, maximum).max(minimum)
            }
            MapOptionRecoveryArity::Opaque(count) => {
                if following.len() < count {
                    return Ok(None);
                }
                count
            }
        };
        index = index
            .checked_add(1)
            .and_then(|value| value.checked_add(consumed))
            .ok_or_else(|| context.allocation_failure("obj-mtl-map-option-index"))?;
    }
    Ok(None)
}

enum MapOptionRecoveryArity {
    Numeric { minimum: usize, maximum: usize },
    Opaque(usize),
}

fn map_option_recovery_arity(option: &str) -> MapOptionRecoveryArity {
    match option {
        "-s" | "-o" | "-t" => MapOptionRecoveryArity::Numeric {
            minimum: 1,
            maximum: 3,
        },
        "-mm" => MapOptionRecoveryArity::Numeric {
            minimum: 2,
            maximum: 2,
        },
        "-bm" | "-boost" | "-texres" => MapOptionRecoveryArity::Numeric {
            minimum: 1,
            maximum: 1,
        },
        _ => MapOptionRecoveryArity::Opaque(1),
    }
}

pub(crate) fn push_warning(
    context: &mut ParseContext<'_, '_>,
    location: Option<(u32, u32)>,
    code: &'static str,
    message: fmt::Arguments<'_>,
) -> ParseResult<()> {
    let code = DiagnosticCode::new(code).expect("static OBJ diagnostic code must be valid");
    match location {
        Some((line, column)) => context.emit_diagnostic(
            DiagnosticSeverity::Warning,
            code,
            format_args!("line {line}, column {column}: {message}"),
        ),
        None => context.emit_diagnostic(DiagnosticSeverity::Warning, code, message),
    }
}

fn push_dependency_warning(
    context: &mut ParseContext<'_, '_>,
    snapshot: &DependencySnapshot<'_>,
    location: Option<(u32, u32)>,
    code: &'static str,
    message: fmt::Arguments<'_>,
) -> ParseResult<()> {
    let code = DiagnosticCode::new(code).expect("static OBJ diagnostic code must be valid");
    match location {
        Some((line, column)) => context.emit_diagnostic_with(
            DiagnosticSeverity::Warning,
            code,
            ImportProgressPhase::Decode,
            snapshot.diagnostic_source(),
            None,
            None,
            |_| {},
            format_args!("line {line}, column {column}: {message}"),
        ),
        None => context.emit_diagnostic_with(
            DiagnosticSeverity::Warning,
            code,
            ImportProgressPhase::Decode,
            snapshot.diagnostic_source(),
            None,
            None,
            |_| {},
            message,
        ),
    }
}

#[cfg(test)]
#[path = "comparison_tests.rs"]
mod comparison_tests;
