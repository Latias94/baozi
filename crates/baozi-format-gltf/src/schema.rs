mod alternate_metadata;

use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap, HashSet},
    fmt,
};

use baozi_core::{MetadataMap, MetadataValue};
use baozi_import::{
    CancellationToken, ImportError, ImportErrorKind, ImportMode, SharedByteBudget, try_reserve,
};
use serde::{
    Deserialize, Deserializer,
    de::{self, DeserializeSeed},
};
use serde_json::value::RawValue;

pub(crate) use alternate_metadata::texture_alternate_metadata;

use crate::{
    accessor::Accessor,
    extensions::{GltfExtensionHost, GltfExtensionSite, ImportExtensions, PendingExtension},
    integer,
    materials::{RawMaterial, RawSampler, RawTexture},
    mesh::RawMesh,
    scene::{RawAnimation, RawCamera, RawNode, RawScene, RawSkin},
};

pub(crate) type Extensions = HashMap<String, Box<RawValue>>;

pub(crate) const BASISU: &str = "KHR_texture_basisu";
pub(crate) const WEBP: &str = "EXT_texture_webp";

pub(crate) fn has_gltf_asset(header: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Version {
        version: String,
    }

    struct Probe<'a>(&'a mut bool);
    impl<'de> de::Visitor<'de> for Probe<'_> {
        type Value = ();

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a glTF document")
        }

        fn visit_map<M: de::MapAccess<'de>>(self, mut entries: M) -> Result<(), M::Error> {
            while let Some(key) = entries.next_key::<String>()? {
                if key == "asset" {
                    *self.0 = entries.next_value::<Version>()?.version == "2.0";
                    break;
                }
                entries.next_value::<de::IgnoredAny>()?;
            }
            Ok(())
        }
    }

    let mut matched = false;
    let _ = serde_json::Deserializer::from_slice(header).deserialize_map(Probe(&mut matched));
    matched
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Document {
    pub asset: AssetInfo,
    #[serde(default, deserialize_with = "integer::optional")]
    pub scene: Option<usize>,
    #[serde(default, deserialize_with = "optional_vec")]
    pub scenes: Vec<RawScene>,
    #[serde(default, deserialize_with = "optional_vec")]
    pub nodes: Vec<RawNode>,
    #[serde(default, deserialize_with = "optional_vec")]
    pub meshes: Vec<RawMesh>,
    #[serde(default, deserialize_with = "optional_vec")]
    pub skins: Vec<RawSkin>,
    #[serde(default, deserialize_with = "optional_vec")]
    pub animations: Vec<RawAnimation>,
    #[serde(default, deserialize_with = "optional_vec")]
    pub cameras: Vec<RawCamera>,
    #[serde(default, deserialize_with = "optional_vec")]
    pub accessors: Vec<Accessor>,
    #[serde(default, deserialize_with = "optional_vec")]
    pub buffer_views: Vec<BufferView>,
    #[serde(default, deserialize_with = "optional_vec")]
    pub buffers: Vec<RawBuffer>,
    #[serde(default, deserialize_with = "optional_vec")]
    pub images: Vec<RawImage>,
    #[serde(default, deserialize_with = "optional_vec")]
    pub materials: Vec<RawMaterial>,
    #[serde(default, deserialize_with = "optional_vec")]
    pub samplers: Vec<RawSampler>,
    #[serde(default, deserialize_with = "optional_vec")]
    pub textures: Vec<RawTexture>,
    pub extensions_used: Option<Vec<String>>,
    pub extensions_required: Option<Vec<String>>,
    pub extensions: Option<Extensions>,
    pub extras: Option<Box<RawValue>>,
    #[serde(skip)]
    pub registered_extensions: ImportExtensions,
}

