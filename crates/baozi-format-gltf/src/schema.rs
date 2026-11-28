use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap, HashSet},
    fmt,
};

use baozi_core::{MetadataMap, MetadataValue};
use baozi_import::{ImportError, ImportMode};
use serde::{
    Deserialize, Deserializer,
    de::{self, DeserializeSeed},
};
use serde_json::value::RawValue;

use crate::{
    accessor::Accessor,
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
    Material(&'static [&'static str]),
}

impl SupportedExtension {
    fn named(name: &str) -> Option<Self> {
        let texture_fields: &[_] = match name {
            "KHR_mesh_quantization" => return Some(Self::DeclarationOnly),
            "KHR_lights_punctual" => return Some(Self::PunctualLights),
            "KHR_texture_transform" => return Some(Self::TextureTransform),
            BASISU | WEBP => return Some(Self::TextureSource),
            "EXT_meshopt_compression" => return Some(Self::Meshopt),
            "EXT_mesh_gpu_instancing" => return Some(Self::Node),
            "VRMC_node_constraint" if cfg!(feature = "vrm") => return Some(Self::Node),
            crate::variants::NAME => return Some(Self::Variants),
            crate::draco::EXTENSION => return Some(Self::Draco),
            "VRMC_vrm" | "VRMC_springBone" if cfg!(feature = "vrm") => return Some(Self::Root),
            "VRMC_materials_mtoon" if cfg!(feature = "vrm") => &[
                "shadeMultiplyTexture",
                "shadingShiftTexture",
                "matcapTexture",
                "rimMultiplyTexture",
                "outlineWidthMultiplyTexture",
                "uvAnimationMaskTexture",
            ],
            "KHR_materials_unlit" | "KHR_materials_emissive_strength" | "KHR_materials_ior" => &[],
            "KHR_materials_clearcoat" => &[
                "clearcoatTexture",
                "clearcoatRoughnessTexture",
                "clearcoatNormalTexture",
            ],
            "KHR_materials_sheen" => &["sheenColorTexture", "sheenRoughnessTexture"],
            "KHR_materials_specular" => &["specularTexture", "specularColorTexture"],
            "KHR_materials_transmission" => &["transmissionTexture"],
            "KHR_materials_volume" => &["thicknessTexture"],
            "KHR_materials_anisotropy" => &["anisotropyTexture"],
            "KHR_materials_iridescence" => &["iridescenceTexture", "iridescenceThicknessTexture"],
            "KHR_materials_pbrSpecularGlossiness" => {
                &["diffuseTexture", "specularGlossinessTexture"]
            }
            _ => return None,
        };
        Some(Self::Material(texture_fields))
    }

    fn host_problem(self, host: ExtensionHost) -> Option<&'static str> {
        match (self, host) {
            (Self::PunctualLights, ExtensionHost::Document | ExtensionHost::Node)
            | (Self::TextureTransform, ExtensionHost::TextureInfo)
            | (Self::TextureSource, ExtensionHost::Texture)
            | (Self::Meshopt, ExtensionHost::Buffer | ExtensionHost::BufferView)
            | (Self::Node, ExtensionHost::Node)
            | (Self::Variants, ExtensionHost::Document | ExtensionHost::Primitive)
            | (Self::Draco, ExtensionHost::Primitive)
            | (Self::Root, ExtensionHost::Document)
            | (Self::Material(_), ExtensionHost::Material) => None,
            (Self::DeclarationOnly, _) => Some("only valid in the extension declaration lists"),
            (Self::PunctualLights, _) => Some("expected the document root or a node"),
            (Self::TextureTransform, _) => Some("expected a textureInfo object"),
            (Self::TextureSource, _) => Some("expected a texture object"),
            (Self::Meshopt, _) => Some("expected a buffer or bufferView"),
            (Self::Node, _) => Some("expected a node"),
            (Self::Variants, _) => Some("expected the document root or a mesh primitive"),
            (Self::Draco, _) => Some("expected a mesh primitive"),
            (Self::Root, _) => Some("expected the document root"),
            (Self::Material(_), _) => Some("expected a material"),
        }
    }
}

pub(crate) fn supports_extension(name: &str) -> bool {
    SupportedExtension::named(name).is_some()
}

#[derive(Default)]
pub(crate) struct ExtensionInspection {
    pub unknown: HashSet<String>,
    pub present_supported: BTreeSet<String>,
    pub invalid_hosts: Vec<String>,
}

pub(crate) fn inspect_json(
    json: &[u8],
    mode: ImportMode,
    max_diagnostics: usize,
) -> Result<ExtensionInspection, serde_json::Error> {
    const EXTENSIONS_KEY: &[u8] = b"\"extensions\"";
    let strict = mode == ImportMode::Strict;
    let mut inspection = ExtensionInspection::default();
    if !json.contains(&b'\\')
        && !json
            .windows(EXTENSIONS_KEY.len())
            .any(|key| key == EXTENSIONS_KEY)
        && !(strict && json.windows(4).any(|token| token == b"null"))
    {
        return Ok(inspection);
    }
    let mut input = serde_json::Deserializer::from_slice(json);
    JsonCheck {
        strict,
        max_diagnostics,
        inspection: &mut inspection,
        path: JsonPath::Root,
    }
    .deserialize(&mut input)?;
    input.end()?;
    Ok(inspection)
}

#[derive(Deserialize)]
pub(crate) struct JsonKey<'a>(#[serde(borrow)] pub(crate) Cow<'a, str>);

