use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use baozi_core::{MeshId, MetadataValue, NodeId, Scene, TextureRole};
use serde_json::{Map, Value, map::Entry};

use super::{
    Builder, appearance, extension_metadata_key,
    geometry::MeshVariants,
    graph::{LIGHTS, VISIBILITY},
    insert_extras, invalid,
};
use baozi_export::{CancellationToken, ExportContext, ExportError, ExportMode, ExportOption};

// Reserve built-in glTF names even when an export or a feature configuration does not use them.
const BUILTIN_EXTENSIONS: &[&str] = &[
    "EXT_mesh_gpu_instancing",
    "EXT_meshopt_compression",
    "EXT_texture_webp",
    super::animation::POINTER_EXTENSION,
    "KHR_draco_mesh_compression",
    LIGHTS,
    "KHR_materials_anisotropy",
    "KHR_materials_clearcoat",
    "KHR_materials_diffuse_transmission",
    "KHR_materials_dispersion",
    "KHR_materials_emissive_strength",
    "KHR_materials_ior",
    "KHR_materials_iridescence",
    "KHR_materials_pbrSpecularGlossiness",
    "KHR_materials_sheen",
    "KHR_materials_specular",
    "KHR_materials_transmission",
    "KHR_materials_unlit",
    "KHR_materials_variants",
    "KHR_materials_volume",
    "KHR_mesh_quantization",
    VISIBILITY,
    "KHR_texture_basisu",
    "KHR_texture_transform",
    "KHR_xmp_json_ld",
    "VRM",
    "VRMC_materials_mtoon",
    "VRMC_node_constraint",
    "VRMC_springBone",
    "VRMC_springBone_extended_collider",
    "VRMC_vrm",
];

type MetadataClaims = HashMap<GltfExtensionTarget, HashSet<String>>;

#[derive(Clone)]
pub(super) struct ExtensionLoss<'scene> {
    pub(super) key: &'scene str,
    pub(super) value: &'scene MetadataValue,
    pub(super) code: &'static str,
    pub(super) location: String,
}

impl ExtensionLoss<'_> {
    fn report(&self, ctx: &mut ExportContext<'_>) -> Result<(), ExportError> {
        warn_metadata_loss(ctx, self.code, &self.location, self.key)
    }
}

pub(super) fn warn_metadata_loss(
    ctx: &mut ExportContext<'_>,
    code: &'static str,
    location: &str,
    key: &str,
) -> Result<(), ExportError> {
    ctx.warn_loss(
        code,
        format!("{location} has unsupported extension metadata {key:?}"),
    )
}

#[derive(Default)]
pub(super) struct DeferredMetadata<'scene> {
    by_target: HashMap<GltfExtensionTarget, Vec<ExtensionLoss<'scene>>>,
    order: Vec<GltfExtensionTarget>,
}

impl<'scene> DeferredMetadata<'scene> {
    pub(super) fn push(&mut self, target: GltfExtensionTarget, loss: ExtensionLoss<'scene>) {
        self.by_target
            .entry(target)
            .or_insert_with(|| {
                self.order.push(target);
                Vec::new()
            })
            .push(loss);
    }

    pub(super) fn omit(
        &mut self,
        ctx: &mut ExportContext<'_>,
        target: GltfExtensionTarget,
    ) -> Result<(), ExportError> {
        if let Some(losses) = self.by_target.get_mut(&target) {
            for loss in losses.drain(..) {
                ctx.check_cancelled()?;
                loss.report(ctx)?;
            }
        }
        Ok(())
    }

    pub(super) fn clone_material(
        &mut self,
        source: usize,
        output: usize,
        material: &mut Map<String, Value>,
    ) {
        if self.by_target.is_empty() {
            return;
        }
        self.clone_target(
            GltfExtensionTarget::Material(source),
            GltfExtensionTarget::Material(output),
        );
        for role in appearance::texture_info_roles() {
            if appearance::texture_info_mut(material, role).is_some() {
                self.clone_target(
                    GltfExtensionTarget::TextureInfo {
                        material: source,
                        role,
                    },
                    GltfExtensionTarget::TextureInfo {
                        material: output,
                        role,
                    },
                );
            }
        }
    }

    fn clone_target(&mut self, source: GltfExtensionTarget, output: GltfExtensionTarget) {
        if let Some(losses) = self
            .by_target
            .get(&source)
            .filter(|losses| !losses.is_empty())
            .cloned()
        {
            self.order.push(output);
            self.by_target.insert(output, losses);
        }
    }

