use std::{
    cell::OnceCell,
    collections::{HashMap, HashSet},
    fmt,
    sync::Arc,
};

use baozi_core::{
    ImageId, MaterialId, MeshId, MetadataMap, MetadataValue, NodeId, Scene, TextureId,
};
use baozi_import::util::alloc::{try_reserve_map, try_reserve_set};
use baozi_import::{
    CancellationToken, ImportContext, ImportError, ImportLimits, ImportMode, SharedByteBudget,
    SourceLocation,
};
use serde_json::value::RawValue;

use crate::{
    GltfOptions,
    accessor::AccessorData,
    materials::Appearance,
    resources::Resources,
    scene::SceneProjection,
    schema::{Document, item, supports_extension},
};

/// The glTF object types a custom extension can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GltfExtensionHost {
    /// The document root.
    Document,
    /// A node in the source node array.
    Node,
    /// A mesh in the source mesh array.
    Mesh,
    /// A primitive within a mesh.
    Primitive,
    /// A material in the source material array.
    Material,
    /// A texture in the source texture array.
    Texture,
    /// A material's textureInfo object.
    TextureInfo,
    /// A camera in the source camera array.
    Camera,
    /// A definition within `KHR_lights_punctual.lights`.
    Light,
    /// A skin in the source skin array.
    Skin,
    /// An animation in the source animation array.
    Animation,
}

/// The source location of one custom extension payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GltfExtensionSite {
    /// The document root.
    Document,
    /// A source node index.
    Node(usize),
    /// A source mesh index.
    Mesh(usize),
    /// A source mesh index and a primitive index within that mesh.
    Primitive {
        /// Source mesh index.
        mesh: usize,
        /// Primitive index within the source mesh.
        primitive: usize,
    },
    /// A source material index.
    Material(usize),
    /// A source texture index.
    Texture(usize),
    /// A source material texture slot.
    TextureInfo {
        /// Source material index.
        material: usize,
        /// The enclosing `pbrMetallicRoughness` or material extension, if any.
        group: Option<&'static str>,
        /// The textureInfo field name in that object.
        field: &'static str,
    },
    /// A source camera index.
    Camera(usize),
    /// A source light index.
    Light(usize),
    /// A source skin index.
    Skin(usize),
    /// A source animation index.
    Animation(usize),
}

impl GltfExtensionSite {
    /// Returns the object type at this source location.
    pub fn host(self) -> GltfExtensionHost {
        match self {
            Self::Document => GltfExtensionHost::Document,
            Self::Node(_) => GltfExtensionHost::Node,
            Self::Mesh(_) => GltfExtensionHost::Mesh,
            Self::Primitive { .. } => GltfExtensionHost::Primitive,
            Self::Material(_) => GltfExtensionHost::Material,
            Self::Texture(_) => GltfExtensionHost::Texture,
            Self::TextureInfo { .. } => GltfExtensionHost::TextureInfo,
            Self::Camera(_) => GltfExtensionHost::Camera,
            Self::Light(_) => GltfExtensionHost::Light,
            Self::Skin(_) => GltfExtensionHost::Skin,
            Self::Animation(_) => GltfExtensionHost::Animation,
        }
    }
}

/// A trusted handler for one additional glTF extension.
pub trait GltfImportExtension: Send + Sync {
    /// Returns the registered glTF extension name, such as `VENDOR_physics`.
    fn name(&self) -> &'static str;

    /// Returns the permitted host object types for payloads of this extension.
    fn hosts(&self) -> &'static [GltfExtensionHost];

    /// Interprets one payload on a projected entity using the completed scene projection.
    ///
    /// A returned value is stored under [`Self::name`] in the host entity's metadata. For a
    /// textureInfo it is stored in the material's nested texture-slot metadata. `None` consumes
    /// the payload without retaining data. Source objects outside the selected scene do not
    /// invoke the handler. Charge any copies or additional retained allocations to the context.
    /// The payload is JSON text. Strict mode validates it throughout and treats `extras` as opaque.
    fn read(
        &self,
        site: GltfExtensionSite,
        payload: &str,
        ctx: &mut GltfExtensionContext<'_, '_>,
    ) -> Result<Option<MetadataValue>, ImportError>;
}

