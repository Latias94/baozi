mod alternate_metadata;
mod inspection;

use std::collections::HashMap;

use baozi_core::{MetadataMap, MetadataValue};
use baozi_import::{DiagnosticSubject, ImportError};
use serde::{Deserialize, Deserializer, de};
use serde_json::value::RawValue;

pub(crate) use alternate_metadata::texture_alternate_metadata;
#[cfg(feature = "vrm")]
pub(crate) use inspection::JsonPath;
pub(crate) use inspection::{
    ExtensionInspection, InspectionError, JsonKey, PointerHosts, inspect_json, supports_extension,
};

use crate::{
    accessor::Accessor,
    extensions::ImportExtensions,
    integer,
    materials::{RawMaterial, RawSampler, RawTexture},
    mesh::RawMesh,
    scene::{RawAnimation, RawCamera, RawNode, RawScene, RawSkin},
};

pub(crate) type Extensions = HashMap<String, Box<RawValue>>;

pub(crate) const BASISU: &str = "KHR_texture_basisu";
pub(crate) const WEBP: &str = "EXT_texture_webp";
pub(crate) const NODE_VISIBILITY: &str = "KHR_node_visibility";

impl inspection::JsonPath<'_> {
    fn diagnostic_subject(mut self) -> Option<DiagnosticSubject> {
        use inspection::JsonPath::{Field, Index, Root};

        loop {
            match self {
                Index(Field(Root, "nodes"), node) => return Some(DiagnosticSubject::Node { node }),
                Index(Field(Root, "images"), image_index) => {
                    return Some(DiagnosticSubject::Image { image_index });
                }
                Index(Field(Root, "animations"), clip) => {
                    return Some(DiagnosticSubject::Animation {
                        clip,
                        channel: None,
                    });
                }
                Index(Field(Index(Field(Root, "animations"), clip), "channels"), channel) => {
                    return Some(DiagnosticSubject::Animation {
                        clip: *clip,
                        channel: Some(channel),
                    });
                }
                Index(Field(Index(Field(Root, "meshes"), mesh), "primitives"), primitive) => {
                    return Some(DiagnosticSubject::Primitive {
                        mesh: *mesh,
                        primitive,
                    });
                }
                Field(parent, _) | Index(parent, _) => self = *parent,
                Root => return None,
            }
        }
    }
}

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
    pub pointer_hosts: PointerHosts,
    #[serde(skip)]
    pub registered_extensions: ImportExtensions,
    #[serde(skip)]
    pub draco_decoder: Option<std::sync::Arc<dyn crate::DracoDecoder>>,
    #[serde(skip)]
    pub xmp: crate::xmp::XmpPackets,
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

impl Document {
    pub(crate) fn metadata(
        &self,
        extras: Option<&RawValue>,
        extensions: Option<&Extensions>,
    ) -> Result<MetadataMap, ImportError> {
        let extras = extras.map(parse_metadata_value).transpose()?;
        Ok(self.metadata_with_extras(extras, extensions))
    }

    pub(crate) fn metadata_with_extras(
        &self,
        extras: Option<MetadataValue>,
        extensions: Option<&Extensions>,
    ) -> MetadataMap {
        let mut metadata = MetadataMap::new();
        if let Some(extras) = extras {
            metadata.insert("extras".into(), extras);
        }
        // Registered payloads enter the scene only through their handler's return value.
        for (name, raw) in extensions.into_iter().flatten() {
            if !supports_extension(name) && !self.registered_extensions.contains(name) {
                metadata.insert(name.clone(), MetadataValue::String(raw.get().to_owned()));
            }
        }
        metadata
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

pub(crate) fn metadata_value(value: serde_json::Value) -> MetadataValue {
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

pub(crate) fn parse_metadata_value(raw: &RawValue) -> Result<MetadataValue, ImportError> {
    serde_json::from_str(raw.get())
        .map(metadata_value)
        .map_err(json_error)
}

pub(crate) fn json_error(error: serde_json::Error) -> ImportError {
    ImportError::invalid_at(
        error.to_string(),
        baozi_import::SourceLocation::default()
            .with_line(Some(error.line()))
            .with_column(Some(error.column())),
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