    fn losses(&self) -> impl Iterator<Item = (GltfExtensionTarget, &ExtensionLoss<'scene>)> {
        self.order.iter().flat_map(|&target| {
            self.by_target[&target]
                .iter()
                .map(move |loss| (target, loss))
        })
    }

    fn get(&self, target: GltfExtensionTarget, key: &str) -> Option<&'scene MetadataValue> {
        self.by_target
            .get(&target)?
            .iter()
            .find(|loss| loss.key == key)
            .map(|loss| loss.value)
    }

    fn consume(&mut self, target: GltfExtensionTarget, key: &str) {
        if let Some(losses) = self.by_target.get_mut(&target) {
            losses.retain(|loss| loss.key != key);
        }
    }
}

/// Encodes a glTF extension on a validated scene converted to glTF conventions.
pub trait GltfExportExtension: Send + Sync {
    /// Returns this handler's glTF extension name, such as `VENDOR_physics`.
    ///
    /// The prefix uses uppercase ASCII letters or digits, followed by an underscore
    /// and an ASCII alphanumeric or underscore name. Built-in names are reserved.
    fn name(&self) -> &'static str;

    /// Emits this extension after the built-in encoder has created the document's entities.
    ///
    /// A handler may omit its extension when the scene contains no data for it.
    fn export(
        &self,
        scene: &Scene,
        ctx: &mut GltfExportExtensionContext<'_, '_>,
    ) -> Result<(), ExportError>;
}

impl<T: GltfExportExtension + ?Sized> GltfExportExtension for Arc<T> {
    fn name(&self) -> &'static str {
        (**self).name()
    }

    fn export(
        &self,
        scene: &Scene,
        ctx: &mut GltfExportExtensionContext<'_, '_>,
    ) -> Result<(), ExportError> {
        (**self).export(scene, ctx)
    }
}

/// Opt-in glTF export handlers, invoked in registration order.
///
/// Supply this type with [`ExportOptions::with_option`](baozi_export::ExportOptions::with_option).
#[derive(Clone, Default)]
pub struct GltfExportExtensions {
    handlers: Vec<Arc<dyn GltfExportExtension>>,
}

impl ExportOption for GltfExportExtensions {}

impl GltfExportExtensions {
    /// Creates an empty set of handlers.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a handler. Export rejects invalid, reserved, and duplicate names.
    #[must_use]
    pub fn with_extension(mut self, handler: impl GltfExportExtension + 'static) -> Self {
        self.handlers.push(Arc::new(handler));
        self
    }

    pub(super) fn is_empty(&self) -> bool {
        self.handlers.is_empty()
    }
}

impl fmt::Debug for GltfExportExtensions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GltfExportExtensions")
            .field("handler_count", &self.handlers.len())
            .finish()
    }
}

#[derive(Default)]
pub(super) struct RegisteredExtensions {
    handlers: Vec<(&'static str, Arc<dyn GltfExportExtension>)>,
}

impl RegisteredExtensions {
    pub(super) fn prepare(ctx: &ExportContext<'_>) -> Result<Self, ExportError> {
        let Some(options) = ctx.option::<GltfExportExtensions>() else {
            return Ok(Self::default());
        };
        let mut names = HashSet::new();
        let mut handlers = Vec::with_capacity(options.handlers.len());
        for handler in &options.handlers {
            ctx.check_cancelled()?;
            let name = handler.name();
            if name == "extensions"
                || !extension_metadata_key(name)
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return Err(invalid(format!(
                    "invalid glTF export extension name {name:?}"
                )));
            }
            if BUILTIN_EXTENSIONS.contains(&name) {
                return Err(invalid(format!(
                    "glTF export extension name {name:?} is reserved"
                )));
            }
            if !names.insert(name) {
                return Err(invalid(format!(
                    "duplicate glTF export extension name {name:?}"
                )));
            }
            handlers.push((name, Arc::clone(handler)));
        }
        Ok(Self { handlers })
    }

    pub(super) fn contains(&self, name: &str) -> bool {
        self.handlers
            .iter()
            .any(|(registered, _)| *registered == name)
    }

    pub(super) fn defers_extras(&self, key: &str) -> bool {
        !self.handlers.is_empty() && is_namespaced_metadata_key(key)
    }