fn optional_vec<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<Vec<T>, D::Error> {
    Ok(Option::<Vec<T>>::deserialize(input)?.unwrap_or_default())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AssetInfo {
    pub version: String,
    pub min_version: Option<String>,
    pub generator: Option<String>,
    pub copyright: Option<String>,
    pub extras: Option<Box<RawValue>>,
    pub extensions: Option<Extensions>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawBuffer {
    #[serde(deserialize_with = "integer::deserialize")]
    pub byte_length: usize,
    pub uri: Option<String>,
    #[cfg(feature = "meshopt")]
    pub extensions: Option<Extensions>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BufferView {
    #[serde(deserialize_with = "integer::deserialize")]
    pub buffer: usize,
    #[serde(default, deserialize_with = "integer::optional")]
    pub byte_offset: Option<usize>,
    #[serde(deserialize_with = "integer::deserialize")]
    pub byte_length: usize,
    #[serde(default, deserialize_with = "integer::optional")]
    pub byte_stride: Option<usize>,
    #[cfg(feature = "meshopt")]
    pub extensions: Option<Extensions>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawImage {
    pub name: Option<String>,
    pub uri: Option<String>,
    #[serde(default, deserialize_with = "integer::optional")]
    pub buffer_view: Option<usize>,
    pub mime_type: Option<String>,
    pub extensions: Option<Extensions>,
    pub extras: Option<Box<RawValue>>,
}

enum SupportedExtension {
    DeclarationOnly,
    PunctualLights,
    TextureTransform,
    TextureSource,
    Meshopt,
    Node,
    Variants,
    Draco,
    Root,
    Material(&'static str, &'static [&'static str]),
}

const MATERIAL_EXTENSIONS: &[(&str, &[&str])] = &[
    #[cfg(feature = "vrm")]
    (
        "VRMC_materials_mtoon",
        &[
            "shadeMultiplyTexture",
            "shadingShiftTexture",
            "matcapTexture",
            "rimMultiplyTexture",
            "outlineWidthMultiplyTexture",
            "uvAnimationMaskTexture",
        ],
    ),
    ("KHR_materials_unlit", &[]),
    ("KHR_materials_emissive_strength", &[]),
    ("KHR_materials_ior", &[]),
    (
        "KHR_materials_clearcoat",
        &[
            "clearcoatTexture",
            "clearcoatRoughnessTexture",
            "clearcoatNormalTexture",
        ],
    ),
    (
        "KHR_materials_sheen",
        &["sheenColorTexture", "sheenRoughnessTexture"],
    ),
    (
        "KHR_materials_specular",
        &["specularTexture", "specularColorTexture"],
    ),
    ("KHR_materials_transmission", &["transmissionTexture"]),
    ("KHR_materials_volume", &["thicknessTexture"]),
    ("KHR_materials_anisotropy", &["anisotropyTexture"]),
    (
        "KHR_materials_iridescence",
        &["iridescenceTexture", "iridescenceThicknessTexture"],
    ),
    (
        "KHR_materials_pbrSpecularGlossiness",
        &["diffuseTexture", "specularGlossinessTexture"],
    ),
];

impl SupportedExtension {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "KHR_mesh_quantization" => Self::DeclarationOnly,
            "KHR_lights_punctual" => Self::PunctualLights,
            "KHR_texture_transform" => Self::TextureTransform,
            BASISU | WEBP => Self::TextureSource,
            "EXT_meshopt_compression" => Self::Meshopt,
            "EXT_mesh_gpu_instancing" => Self::Node,
            "VRMC_node_constraint" if cfg!(feature = "vrm") => Self::Node,
            crate::variants::NAME => Self::Variants,
            crate::draco::EXTENSION => Self::Draco,
            "VRMC_vrm" | "VRMC_springBone" if cfg!(feature = "vrm") => Self::Root,
            _ => {
                let &(name, fields) = MATERIAL_EXTENSIONS.iter().find(|&&(key, _)| key == name)?;
                Self::Material(name, fields)
            }
        })
    }

    fn host_problem(self, host: ExtensionHost) -> Option<&'static str> {
        use ExtensionHost::Entity;
        use GltfExtensionHost::*;
        match (self, host) {
            (Self::PunctualLights, Entity(Document | Node))
            | (Self::TextureTransform, Entity(TextureInfo))
            | (Self::TextureSource, Entity(Texture))
            | (Self::Meshopt, ExtensionHost::Buffer | ExtensionHost::BufferView)
            | (Self::Node, Entity(Node))
            | (Self::Variants, Entity(Document | Primitive))
            | (Self::Draco, Entity(Primitive))
            | (Self::Root, Entity(Document))
            | (Self::Material(..), Entity(Material)) => None,
            (Self::DeclarationOnly, _) => Some("only valid in the extension declaration lists"),
            (Self::PunctualLights, _) => Some("expected the document root or a node"),
            (Self::TextureTransform, _) => Some("expected a textureInfo object"),
            (Self::TextureSource, _) => Some("expected a texture object"),
            (Self::Meshopt, _) => Some("expected a buffer or bufferView"),
            (Self::Node, _) => Some("expected a node"),
            (Self::Variants, _) => Some("expected the document root or a mesh primitive"),
            (Self::Draco, _) => Some("expected a mesh primitive"),
            (Self::Root, _) => Some("expected the document root"),
            (Self::Material(..), _) => Some("expected a material"),
        }
    }
}

pub(crate) fn supports_extension(name: &str) -> bool {
    SupportedExtension::named(name).is_some()
}

#[derive(Default)]
pub(crate) struct ExtensionInspection<'a> {
    pub unknown: HashSet<String>,
    pub present_supported: BTreeSet<String>,
    pub invalid_hosts: Vec<String>,
    pub custom: Vec<PendingExtension<'a>>,
    pub misplaced_custom: HashSet<&'static str>,
    failure: Option<InspectionFailure<'a>>,
    visits: usize,
}

enum InspectionFailure<'a> {
    Import(ImportError),
    Payload(&'a RawValue, serde_json::Error),
}

#[derive(Debug)]
pub(crate) enum InspectionError {
    Json(serde_json::Error),
    PayloadJson {
        message: String,
        line: usize,
        column: usize,
    },
    Import(ImportError),
}

pub(crate) fn inspect_json<'a>(
    json: &'a [u8],
    mode: ImportMode,
    max_diagnostics: usize,
    registry: &ImportExtensions,
    budget: &SharedByteBudget,
    cancellation: &CancellationToken,
) -> Result<ExtensionInspection<'a>, InspectionError> {
    const EXTENSIONS_KEY: &[u8] = b"\"extensions\"";
    let strict = mode == ImportMode::Strict;
    let mut inspection = ExtensionInspection::default();
    let needs_inspection = json.contains(&b'\\')
        || json
            .windows(EXTENSIONS_KEY.len())
            .any(|key| key == EXTENSIONS_KEY)
        || (strict && json.windows(4).any(|token| token == b"null"));
    if !needs_inspection {
        return Ok(inspection);
    }
    let mut input = serde_json::Deserializer::from_slice(json);
    let result = JsonCheck {
        strict,
        max_diagnostics,
        inspection: &mut inspection,
        path: JsonPath::Root,
        registry,
        budget,
        cancellation,
    }
    .deserialize(&mut input);
    if let Some(failure) = inspection.failure.take() {
        return Err(match failure {
            InspectionFailure::Import(error) => InspectionError::Import(error),
            InspectionFailure::Payload(payload, error) => {
                payload_json_error(json, payload, error, cancellation)
            }
        });
    }
    result
        .and_then(|()| input.end())
        .map_err(InspectionError::Json)?;
    Ok(inspection)
}