#[derive(Clone, Copy)]
enum ExtensionHost {
    Document,
    Node,
    Material,
    Buffer,
    BufferView,
    Primitive,
    Texture,
    TextureInfo,
    Other,
}

#[derive(Clone, Copy)]
enum JsonPath<'a> {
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

    fn extensions_parent(self) -> Option<Self> {
        match self {
            Self::Field(parent, "extensions") if !parent.is_vrm_custom_expressions() => {
                Some(*parent)
            }
            _ => None,
        }
    }

    fn extension_host(self) -> ExtensionHost {
        use JsonPath::{Field, Index, Root};
        match self {
            Root => ExtensionHost::Document,
            Index(Field(Root, "nodes"), _) => ExtensionHost::Node,
            Index(Field(Root, "materials"), _) => ExtensionHost::Material,
            Index(Field(Root, "buffers"), _) => ExtensionHost::Buffer,
            Index(Field(Root, "bufferViews"), _) => ExtensionHost::BufferView,
            Index(Field(Root, "textures"), _) => ExtensionHost::Texture,
            Index(Field(Index(Field(Root, "meshes"), _), "primitives"), _) => {
                ExtensionHost::Primitive
            }
            Field(parent, field) if parent.is_texture_info_field(field) => {
                ExtensionHost::TextureInfo
            }
            _ => ExtensionHost::Other,
        }
    }

    fn is_texture_info_field(self, field: &str) -> bool {
        use JsonPath::{Field, Index, Root};
        match self {
            Index(Field(Root, "materials"), _) => {
                matches!(
                    field,
                    "normalTexture" | "occlusionTexture" | "emissiveTexture"
                )
            }
            Field(Index(Field(Root, "materials"), _), "pbrMetallicRoughness") => {
                matches!(field, "baseColorTexture" | "metallicRoughnessTexture")
            }
            Field(Field(Index(Field(Root, "materials"), _), "extensions"), extension) => {
                matches!(
                    SupportedExtension::named(extension),
                    Some(SupportedExtension::Material(fields)) if fields.contains(&field)
                )
            }
            _ => false,
        }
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

struct JsonCheck<'a> {
    strict: bool,
    max_diagnostics: usize,
    inspection: &'a mut ExtensionInspection,
    path: JsonPath<'a>,
}

impl JsonCheck<'_> {
    fn child<'child>(&'child mut self, path: JsonPath<'child>) -> JsonCheck<'child> {
        JsonCheck {
            strict: self.strict,
            max_diagnostics: self.max_diagnostics,
            inspection: self.inspection,
            path,
        }
    }
}

impl<'de> DeserializeSeed<'de> for JsonCheck<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, input: D) -> Result<(), D::Error> {
        if self.strict && self.path.extensions_parent().is_some() {
            input.deserialize_map(self)
        } else {
            input.deserialize_any(self)
        }
    }
}

impl<'de> de::Visitor<'de> for JsonCheck<'_> {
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
            let host = parent.extension_host();
            while let Some(JsonKey(name)) = entries.next_key()? {
                if let Some(extension) = SupportedExtension::named(&name) {
                    let entry_path = JsonPath::Field(&path, &name);
                    if let Some(problem) = extension.host_problem(host) {
                        if self.strict || self.inspection.invalid_hosts.len() < self.max_diagnostics
                        {
                            let action = if self.strict { "" } else { "ignored " };
                            let message = format!(
                                "{action}glTF extension {name} has an invalid host at {entry_path} ({problem})"
                            );
                            if self.strict {
                                return Err(de::Error::custom(message));
                            }
                            self.inspection.invalid_hosts.push(message);
                        }
                        entries.next_value::<de::IgnoredAny>()?;
                    } else {
                        entries.next_value_seed(self.child(entry_path))?;
                        let present = &mut self.inspection.present_supported;
                        if self.strict && !present.contains(name.as_ref()) {
                            present.insert(name.into_owned());
                        }
                    }
                } else {
                    self.inspection.unknown.insert(name.into_owned());
                    entries.next_value::<de::IgnoredAny>()?;
                }
            }
        } else {
            let custom_names = path.is_vrm_custom_expressions();
            while let Some(JsonKey(name)) = entries.next_key()? {
                if name == "extras" && !custom_names {
                    entries.next_value::<de::IgnoredAny>()?;
                } else {
                    entries.next_value_seed(self.child(JsonPath::Field(&path, &name)))?;
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn metadata(
    extras: Option<&RawValue>,
    extensions: Option<&Extensions>,
) -> Result<MetadataMap, ImportError> {
    let mut metadata = MetadataMap::new();
    if let Some(raw) = extras {
        let parsed = serde_json::from_str(raw.get()).map_err(json_error)?;
        metadata.insert("extras".into(), metadata_value(parsed));
    }
    if let Some(extensions) = extensions {
        for (name, raw) in extensions {
            if !supports_extension(name) {
                metadata.insert(name.clone(), MetadataValue::String(raw.get().to_owned()));
            }
        }
    }
    Ok(metadata)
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
        for limit in [0, 1] {
            let inspection = inspect_json(document, ImportMode::Lenient, limit).unwrap();
            assert_eq!(inspection.invalid_hosts.len(), limit);
            assert!(inspection.unknown.contains("VENDOR_optional"));
        }
        let Err(error) = inspect_json(document, ImportMode::Strict, 0) else {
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
