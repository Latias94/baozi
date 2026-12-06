use std::{
    borrow::Cow,
    collections::{BTreeSet, HashSet},
    fmt,
    hash::Hash,
};

use baozi_import::util::alloc::{try_reserve, try_reserve_set};
use baozi_import::{
    CancellationToken, Diagnostic, ImportError, ImportErrorKind, ImportMode, SharedByteBudget,
};
use serde::{
    Deserialize, Deserializer,
    de::{self, DeserializeSeed},
};
use serde_json::value::RawValue;

use crate::extensions::{GltfExtensionHost, GltfExtensionSite, ImportExtensions, PendingExtension};

use super::{BASISU, NODE_VISIBILITY, WEBP};

#[derive(Clone, Copy)]
enum SupportedExtension {
    DeclarationOnly,
    PunctualLights,
    TextureTransform,
    TextureSource,
    AnimationPointer,
    Meshopt,
    Node,
    Variants,
    Draco,
    Root,
    Xmp,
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
    ("KHR_materials_dispersion", &[]),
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
    (
        "KHR_materials_diffuse_transmission",
        &[
            "diffuseTransmissionTexture",
            "diffuseTransmissionColorTexture",
        ],
    ),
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
            "KHR_animation_pointer" => Self::AnimationPointer,
            BASISU | WEBP => Self::TextureSource,
            "EXT_meshopt_compression" => Self::Meshopt,
            "EXT_mesh_gpu_instancing" | NODE_VISIBILITY => Self::Node,
            "VRMC_node_constraint" if cfg!(feature = "vrm") => Self::Node,
            crate::variants::NAME => Self::Variants,
            crate::draco::EXTENSION => Self::Draco,
            crate::xmp::NAME => Self::Xmp,
            "VRM" | "VRMC_vrm" | "VRMC_springBone" if cfg!(feature = "vrm") => Self::Root,
            _ => {
                let &(name, fields) = MATERIAL_EXTENSIONS.iter().find(|&&(key, _)| key == name)?;
                Self::Material(name, fields)
            }
        })
    }

    fn host_problem(&self, host: ExtensionHost) -> Option<&'static str> {
        use ExtensionHost::Entity;
        use GltfExtensionHost::*;
        match (self, host) {
            (Self::PunctualLights, Entity(Document | Node))
            | (Self::TextureTransform, Entity(TextureInfo))
            | (Self::TextureSource, Entity(Texture))
            | (Self::AnimationPointer, ExtensionHost::AnimationTarget)
            | (Self::Meshopt, ExtensionHost::Buffer | ExtensionHost::BufferView)
            | (Self::Node, Entity(Node))
            | (Self::Variants, Entity(Document | Primitive))
            | (Self::Draco, Entity(Primitive))
            | (Self::Root, Entity(Document))
            | (
                Self::Xmp,
                Entity(Document | Node | Mesh | Material | Animation)
                | ExtensionHost::Asset
                | ExtensionHost::Scene
                | ExtensionHost::Image,
            )
            | (Self::Material(..), Entity(Material)) => None,
            (Self::DeclarationOnly, _) => Some("only valid in the extension declaration lists"),
            (Self::PunctualLights, _) => Some("expected the document root or a node"),
            (Self::TextureTransform, _) => Some("expected a textureInfo object"),
            (Self::TextureSource, _) => Some("expected a texture object"),
            (Self::AnimationPointer, _) => Some("expected an animation channel target"),
            (Self::Meshopt, _) => Some("expected a buffer or bufferView"),
            (Self::Node, _) => Some("expected a node"),
            (Self::Variants, _) => Some("expected the document root or a mesh primitive"),
            (Self::Draco, _) => Some("expected a mesh primitive"),
            (Self::Root, _) => Some("expected the document root"),
            (Self::Xmp, _) => Some(
                "expected the document root, asset, scene, node, mesh, material, image, or animation",
            ),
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
    pub has_draco_primitive: bool,
    pub invalid_hosts: Vec<Diagnostic>,
    pub invalid_hosts_truncated: bool,
    pub custom: Vec<PendingExtension<'a>>,
    pub misplaced_custom: HashSet<&'static str>,
    pub pointer_hosts: PointerHosts,
    failure: Option<InspectionFailure<'a>>,
    visits: usize,
}

#[derive(Default)]
pub(crate) struct PointerHosts {
    pub lights: usize,
    pub texture_transforms: HashSet<(usize, Option<&'static str>, &'static str)>,
    pub node_visibilities: HashSet<usize>,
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
    Asset,
    Scene,
    Image,
    Buffer,
    BufferView,
    AnimationTarget,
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

    fn in_xmp_packets(mut self) -> bool {
        loop {
            match self {
                Self::Field(
                    Self::Field(Self::Field(Self::Root, "extensions"), crate::xmp::NAME),
                    "packets",
                ) => return true,
                Self::Field(parent, _) | Self::Index(parent, _) => self = *parent,
                Self::Root => return false,
            }
        }
    }

    pub(crate) fn extensions_parent(self) -> Option<Self> {
        match self {
            Self::Field(parent, "extensions")
                if !parent.is_vrm_custom_expressions() && !parent.in_xmp_packets() =>
            {
                Some(*parent)
            }
            _ => None,
        }
    }