fn payload_json_error(
    json: &[u8],
    payload: &RawValue,
    error: serde_json::Error,
    cancellation: &CancellationToken,
) -> InspectionError {
    let payload_offset = payload.get().as_ptr().addr() - json.as_ptr().addr();
    let mut line = error.line();
    let mut prefix_column = 0;
    // The borrowed payload starts at its opening brace. serde_json counts byte columns.
    for chunk in json[..payload_offset].chunks(64 * 1024) {
        if cancellation.is_cancelled() {
            return InspectionError::Import(ImportErrorKind::Cancelled.into());
        }
        for &byte in chunk {
            if byte == b'\n' {
                line += 1;
                prefix_column = 0;
            } else {
                prefix_column += 1;
            }
        }
    }
    let column = error.column() + if error.line() == 1 { prefix_column } else { 0 };
    let mut message = error.to_string();
    let local_position = format!(" at line {} column {}", error.line(), error.column());
    if message.ends_with(&local_position) {
        message.truncate(message.len() - local_position.len());
    }
    InspectionError::PayloadJson {
        message,
        line,
        column,
    }
}

#[derive(Deserialize)]
pub(crate) struct JsonKey<'a>(#[serde(borrow)] pub(crate) Cow<'a, str>);

#[derive(Clone, Copy)]
enum ExtensionHost {
    Entity(GltfExtensionHost),
    Buffer,
    BufferView,
    Other,
}

