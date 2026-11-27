use std::collections::{HashMap, HashSet};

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

pub(crate) const SUPPORTED_EXTENSIONS: &[&str] = &[
    "KHR_mesh_quantization",
    "KHR_lights_punctual",
    "KHR_texture_transform",
    "KHR_materials_unlit",
    "KHR_materials_emissive_strength",
    "KHR_materials_clearcoat",
    "KHR_materials_sheen",
    "KHR_materials_ior",
    "KHR_materials_specular",
    "KHR_materials_transmission",
    "KHR_materials_volume",
    "KHR_materials_anisotropy",
    "KHR_materials_iridescence",
    "KHR_materials_pbrSpecularGlossiness",
];

pub(crate) fn inspect_json(
    json: &[u8],
    mode: ImportMode,
) -> Result<HashSet<String>, serde_json::Error> {
    const EXTENSIONS_KEY: &[u8] = b"\"extensions\"";
    let reject_nulls = mode == ImportMode::Strict;
    let mut unknown_extensions = HashSet::new();
    if !json.contains(&b'\\')
        && !json
            .windows(EXTENSIONS_KEY.len())
            .any(|key| key == EXTENSIONS_KEY)
        && !(reject_nulls && json.windows(4).any(|token| token == b"null"))
    {
        return Ok(unknown_extensions);
    }
    let mut input = serde_json::Deserializer::from_slice(json);
    JsonCheck {
        reject_nulls,
        unknown_extensions: &mut unknown_extensions,
        extension_map: false,
    }
    .deserialize(&mut input)?;
    input.end()?;
    Ok(unknown_extensions)
}

#[derive(Deserialize)]
#[serde(field_identifier, rename_all = "lowercase")]
enum Property {
    Extras,
    Extensions,
    #[serde(other)]
    Other,
}

struct JsonCheck<'a> {
    reject_nulls: bool,
    unknown_extensions: &'a mut HashSet<String>,
    extension_map: bool,
}

impl JsonCheck<'_> {
    fn child(&mut self, extension_map: bool) -> JsonCheck<'_> {
        JsonCheck {
            reject_nulls: self.reject_nulls,
            unknown_extensions: self.unknown_extensions,
            extension_map,
        }
    }
}

impl<'de> DeserializeSeed<'de> for JsonCheck<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, input: D) -> Result<(), D::Error> {
        input.deserialize_any(self)
    }
}

impl<'de> de::Visitor<'de> for JsonCheck<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        if self.reject_nulls {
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
        while items.next_element_seed(self.child(false))?.is_some() {}
        Ok(())
    }

    fn visit_map<M: de::MapAccess<'de>>(mut self, mut entries: M) -> Result<(), M::Error> {
        if self.extension_map {
            while let Some(name) = entries.next_key::<String>()? {
                if SUPPORTED_EXTENSIONS.contains(&name.as_str()) {
                    entries.next_value_seed(self.child(false))?;
                } else {
                    self.unknown_extensions.insert(name);
                    entries.next_value::<de::IgnoredAny>()?;
                }
            }
        } else {
            while let Some(property) = entries.next_key::<Property>()? {
                match property {
                    Property::Extras => {
                        entries.next_value::<de::IgnoredAny>()?;
                    }
                    Property::Extensions => entries.next_value_seed(self.child(true))?,
                    Property::Other => entries.next_value_seed(self.child(false))?,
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
            if !SUPPORTED_EXTENSIONS.contains(&name.as_str()) {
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