    pub(crate) fn is_extras(self) -> bool {
        matches!(
            self,
            Self::Field(parent, "extras")
                if !parent.is_vrm_custom_expressions() && !parent.in_xmp_packets()
        )
    }

    fn is_node_visibility(self) -> bool {
        use JsonPath::{Field, Index, Root};
        matches!(
            self,
            Field(
                Field(Index(Field(Root, "nodes"), _), "extensions"),
                NODE_VISIBILITY
            )
        )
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
        if !self.strict && self.inspection.invalid_hosts.len() >= self.max_diagnostics {
            self.inspection.invalid_hosts_truncated = true;
            return Ok(());
        }
        let action = if self.strict { "" } else { "ignored " };
        let message =
            format!("{action}glTF extension {name} has an invalid host at {path} ({problem})");
        if self.strict {
            return Err(E::custom(message));
        }
        let mut diagnostic = Diagnostic::warning("gltf-extension-host", message);
        diagnostic.subject = path.diagnostic_subject();
        self.inspection.invalid_hosts.push(diagnostic);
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
        if self.path.is_node_visibility()
            || (self.strict && self.path.extensions_parent().is_some())
        {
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
        if path.is_node_visibility() {
            write!(formatter, "a JSON object for {NODE_VISIBILITY} at {path}")
        } else if path.extensions_parent().is_some() {
            write!(formatter, "a JSON object for glTF extensions at {path}")
        } else {
            formatter.write_str("a JSON value")
        }
    }

    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        if self.strict && !self.path.in_xmp_packets() {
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
        use JsonPath::{Field, Root};
        let parent = self.path;
        for index in 0.. {
            if items
                .next_element_seed(self.child(JsonPath::Index(&parent, index)))?
                .is_none()
            {
                if matches!(
                    parent,
                    Field(
                        Field(Field(Root, "extensions"), "KHR_lights_punctual"),
                        "lights"
                    )
                ) {
                    self.inspection.pointer_hosts.lights = index;
                }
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
                (_, JsonPath::Field(JsonPath::Root, "asset")) => ExtensionHost::Asset,
                (_, JsonPath::Index(JsonPath::Field(JsonPath::Root, "scenes"), _)) => {
                    ExtensionHost::Scene
                }
                (_, JsonPath::Index(JsonPath::Field(JsonPath::Root, "images"), _)) => {
                    ExtensionHost::Image
                }
                (_, JsonPath::Index(JsonPath::Field(JsonPath::Root, "buffers"), _)) => {
                    ExtensionHost::Buffer
                }
                (_, JsonPath::Index(JsonPath::Field(JsonPath::Root, "bufferViews"), _)) => {
                    ExtensionHost::BufferView
                }
                (
                    _,
                    JsonPath::Field(
                        JsonPath::Index(
                            JsonPath::Field(
                                JsonPath::Index(JsonPath::Field(JsonPath::Root, "animations"), _),
                                "channels",
                            ),
                            _,
                        ),
                        "target",
                    ),
                ) => ExtensionHost::AnimationTarget,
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
                        if matches!(extension, SupportedExtension::Draco) {
                            self.inspection.has_draco_primitive = true;
                        }
                        let hosts = &mut self.inspection.pointer_hosts;
                        let record = match (extension, site) {
                            (
                                SupportedExtension::TextureTransform,
                                Some(GltfExtensionSite::TextureInfo {
                                    material,
                                    group,
                                    field,
                                }),
                            ) => record_pointer_host(
                                self.budget,
                                &mut hosts.texture_transforms,
                                (material, group, field),
                                "glTF texture transform sites",
                            ),
                            (SupportedExtension::Node, Some(GltfExtensionSite::Node(node)))
                                if name == NODE_VISIBILITY =>
                            {
                                record_pointer_host(
                                    self.budget,
                                    &mut hosts.node_visibilities,
                                    node,
                                    "glTF node visibility sites",
                                )
                            }
                            _ => Ok(()),
                        };
                        if let Err(error) = record {
                            self.inspection.failure = Some(InspectionFailure::Import(error));
                            return Err(de::Error::custom("could not store glTF pointer host"));
                        }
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
                if self.strict
                    && path.is_node_visibility()
                    && !matches!(name.as_ref(), "visible" | "extras" | "extensions")
                {
                    return Err(de::Error::custom(format!(
                        "unknown {NODE_VISIBILITY} field at {child}"
                    )));
                }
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

fn record_pointer_host<T: Eq + Hash>(
    budget: &SharedByteBudget,
    hosts: &mut HashSet<T>,
    host: T,
    resource: &'static str,
) -> Result<(), ImportError> {
    if !hosts.contains(&host) {
        let charge = budget.reserve(resource, size_of::<T>() as u64)?;
        try_reserve_set(hosts, 1, resource)?;
        hosts.insert(host);
        charge.commit();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GltfImportExtension, GltfOptions, extensions::GltfExtensionContext};
    use baozi_core::MetadataValue;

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
                _: &str,
                _: &mut GltfExtensionContext<'_, '_>,
            ) -> Result<Option<MetadataValue>, ImportError> {
                unreachable!("only inspecting the JSON")
            }
        }

        let budget = SharedByteBudget::new(u64::MAX);
        let registry =
            ImportExtensions::new(Some(&GltfOptions::default().with_extension(Registered)))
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