#[derive(Clone, Copy)]
pub(crate) enum JsonPath<'a> {
    Root,
    Field(&'a Self, &'a str),
    Index(&'a Self, usize),
}

impl JsonPath<'_> {
    fn is_vrm_custom_expressions(self) -> bool {
        use JsonPath::{Field, Root};
        cfg!(feature = "vrm")
            && matches!(
                self,
                Field(
                    Field(Field(Field(Root, "extensions"), "VRMC_vrm"), "expressions"),
                    "custom"
                )
            )
    }

    pub(crate) fn extensions_parent(self) -> Option<Self> {
        match self {
            Self::Field(parent, "extensions") if !parent.is_vrm_custom_expressions() => {
                Some(*parent)
            }
            _ => None,
        }
    }

    pub(crate) fn is_extras(self) -> bool {
        matches!(self, Self::Field(parent, "extras") if !parent.is_vrm_custom_expressions())
    }

    fn extension_site(self) -> Option<GltfExtensionSite> {
        use GltfExtensionSite::*;
        use JsonPath::{Field, Index, Root};
        Some(match self {
            Root => Document,
            Index(Field(Root, "nodes"), index) => Node(index),
            Index(Field(Root, "meshes"), index) => Mesh(index),
            Index(Field(Root, "materials"), index) => Material(index),
            Index(Field(Root, "textures"), index) => Texture(index),
            Index(Field(Root, "cameras"), index) => Camera(index),
            Index(Field(Root, "skins"), index) => Skin(index),
            Index(Field(Root, "animations"), index) => Animation(index),
            Index(
                Field(Field(Field(Root, "extensions"), "KHR_lights_punctual"), "lights"),
                index,
            ) => Light(index),
            Index(Field(Index(Field(Root, "meshes"), mesh), "primitives"), primitive) => {
                Primitive {
                    mesh: *mesh,
                    primitive,
                }
            }
            Field(parent, field) => parent.texture_info(field)?,
            _ => return None,
        })
    }

    fn texture_info(self, field: &str) -> Option<GltfExtensionSite> {
        use JsonPath::{Field, Index, Root};
        let (material, group, slots): (_, _, &[_]) = match self {
            Index(Field(Root, "materials"), material) => (
                material,
                None,
                &["normalTexture", "occlusionTexture", "emissiveTexture"],
            ),
            Field(Index(Field(Root, "materials"), material), "pbrMetallicRoughness") => (
                *material,
                Some("pbrMetallicRoughness"),
                &["baseColorTexture", "metallicRoughnessTexture"],
            ),
            Field(Field(Index(Field(Root, "materials"), material), "extensions"), extension) => {
                let SupportedExtension::Material(name, slots) =
                    SupportedExtension::named(extension)?
                else {
                    return None;
                };
                (*material, Some(name), slots)
            }
            _ => return None,
        };
        let field = slots.iter().copied().find(|&name| name == field)?;
        Some(GltfExtensionSite::TextureInfo {
            material,
            group,
            field,
        })
    }
}

impl fmt::Display for JsonPath<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Root => Ok(()),
            Self::Index(parent, index) => write!(formatter, "{parent}/{index}"),
            Self::Field(parent, name) => {
                let escaped = name.replace('~', "~0").replace('/', "~1");
                write!(formatter, "{parent}/{escaped}")
            }
        }
    }
}

struct JsonCheck<'a, 'de> {
    strict: bool,
    max_diagnostics: usize,
    inspection: &'a mut ExtensionInspection<'de>,
    path: JsonPath<'a>,
    registry: &'a ImportExtensions,
    budget: &'a SharedByteBudget,
    cancellation: &'a CancellationToken,
}