impl<T: GltfImportExtension + ?Sized> GltfImportExtension for Arc<T> {
    fn name(&self) -> &'static str {
        (**self).name()
    }

    fn hosts(&self) -> &'static [GltfExtensionHost] {
        (**self).hosts()
    }

    fn read(
        &self,
        site: GltfExtensionSite,
        payload: &str,
        ctx: &mut GltfExtensionContext<'_, '_>,
    ) -> Result<Option<MetadataValue>, ImportError> {
        (**self).read(site, payload, ctx)
    }
}

/// Read-only scene projection and budgeted binary access for a custom glTF extension.
pub struct GltfExtensionContext<'a, 'io> {
    doc: &'a Document,
    resources: &'a Resources<'a>,
    scene: &'a Scene,
    projection: &'a Projection<'a>,
    draco_accessors: &'a OnceCell<Result<HashSet<usize>, ImportError>>,
    import: &'a mut ImportContext<'io>,
}

impl fmt::Debug for GltfExtensionContext<'_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GltfExtensionContext")
            .field("mode", &self.mode())
            .field("limits", self.limits())
            .finish_non_exhaustive()
    }
}

impl GltfExtensionContext<'_, '_> {
    /// Borrows the structurally validated scene selected for this import.
    pub fn scene(&self) -> &Scene {
        self.scene
    }

    /// Looks up a source node. Nodes outside the selected scene have no ID.
    pub fn node_id(&self, source: usize) -> Option<NodeId> {
        self.projection.graph.nodes.get(source).copied().flatten()
    }

    /// Looks up a source mesh. Unreferenced meshes have no ID.
    pub fn mesh_id(&self, source: usize) -> Option<MeshId> {
        self.projection.graph.meshes.get(&source).copied()
    }

    /// Looks up a source material in the selected scene.
    pub fn material_id(&self, source: usize) -> Option<MaterialId> {
        self.projection
            .appearance
            .material_ids
            .get(source)
            .copied()
            .flatten()
    }

    /// Looks up a source texture in the selected scene.
    pub fn texture_id(&self, source: usize) -> Option<TextureId> {
        self.projection
            .appearance
            .texture_ids
            .get(source)
            .copied()
            .flatten()
            .map(TextureId)
    }

    /// Looks up a source image in the selected scene.
    pub fn image_id(&self, source: usize) -> Option<ImageId> {
        self.projection
            .images
            .get(source)
            .copied()
            .flatten()
            .map(ImageId)
    }

    /// Returns the import's strictness policy.
    pub fn mode(&self) -> ImportMode {
        self.import.mode()
    }

    /// Returns the import's configured limits.
    pub fn limits(&self) -> &ImportLimits {
        self.import.limits()
    }

    /// Returns a handle to the import's shared byte ledger for extension-owned allocations.
    pub fn budget(&self) -> SharedByteBudget {
        self.import.budget()
    }

    /// Borrows the active cancellation token for extension-owned work.
    pub fn cancellation(&self) -> &CancellationToken {
        self.import.cancellation()
    }

    /// Reports a recoverable extension-specific deviation under the selected import policy.
    pub fn recover(
        &mut self,
        code: &'static str,
        message: impl Into<String>,
        location: Option<SourceLocation>,
    ) -> Result<(), ImportError> {
        self.import.recover(code, message, location)
    }

    /// Checks whether the import has been cancelled.
    pub fn check_cancelled(&self) -> Result<(), ImportError> {
        self.import.check_cancelled()
    }

    /// Borrows an admitted buffer view, with decoded bytes cached for meshopt views.
    /// The underlying buffers and decompression use the same import byte budget as geometry.
    pub fn buffer_view(&mut self, index: usize) -> Result<&[u8], ImportError> {
        self.check_cancelled()?;
        self.resources.view(index, self.import)
    }