    pub(super) fn apply<'ctx, 'options>(
        &self,
        mut builder: Builder<'ctx, 'options>,
        scene: &'ctx Scene,
        meshes: &'ctx [MeshVariants],
    ) -> Result<Builder<'ctx, 'options>, ExportError> {
        if self.handlers.is_empty() {
            return Ok(builder);
        }
        // Also detect collisions with any new extension emitted by the built-in encoder.
        if let Some((name, _)) = self
            .handlers
            .iter()
            .find(|(name, _)| builder.used.contains(*name))
        {
            return Err(invalid(format!(
                "glTF export extension name {name:?} is reserved"
            )));
        }

        let mut consumed = MetadataClaims::new();
        for (name, handler) in &self.handlers {
            builder.ctx.check_cancelled()?;
            let mut context = GltfExportExtensionContext {
                builder,
                scene,
                meshes,
                name,
                consumed,
            };
            handler.export(scene, &mut context)?;
            context.check_cancelled()?;
            builder = context.builder;
            consumed = context.consumed;
        }
        for (_, loss) in builder.deferred_metadata.losses() {
            builder.ctx.check_cancelled()?;
            loss.report(builder.ctx)?;
        }
        restore_namespaced_extras(&mut builder, scene, &consumed)?;
        Ok(builder)
    }
}

fn restore_namespaced_extras(
    builder: &mut Builder<'_, '_>,
    scene: &Scene,
    consumed: &MetadataClaims,
) -> Result<(), ExportError> {
    let document = (GltfExtensionTarget::Document, &scene.metadata);
    let nodes = scene
        .nodes_iter()
        .map(|(node, source)| (GltfExtensionTarget::Node(node), &source.metadata));
    for (target, metadata) in std::iter::once(document).chain(nodes) {
        builder.ctx.check_cancelled()?;
        if metadata.is_empty() {
            continue;
        }
        let consumed = consumed.get(&target);
        let remaining = metadata.iter().filter(|(key, _)| {
            is_namespaced_metadata_key(key) && !consumed.is_some_and(|keys| keys.contains(*key))
        });
        let object = target
            .object_mut(&mut builder.root)
            .expect("exported source object");
        insert_extras(builder.ctx, object, None, remaining)?;
    }
    Ok(())
}

/// A glTF object that can host an extension payload.
///
/// `Node` accepts a Baozi source ID. All other indices designate objects already
/// emitted into the glTF document, whose ordering may differ from the source arenas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GltfExtensionTarget {
    /// The document root.
    Document,
    /// A node in the supplied scene.
    Node(NodeId),
    /// An emitted mesh definition. Use [`GltfExportExtensionContext::mesh_index`]
    /// to resolve a source mesh ID.
    Mesh(usize),
    /// A primitive within an emitted mesh.
    Primitive {
        /// The JSON index of the containing mesh.
        mesh: usize,
        /// The JSON index within that mesh's `primitives` array.
        primitive: usize,
    },
    /// An emitted material.
    Material(usize),
    /// An emitted texture.
    Texture(usize),
    /// A texture-info object for a material's emitted texture binding.
    TextureInfo {
        /// The JSON index of the containing material.
        material: usize,
        /// The standard or built-in extension slot for this texture role.
        role: TextureRole,
    },
    /// An emitted camera.
    Camera(usize),
    /// An emitted light in `KHR_lights_punctual`.
    Light(usize),
    /// An emitted skin.
    Skin(usize),
    /// An emitted animation.
    Animation(usize),
}

impl GltfExtensionTarget {
    fn object_mut(self, root: &mut Map<String, Value>) -> Option<&mut Map<String, Value>> {
        match self {
            Self::Document => Some(root),
            Self::Node(node) => array_object(root, "nodes", node.index()),
            Self::Mesh(index) => array_object(root, "meshes", index),
            Self::Primitive { mesh, primitive } => {
                array_object(array_object(root, "meshes", mesh)?, "primitives", primitive)
            }
            Self::Material(index) => array_object(root, "materials", index),
            Self::Texture(index) => array_object(root, "textures", index),
            Self::TextureInfo { material, role } => {
                appearance::texture_info_mut(array_object(root, "materials", material)?, role)
            }
            Self::Camera(index) => array_object(root, "cameras", index),
            Self::Light(index) => {
                let lights = root
                    .get_mut("extensions")?
                    .get_mut(LIGHTS)?
                    .as_object_mut()?;
                array_object(lights, "lights", index)
            }
            Self::Skin(index) => array_object(root, "skins", index),
            Self::Animation(index) => array_object(root, "animations", index),
        }
    }
}