impl<'de> JsonCheck<'_, 'de> {
    fn child<'child>(&'child mut self, path: JsonPath<'child>) -> JsonCheck<'child, 'de> {
        JsonCheck {
            strict: self.strict,
            max_diagnostics: self.max_diagnostics,
            inspection: self.inspection,
            path,
            registry: self.registry,
            budget: self.budget,
            cancellation: self.cancellation,
        }
    }

    const CHECKPOINT_INTERVAL: usize = 1024;

    fn checkpoint<E: de::Error>(&mut self) -> Result<(), E> {
        let visits = &mut self.inspection.visits;
        if visits.is_multiple_of(Self::CHECKPOINT_INTERVAL) && self.cancellation.is_cancelled() {
            self.inspection.failure =
                Some(InspectionFailure::Import(ImportErrorKind::Cancelled.into()));
            return Err(E::custom("glTF extension inspection was cancelled"));
        }
        *visits += 1;
        Ok(())
    }

    fn invalid_host<E: de::Error>(
        &mut self,
        path: JsonPath<'_>,
        name: &str,
        problem: &str,
    ) -> Result<(), E> {
        if self.strict || self.inspection.invalid_hosts.len() < self.max_diagnostics {
            let action = if self.strict { "" } else { "ignored " };
            let message =
                format!("{action}glTF extension {name} has an invalid host at {path} ({problem})");
            if self.strict {
                return Err(E::custom(message));
            }
            self.inspection.invalid_hosts.push(message);
        }
        Ok(())
    }

    fn capture(&mut self, event: PendingExtension<'de>) -> Result<(), ImportError> {
        // Typed hosts and their enclosing extension objects can own separate copies.
        let bytes = (event.payload.get().len() as u64)
            .checked_mul(2)
            .and_then(|bytes| bytes.checked_add(size_of::<PendingExtension<'_>>() as u64))
            .ok_or_else(|| {
                ImportError::invalid_data("glTF extension payload byte count overflow")
            })?;
        let charge = self
            .budget
            .reserve("glTF extension metadata bytes", bytes)?;
        try_reserve(&mut self.inspection.custom, 1, "glTF extension sites")?;
        self.inspection.custom.push(event);
        charge.commit();
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for JsonCheck<'_, 'de> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(mut self, input: D) -> Result<(), D::Error> {
        self.checkpoint()?;
        if self.strict && self.path.extensions_parent().is_some() {
            input.deserialize_map(self)
        } else {
            input.deserialize_any(self)
        }
    }
}

impl<'de> de::Visitor<'de> for JsonCheck<'_, 'de> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path;
        if path.extensions_parent().is_some() {
            write!(formatter, "a JSON object for glTF extensions at {path}")
        } else {
            formatter.write_str("a JSON value")
        }
    }

    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        if self.strict {
            Err(E::custom("glTF fields must be omitted instead of null"))
        } else {
            Ok(())
        }
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E: de::Error>(self, _: &str) -> Result<(), E> {
        Ok(())
    }

    fn visit_seq<S: de::SeqAccess<'de>>(mut self, mut items: S) -> Result<(), S::Error> {
        let parent = self.path;
        for index in 0.. {
            if items
                .next_element_seed(self.child(JsonPath::Index(&parent, index)))?
                .is_none()
            {
                break;
            }
        }
        Ok(())
    }

    fn visit_map<M: de::MapAccess<'de>>(mut self, mut entries: M) -> Result<(), M::Error> {
        let path = self.path;
        if let Some(parent) = path.extensions_parent() {
            let site = parent.extension_site();
            let host = match (site, parent) {
                (Some(site), _) => ExtensionHost::Entity(site.host()),
                (_, JsonPath::Index(JsonPath::Field(JsonPath::Root, "buffers"), _)) => {
                    ExtensionHost::Buffer
                }
                (_, JsonPath::Index(JsonPath::Field(JsonPath::Root, "bufferViews"), _)) => {
                    ExtensionHost::BufferView
                }
                _ => ExtensionHost::Other,
            };
            let mut seen_custom = HashSet::new();
            while let Some(JsonKey(name)) = entries.next_key()? {
                self.checkpoint()?;
                let entry_path = JsonPath::Field(&path, &name);
                if let Some(extension) = SupportedExtension::named(&name) {
                    if let Some(problem) = extension.host_problem(host) {
                        self.invalid_host(entry_path, &name, problem)?;
                        entries.next_value::<de::IgnoredAny>()?;
                    } else {
                        entries.next_value_seed(self.child(entry_path))?;
                        let present = &mut self.inspection.present_supported;
                        if self.strict && !present.contains(name.as_ref()) {
                            present.insert(name.into_owned());
                        }
                    }
                } else if let Some(registered) = self.registry.get(&name) {
                    if site.is_some() && !seen_custom.insert(registered.name) {
                        return Err(de::Error::custom(format!(
                            "duplicate glTF extension at {entry_path}"
                        )));
                    }
                    let Some(site) = site.filter(|site| registered.hosts.contains(&site.host()))
                    else {
                        self.invalid_host(
                            entry_path,
                            &name,
                            "host is outside the extension declaration",
                        )?;
                        self.inspection.misplaced_custom.insert(registered.name);
                        entries.next_value::<de::IgnoredAny>()?;
                        continue;
                    };
                    let payload = entries.next_value::<&'de RawValue>()?;
                    if !payload.get().starts_with('{') {
                        return Err(de::Error::custom(format!(
                            "expected a JSON object for glTF extension at {entry_path}"
                        )));
                    }
                    if self.strict {
                        let mut input = serde_json::Deserializer::from_str(payload.get());
                        if let Err(error) = self.child(entry_path).deserialize(&mut input) {
                            self.inspection
                                .failure
                                .get_or_insert(InspectionFailure::Payload(payload, error));
                            return Err(de::Error::custom("invalid glTF extension payload"));
                        }
                    }
                    if let Err(error) = self.capture(PendingExtension {
                        name: registered.name,
                        site,
                        payload,
                    }) {
                        self.inspection.failure = Some(InspectionFailure::Import(error));
                        return Err(de::Error::custom(
                            "glTF extension site exceeds the import budget",
                        ));
                    }
                    if self.strict {
                        self.inspection.present_supported.insert(name.into_owned());
                    }
                } else {
                    self.inspection.unknown.insert(name.into_owned());
                    entries.next_value::<de::IgnoredAny>()?;
                }
            }
        } else {
            while let Some(JsonKey(name)) = entries.next_key()? {
                let child = JsonPath::Field(&path, &name);
                if child.is_extras() {
                    entries.next_value::<de::IgnoredAny>()?;
                } else {
                    entries.next_value_seed(self.child(child))?;
                }
            }
        }
        Ok(())
    }
}