    /// Decodes a source accessor under the same byte budget as geometry. Returns normalized
    /// numeric lanes, with sparse patches applied. `max_rows` is the extension's count limit.
    /// With a Draco decoder configured, Draco-mapped accessor IDs anywhere in the document are
    /// unavailable here. Use [`Self::scene`] to access decoded geometry for selected meshes.
    pub fn read_accessor<const N: usize>(
        &mut self,
        index: usize,
        max_rows: usize,
    ) -> Result<Vec<[f64; N]>, ImportError> {
        self.check_cancelled()?;
        let draco_accessors = self
            .draco_accessors
            .get_or_init(|| collect_draco_accessors(self.doc, self.import))
            .as_ref()
            .map_err(Clone::clone)?;
        if draco_accessors.contains(&index) {
            return Err(ImportError::invalid_data(
                "Draco-mapped accessors cannot be read by a glTF extension",
            ));
        }
        let accessor = item(&self.doc.accessors, index, "extension accessor")?;
        if accessor.encoding().0.lanes() != N {
            return Err(ImportError::invalid_data(
                "extension accessor lane count differs from its encoding",
            ));
        }
        ImportLimits::check_count("accessor elements", accessor.count(), max_rows)?;
        self.resources
            .budget()
            .check_array::<[f64; N]>(accessor.count())?;
        let data =
            AccessorData::open(&self.resources.buffers, index, max_rows, false, self.import)?;
        let mut rows = self
            .resources
            .budget()
            .array(accessor.count(), "glTF extension accessor")?;
        data.for_each(self.import, |_, lanes| {
            rows.push(std::array::from_fn(|lane| lanes[lane]));
            Ok(())
        })?;
        Ok(rows)
    }
}

#[derive(Default)]
pub(crate) struct ImportExtensions(HashMap<&'static str, Registered>);

pub(crate) struct Registered {
    pub name: &'static str,
    pub hosts: &'static [GltfExtensionHost],
    handler: Arc<dyn GltfImportExtension>,
}

impl ImportExtensions {
    pub(crate) fn new(options: Option<&GltfOptions>) -> Result<Self, ImportError> {
        let handlers = options
            .map(|options| options.extensions.as_slice())
            .unwrap_or_default();
        let mut registry = HashMap::new();
        try_reserve_map(
            &mut registry,
            handlers.len(),
            "glTF import extension handlers",
        )?;
        for handler in handlers {
            let name = handler.name();
            let valid = name.split_once('_').is_some_and(|(prefix, suffix)| {
                !prefix.is_empty()
                    && prefix
                        .bytes()
                        .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
                    && !suffix.is_empty()
                    && suffix
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            });
            if !valid {
                return Err(ImportError::invalid_data(format!(
                    "invalid glTF extension handler name {name:?}"
                )));
            }
            if supports_extension(name)
                || matches!(
                    name,
                    "VRMC_vrm"
                        | "VRMC_springBone"
                        | "VRMC_springBone_extended_collider"
                        | "VRMC_node_constraint"
                        | "VRMC_materials_mtoon"
                )
            {
                return Err(ImportError::invalid_data(format!(
                    "cannot replace built-in glTF extension {name}"
                )));
            }
            if registry
                .insert(
                    name,
                    Registered {
                        name,
                        hosts: handler.hosts(),
                        handler: handler.clone(),
                    },
                )
                .is_some()
            {
                return Err(ImportError::invalid_data(format!(
                    "duplicate glTF extension handler for {name}"
                )));
            }
        }
        Ok(Self(registry))
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Registered> {
        self.0.get(name)
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingExtension<'a> {
    pub name: &'static str,
    pub site: GltfExtensionSite,
    pub payload: &'a RawValue,
}

pub(crate) struct Projection<'a> {
    pub graph: &'a SceneProjection,
    pub appearance: &'a Appearance,
    pub images: &'a [Option<u32>],
}

impl Projection<'_> {
    fn metadata<'a>(
        &self,
        scene: &'a mut Scene,
        site: GltfExtensionSite,
    ) -> Option<&'a mut MetadataMap> {
        use GltfExtensionSite::*;
        let graph = self.graph;
        let materials = &self.appearance.material_ids;
        match site {
            Document => Some(&mut scene.metadata),
            Node(source) => Some(&mut scene[graph.nodes.get(source).copied().flatten()?].metadata),
            Mesh(source) => Some(&mut scene[*graph.meshes.get(&source)?].metadata),
            Primitive { mesh, primitive } => Some(
                &mut scene[*graph.meshes.get(&mesh)?]
                    .primitives
                    .get_mut(primitive)?
                    .metadata,
            ),
            Material(source)
            | TextureInfo {
                material: source, ..
            } => Some(&mut scene[materials.get(source).copied().flatten()?].metadata),
            Texture(source) => Some(
                &mut scene[TextureId(self.appearance.texture_ids.get(source).copied().flatten()?)]
                    .metadata,
            ),
            Camera(source) => Some(&mut scene[*graph.cameras.get(&source)?].metadata),
            Light(source) => Some(&mut scene[*graph.lights.get(&source)?].metadata),
            Skin(source) => Some(&mut scene[*graph.skins.get(&source)?].metadata),
            Animation(source) => {
                Some(&mut scene.animations[*graph.animations.get(&source)?].metadata)
            }
        }
    }
}