fn array_object<'a>(
    owner: &'a mut Map<String, Value>,
    field: &str,
    index: usize,
) -> Option<&'a mut Map<String, Value>> {
    owner
        .get_mut(field)?
        .as_array_mut()?
        .get_mut(index)?
        .as_object_mut()
}

/// Controlled access to binary data, extension objects, and export policy for one handler.
pub struct GltfExportExtensionContext<'ctx, 'options> {
    builder: Builder<'ctx, 'options>,
    scene: &'ctx Scene,
    meshes: &'ctx [MeshVariants],
    name: &'static str,
    consumed: MetadataClaims,
}

impl fmt::Debug for GltfExportExtensionContext<'_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GltfExportExtensionContext")
            .field("name", &self.name)
            .field("mode", &self.mode())
            .finish_non_exhaustive()
    }
}

impl<'scene> GltfExportExtensionContext<'scene, '_> {
    /// Returns the JSON index of a node in the supplied scene.
    ///
    /// The encoder preserves source node order and appends any generated nodes afterward.
    pub fn node_index(&self, node: NodeId) -> Result<usize, ExportError> {
        self.check_cancelled()?;
        self.scene.node(node).map(|_| node.index()).ok_or_else(|| {
            invalid(format!(
                "glTF extension refers to missing source node {node}"
            ))
        })
    }

    /// Returns the JSON index of the rigid or skinned variant of a source mesh.
    ///
    /// An existing mesh returns `None` when the requested variant was not emitted.
    /// A source mesh ID outside the scene is an error.
    pub fn mesh_index(&self, mesh: MeshId, skinned: bool) -> Result<Option<usize>, ExportError> {
        self.check_cancelled()?;
        self.meshes
            .get(mesh.index())
            .map(|variants| variants.index(skinned))
            .ok_or_else(|| {
                invalid(format!(
                    "glTF extension refers to missing source mesh {mesh}"
                ))
            })
    }

    /// Appends a nonempty opaque payload and returns its JSON `bufferView` index.
    ///
    /// The view has a four-byte-aligned offset in the standard output buffer. The
    /// encoder chooses GLB, a data URI, or a sidecar according to the export destination
    /// and [`GltfBufferLayout`](super::GltfBufferLayout) option.
    pub fn append_buffer_view(&mut self, bytes: &[u8]) -> Result<usize, ExportError> {
        self.check_cancelled()?;
        if bytes.is_empty() {
            return Err(invalid("glTF extension buffer view must be nonempty"));
        }
        self.builder.views.try_reserve(1).map_err(|error| {
            invalid(format!(
                "could not reserve glTF extension buffer view: {error}"
            ))
        })?;
        self.builder.view(bytes, None)
    }

    /// Attaches one JSON object, supplied as text, under this handler's name on an emitted object.
    ///
    /// Success declares the extension in `extensionsUsed` and consumes matching raw metadata
    /// at this exact target. Duplicate attachments, non-object payloads, and missing targets
    /// fail without consuming metadata.
    pub fn attach(
        &mut self,
        target: GltfExtensionTarget,
        payload: &str,
    ) -> Result<(), ExportError> {
        self.attach_payload(target, payload)?;
        self.builder.deferred_metadata.consume(target, self.name);
        Ok(())
    }

    fn attach_payload(
        &mut self,
        target: GltfExtensionTarget,
        payload: &str,
    ) -> Result<(), ExportError> {
        self.check_cancelled()?;
        let payload: Value = serde_json::from_str(payload)
            .map_err(|error| invalid(format!("invalid glTF extension payload: {error}")))?;
        if !payload.is_object() {
            return Err(invalid("glTF extension payload must be a JSON object"));
        }
        if let GltfExtensionTarget::Node(node) = target {
            self.node_index(node)?;
        }
        let owner = target
            .object_mut(&mut self.builder.root)
            .ok_or_else(|| invalid(format!("glTF extension target {target:?} was not emitted")))?;
        let extensions = owner
            .entry("extensions")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or_else(|| {
                invalid(format!(
                    "glTF extension target {target:?} has invalid extensions"
                ))
            })?;
        match extensions.entry(self.name.to_owned()) {
            Entry::Vacant(entry) => entry.insert(payload),
            Entry::Occupied(_) => {
                return Err(invalid(format!(
                    "glTF extension target {target:?} already contains {:?}",
                    self.name
                )));
            }
        };
        self.mark_used();
        Ok(())
    }

    /// Lists this handler's pending raw metadata with its exact emitted targets.
    ///
    /// The values are borrowed from the adapted scene. An exported copy receives its own
    /// target, and an omitted object is not listed. Collect the entries before attaching.
    /// Declaration-only extensions appear as a boolean at [`GltfExtensionTarget::Document`].
    pub fn metadata_targets(
        &self,
    ) -> impl Iterator<Item = (GltfExtensionTarget, &'scene MetadataValue)> + '_ {
        self.builder
            .deferred_metadata
            .losses()
            .filter(|(_, loss)| loss.key == self.name)
            .map(|(target, loss)| (target, loss.value))
    }

    /// Attaches a payload representing an existing metadata key on the target.
    ///
    /// Use this handler's exact extension name for imported metadata on any supported host.
    /// The document and source nodes also accept authored namespaced keys such as
    /// `example:physics`, excluding importer provenance.
    /// A successful attachment consumes the key at that target. Explicitly authored
    /// `extras`, including a same-named entry, retain their values.
    pub fn attach_from_metadata(
        &mut self,
        target: GltfExtensionTarget,
        key: &str,
        payload: &str,
    ) -> Result<(), ExportError> {
        self.check_cancelled()?;
        let valid = if key == self.name {
            self.builder.deferred_metadata.get(target, key).is_some()
        } else if is_namespaced_metadata_key(key) {
            let metadata = match target {
                GltfExtensionTarget::Document => Some(&self.scene.metadata),
                GltfExtensionTarget::Node(node) => {
                    Some(&self.scene.nodes[self.node_index(node)?].metadata)
                }
                _ => None,
            };
            metadata.is_some_and(|metadata| metadata.contains_key(key))
        } else {
            false
        };
        if !valid {
            return Err(invalid(format!(
                "expected existing metadata {key:?} for glTF extension {:?} on {target:?}",
                self.name
            )));
        }
        self.attach_payload(target, payload)?;
        if key == self.name {
            self.builder.deferred_metadata.consume(target, key);
        } else {
            self.consumed
                .entry(target)
                .or_default()
                .insert(key.to_owned());
        }
        Ok(())
    }

    /// Consumes this handler's pending boolean declaration at the document root.
    ///
    /// A `true` marker declares the extension as required. A `false` marker declares
    /// the extension as used. Use this for declaration-only extensions. A missing
    /// marker or a root metadata value other than a boolean is an error.
    pub fn declare_from_metadata(&mut self) -> Result<(), ExportError> {
        self.check_cancelled()?;
        let target = GltfExtensionTarget::Document;
        let Some(MetadataValue::Bool(required)) =
            self.builder.deferred_metadata.get(target, self.name)
        else {
            return Err(invalid(format!(
                "expected a boolean glTF extension declaration for {:?} on the document",
                self.name
            )));
        };
        if *required {
            self.require()?;
        } else {
            self.declare_used()?;
        }
        self.builder.deferred_metadata.consume(target, self.name);
        Ok(())
    }

    /// Declares this extension in `extensionsUsed`, including declaration-only use.
    pub fn declare_used(&mut self) -> Result<(), ExportError> {
        self.check_cancelled()?;
        self.mark_used();
        Ok(())
    }

    /// Declares this extension in both `extensionsUsed` and `extensionsRequired`.
    pub fn require(&mut self) -> Result<(), ExportError> {
        self.declare_used()?;
        self.builder.required.insert(Cow::Borrowed(self.name));
        Ok(())
    }

    fn mark_used(&mut self) {
        self.builder.used.insert(Cow::Borrowed(self.name));
    }

    /// Returns the loss policy selected by the caller.
    pub fn mode(&self) -> ExportMode {
        self.builder.ctx.mode()
    }

    /// Records a diagnostic in Lenient mode or returns an error in Strict mode.
    pub fn warn_loss(
        &mut self,
        code: &'static str,
        message: impl Into<String>,
    ) -> Result<(), ExportError> {
        self.check_cancelled()?;
        self.builder.ctx.warn_loss(code, message)
    }

    /// Borrows the export's cancellation token for cooperative work done by the handler.
    pub fn cancellation(&self) -> &CancellationToken {
        self.builder.ctx.cancellation()
    }

    /// Returns a cancellation error if the export has been cancelled.
    pub fn check_cancelled(&self) -> Result<(), ExportError> {
        self.builder.ctx.check_cancelled()
    }
}

fn is_namespaced_metadata_key(key: &str) -> bool {
    !extension_metadata_key(key.strip_prefix("asset.").unwrap_or(key))
        && key
            .split_once(':')
            .is_some_and(|(namespace, field)| !namespace.is_empty() && !field.is_empty())
}