impl Document {
    pub(crate) fn metadata(
        &self,
        extras: Option<&RawValue>,
        extensions: Option<&Extensions>,
    ) -> Result<MetadataMap, ImportError> {
        let mut metadata = MetadataMap::new();
        if let Some(raw) = extras {
            let parsed = serde_json::from_str(raw.get()).map_err(json_error)?;
            metadata.insert("extras".into(), metadata_value(parsed));
        }
        // Registered payloads enter the scene only through their handler's return value.
        for (name, raw) in extensions.into_iter().flatten() {
            if !supports_extension(name) && !self.registered_extensions.contains(name) {
                metadata.insert(name.clone(), MetadataValue::String(raw.get().to_owned()));
            }
        }
        Ok(metadata)
    }
}

pub(crate) fn extension<T: serde::de::DeserializeOwned>(
    extensions: Option<&Extensions>,
    name: &str,
) -> Result<Option<T>, ImportError> {
    extensions
        .and_then(|extensions| extensions.get(name))
        .map(|raw| {
            serde_json::from_str(raw.get())
                .map_err(|error| ImportError::invalid_data(format!("{name}: {error}")))
        })
        .transpose()
}

fn metadata_value(value: serde_json::Value) -> MetadataValue {
    use serde_json::Value;
    match value {
        Value::Null => MetadataValue::Null,
        Value::Bool(value) => MetadataValue::Bool(value),
        Value::Number(value) => {
            if let Some(value) = value.as_u64() {
                MetadataValue::Uint(value)
            } else if let Some(value) = value.as_i64() {
                MetadataValue::Int(value)
            } else {
                MetadataValue::Float(value.as_f64().unwrap_or_default())
            }
        }
        Value::String(value) => MetadataValue::String(value),
        Value::Array(values) => {
            MetadataValue::Array(values.into_iter().map(metadata_value).collect())
        }
        Value::Object(values) => MetadataValue::Map(
            values
                .into_iter()
                .map(|(name, value)| (name, metadata_value(value)))
                .collect(),
        ),
    }
}