pub(crate) fn read<'a>(
    events: Vec<PendingExtension<'_>>,
    doc: &'a Document,
    resources: &Resources<'a>,
    projection: Projection<'_>,
    scene: &mut Scene,
    import: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    if events.is_empty() {
        return Ok(());
    }
    import.check_cancelled()?;
    scene
        .validate()
        .map_err(baozi_import::ImportErrorKind::Validation)?;
    let draco_accessors = OnceCell::new();
    for event in events {
        import.check_cancelled()?;
        if projection.metadata(scene, event.site).is_none() {
            continue;
        }
        let handler = &doc
            .registered_extensions
            .get(event.name)
            .expect("registered extension event")
            .handler;
        let mut ctx = GltfExtensionContext {
            doc,
            resources,
            scene,
            projection: &projection,
            draco_accessors: &draco_accessors,
            import,
        };
        let value = handler.read(event.site, event.payload.get(), &mut ctx)?;
        import.check_cancelled()?;
        let Some(value) = value else { continue };
        let metadata = projection
            .metadata(scene, event.site)
            .expect("retained extension host");
        let metadata = match event.site {
            GltfExtensionSite::TextureInfo { group, field, .. } => {
                let group = match group {
                    Some(group) => nested_metadata(metadata, group),
                    None => Some(metadata),
                };
                group.and_then(|metadata| nested_metadata(metadata, field))
            }
            _ => Some(metadata),
        };
        if let Some(metadata) = metadata {
            metadata.insert(event.name.into(), value);
        }
    }
    Ok(())
}

fn collect_draco_accessors(
    doc: &Document,
    import: &ImportContext<'_>,
) -> Result<HashSet<usize>, ImportError> {
    let mut accessors = HashSet::new();
    if doc.draco_decoder.is_none() {
        return Ok(accessors);
    }
    for mesh in &doc.meshes {
        import.check_cancelled()?;
        for primitive in &mesh.primitives {
            import.check_cancelled()?;
            for id in primitive.draco_accessor_ids()? {
                if !accessors.contains(&id) {
                    let charge = import
                        .reserve_bytes("glTF Draco accessor IDs", size_of::<usize>() as u64)?;
                    try_reserve_set(&mut accessors, 1, "glTF Draco accessor IDs")?;
                    accessors.insert(id);
                    charge.commit();
                }
            }
        }
    }
    Ok(accessors)
}

fn nested_metadata<'a>(metadata: &'a mut MetadataMap, key: &str) -> Option<&'a mut MetadataMap> {
    match metadata
        .entry(key.into())
        .or_insert_with(|| MetadataValue::Map(MetadataMap::new()))
    {
        MetadataValue::Map(items) => Some(items),
        _ => None,
    }
}