pub(crate) fn json_error(error: serde_json::Error) -> ImportError {
    ImportError::invalid_at(
        error.to_string(),
        baozi_import::SourceLocation {
            line: Some(error.line()),
            column: Some(error.column()),
            ..Default::default()
        },
    )
}

pub(crate) fn item<'a, T>(
    items: &'a [T],
    index: usize,
    kind: &'static str,
) -> Result<&'a T, ImportError> {
    items
        .get(index)
        .ok_or_else(|| ImportError::invalid_data(format!("{kind} index {index} is out of range")))
}

pub(crate) fn id(index: usize) -> Result<u32, ImportError> {
    u32::try_from(index).map_err(|_| ImportError::invalid_data("scene arena exceeds u32 IDs"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GltfImportExtension, GltfOptions, extensions::GltfExtensionContext};
    use std::sync::Arc;

    #[test]
    fn strict_custom_payload_inspection_observes_a_cancellation_checkpoint() {
        struct Registered;
        impl GltfImportExtension for Registered {
            fn name(&self) -> &'static str {
                "VENDOR_test"
            }

            fn hosts(&self) -> &'static [GltfExtensionHost] {
                &[GltfExtensionHost::Document]
            }

            fn read(
                &self,
                _: GltfExtensionSite,
                _: &RawValue,
                _: &mut GltfExtensionContext<'_, '_>,
            ) -> Result<Option<MetadataValue>, ImportError> {
                unreachable!("only inspecting the JSON")
            }
        }

        let budget = SharedByteBudget::new(u64::MAX);
        let registry = ImportExtensions::new(Some(
            &GltfOptions::default().with_extension(Arc::new(Registered)),
        ))
        .unwrap();
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        // Arrange for the next poll to fall inside the nested payload.
        let mut inspection = ExtensionInspection {
            visits: JsonCheck::CHECKPOINT_INTERVAL - 6,
            ..Default::default()
        };
        let mut input = serde_json::Deserializer::from_str(
            r#"{"extensions":{"VENDOR_test":{"nested":[{"items":[1,2,3]}]}}}"#,
        );
        let result = JsonCheck {
            strict: true,
            max_diagnostics: 0,
            inspection: &mut inspection,
            path: JsonPath::Root,
            registry: &registry,
            budget: &budget,
            cancellation: &cancellation,
        }
        .deserialize(&mut input);
        assert!(result.is_err());
        assert!(matches!(
            inspection.failure,
            Some(InspectionFailure::Import(error)) if matches!(error.kind(), ImportErrorKind::Cancelled)
        ));
    }

    #[test]
    fn wrong_host_records_respect_scan_diagnostic_budget() {
        let document = br#"{
            "asset":{"version":"2.0"},
            "nodes":[
                {"extensions":{"KHR_materials_unlit":{}}},
                {"extensions":{"KHR_materials_unlit":{}}}
            ],
            "extensions":{"VENDOR_optional":{}}
        }"#;
        let registry = ImportExtensions::default();
        let budget = SharedByteBudget::new(u64::MAX);
        let cancellation = CancellationToken::new();
        for limit in [0, 1] {
            let inspection = inspect_json(
                document,
                ImportMode::Lenient,
                limit,
                &registry,
                &budget,
                &cancellation,
            )
            .unwrap();
            assert_eq!(inspection.invalid_hosts.len(), limit);
            assert!(inspection.unknown.contains("VENDOR_optional"));
        }
        let Err(InspectionError::Json(error)) = inspect_json(
            document,
            ImportMode::Strict,
            0,
            &registry,
            &budget,
            &cancellation,
        ) else {
            panic!("strict inspection must reject a wrong host with a zero diagnostic budget");
        };
        assert!(
            error
                .to_string()
                .contains("/nodes/0/extensions/KHR_materials_unlit"),
            "{error}"
        );
    }
}
