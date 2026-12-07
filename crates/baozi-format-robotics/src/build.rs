use std::{collections::HashMap, fmt::Display, mem::size_of};

use baozi_core::{
    AuthoredTransform, CollisionRole, Image, ImageData, ImageId, LogicalMesh, Material, MaterialId,
    MeshId, MeshInstance, MeshInstanceId, Node, NodeId, Scene, SceneSpace, Texture, TextureId,
};
use baozi_import::util::alloc::{try_reserve_exact, try_reserve_map};
use baozi_import::{
    AssetDependency, AssetPath, DecodeBudget, DependencyKind, Diagnostic, ImageLoadPolicy,
    ImportContext, ImportError, ImportErrorKind, ImportLimits, ImportMode, IoError,
};

use crate::{meshes, meshes::MeshTransform, primitives::Shape};

#[derive(Clone, Copy)]
pub(crate) struct GeometryPlacement {
    pub(crate) material: Option<MaterialId>,
    pub(crate) role: CollisionRole,
}

pub(crate) struct Build<'a, 'io> {
    pub(crate) scene: Scene,
    pub(crate) ctx: &'a mut ImportContext<'io>,
    pub(crate) budget: DecodeBudget,
    pub(super) placements: HashMap<(AssetPath, Option<MaterialId>), Vec<meshes::Placement>>,
    depths: Vec<usize>,
    textures: HashMap<AssetPath, TextureId>,
    #[cfg(feature = "mjcf")]
    joint_names: HashMap<String, bool>,
}

impl<'a, 'io> Build<'a, 'io> {
    pub(crate) fn new(ctx: &'a mut ImportContext<'io>) -> Self {
        let mut scene = Scene::new();
        scene.space = SceneSpace::BLENDER;
        let budget =
            DecodeBudget::new(*ctx.limits(), ctx.budget()).with_resource("robotics decoded bytes");
        Self {
            scene,
            ctx,
            budget,
            placements: HashMap::new(),
            depths: Vec::new(),
            textures: HashMap::new(),
            #[cfg(feature = "mjcf")]
            joint_names: HashMap::new(),
        }
    }

    pub(crate) fn node(
        &mut self,
        parent: Option<NodeId>,
        mut node: Node,
    ) -> Result<NodeId, ImportError> {
        self.ctx.check_cancelled()?;
        let length = self.scene.nodes.len();
        ImportLimits::check_count(
            "nodes",
            length.saturating_add(1),
            self.ctx.limits().max_nodes,
        )?;
        let id = NodeId::try_from(length).map_err(|_| invalid("node index exceeds u32"))?;
        let depth = match parent {
            Some(parent) => self
                .depths
                .get(parent.index())
                .copied()
                .ok_or_else(|| invalid("node parent is missing"))?
                .saturating_add(1),
            None => 1,
        };
        ImportLimits::check_count("node depth", depth, self.ctx.limits().max_depth)?;
        node.parent = parent;
        push(&mut self.scene.nodes, node, self.ctx)?;
        push(&mut self.depths, depth, self.ctx)?;
        let siblings = match parent {
            Some(parent) => &mut self.scene[parent].children,
            None => &mut self.scene.roots,
        };
        push(siblings, id, self.ctx)?;
        Ok(id)
    }

    pub(crate) fn primitive(
        &mut self,
        node: NodeId,
        shape: Shape,
        segments: u32,
        placement: GeometryPlacement,
    ) -> Result<(), ImportError> {
        let (vertices, indices) = shape.counts(segments)?;
        self.budget.count_geometry(vertices, indices)?;
        let mut primitive = shape.build(segments, &self.budget, self.ctx)?;
        primitive.material = placement.material;
        let mut primitives = self.budget.array(1, "robotics mesh primitives")?;
        primitives.push(primitive);
        let mesh = self.add_mesh(LogicalMesh::new(primitives))?;
        self.place(node, mesh, AuthoredTransform::IDENTITY, placement.role)
    }

    pub(super) fn add_mesh(&mut self, mesh: LogicalMesh) -> Result<MeshId, ImportError> {
        let length = self.scene.meshes.len();
        ImportLimits::check_count(
            "meshes",
            length.saturating_add(1),
            self.ctx.limits().max_meshes,
        )?;
        let id = MeshId::try_from(length).map_err(|_| invalid("mesh index exceeds u32"))?;
        push(&mut self.scene.meshes, mesh, self.ctx)?;
        Ok(id)
    }

    pub(super) fn place(
        &mut self,
        node: NodeId,
        mesh: MeshId,
        transform: AuthoredTransform,
        role: CollisionRole,
    ) -> Result<(), ImportError> {
        let length = self.scene.mesh_instances.len();
        let id = MeshInstanceId::try_from(length)
            .map_err(|_| invalid("mesh instance index exceeds u32"))?;
        let mut instance = MeshInstance::new(mesh, node);
        instance.collision_role = role;
        if transform != AuthoredTransform::IDENTITY {
            let mut locals = self.budget.array(1, "robotics mesh placement transform")?;
            locals.push(transform);
            instance.instance_transforms = Some(locals);
        }
        push(&mut self.scene.mesh_instances, instance, self.ctx)?;
        push(&mut self.scene[node].mesh_instances, id, self.ctx)
    }

    pub(crate) fn mesh(
        &mut self,
        node: NodeId,
        origin: &AssetPath,
        reference: &str,
        transform: MeshTransform,
        placement: GeometryPlacement,
        diagnostic: &'static str,
    ) -> Result<(), ImportError> {
        meshes::place(
            self, node, origin, reference, transform, placement, diagnostic,
        )
    }

    #[cfg(feature = "mjcf")]
    pub(crate) fn observe_joint_name(&mut self, name: &str) -> Result<(), ImportError> {
        if let Some(duplicate) = self.joint_names.get_mut(name) {
            *duplicate = true;
        } else {
            reserve_map(&mut self.joint_names, self.ctx)?;
            self.joint_names.insert(copy_text(name, self.ctx)?, false);
        }
        Ok(())
    }

    #[cfg(feature = "mjcf")]
    pub(crate) fn remove_duplicate_joints(&mut self) -> Result<(), ImportError> {
        for node in &mut self.scene.nodes {
            self.ctx.check_cancelled()?;
            if node
                .joint
                .as_ref()
                .is_some_and(|joint| self.joint_names.get(joint.name.as_str()) == Some(&true))
            {
                node.joint = None;
            }
        }
        Ok(())
    }

    pub(crate) fn material(&mut self, material: Material) -> Result<MaterialId, ImportError> {
        let id = MaterialId::try_from(self.scene.materials.len())
            .map_err(|_| invalid("material index exceeds u32"))?;
        push(&mut self.scene.materials, material, self.ctx)?;
        Ok(id)
    }

    pub(crate) fn texture(
        &mut self,
        origin: &AssetPath,
        reference: &str,
    ) -> Result<Option<TextureId>, ImportError> {
        let policy = self.ctx.image_load_policy();
        if policy == ImageLoadPolicy::Skip {
            return Ok(None);
        }
        let path = self.ctx.resolve_reference(origin, reference)?;
        if let Some(&id) = self.textures.get(&path) {
            return Ok(Some(id));
        }
        let media_type = image_media_type(&path)
            .map(|mime| copy_text(mime, self.ctx))
            .transpose()?;
        let uri = copy_text(path.as_str(), self.ctx)?;
        let data = if policy == ImageLoadPolicy::ExternalRefOnly {
            ImageData::External { uri, media_type }
        } else {
            let result = self
                .ctx
                .read_relative_checked(origin, reference, |_, length| {
                    if length == 0 {
                        return Err(invalid("referenced texture is empty"));
                    }
                    self.budget.check_image_bytes(length)
                });
            match result {
                Ok((_, bytes)) => {
                    self.budget.count_image_bytes(bytes.len() as u64)?;
                    ImageData::Encoded {
                        bytes,
                        media_type,
                        uri: Some(uri),
                    }
                }
                Err(error)
                    if self.ctx.mode() == ImportMode::Lenient
                        && (error.is_not_found()
                            || matches!(error.io_error(), Some(IoError::NoBackend))) =>
                {
                    self.ctx
                        .warn(Diagnostic::warning("robotics.texture", error.to_string()));
                    ImageData::External { uri, media_type }
                }
                Err(error) => return Err(error),
            }
        };
        let image = ImageId::try_from(self.scene.images.len())
            .map_err(|_| invalid("image index exceeds u32"))?;
        let id = TextureId::try_from(self.scene.textures.len())
            .map_err(|_| invalid("texture index exceeds u32"))?;
        push(&mut self.scene.images, Image::new(data), self.ctx)?;
        push(&mut self.scene.textures, Texture::new(image), self.ctx)?;
        reserve_map(&mut self.textures, self.ctx)?;
        self.textures.insert(path, id);
        Ok(Some(id))
    }
}

fn image_media_type(path: &AssetPath) -> Option<&'static str> {
    let extension = path.extension()?;
    [
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("webp", "image/webp"),
        ("ktx2", "image/ktx2"),
        ("dds", "image/vnd-ms.dds"),
    ]
    .into_iter()
    .find_map(|(ext, media)| extension.eq_ignore_ascii_case(ext).then_some(media))
}

pub(crate) fn invalid(reason: impl Display) -> ImportError {
    ImportError::invalid_data(format!("robotics: {reason}"))
}

pub(crate) fn copy_text(text: &str, ctx: &ImportContext<'_>) -> Result<String, ImportError> {
    let charge = ctx.reserve_bytes("robotics decoded text", text.len() as u64)?;
    let mut owned = String::new();
    owned
        .try_reserve_exact(text.len())
        .map_err(|_| ImportError::allocation("robotics decoded text", text.len()))?;
    owned.push_str(text);
    charge.commit();
    Ok(owned)
}

pub(crate) fn push<T>(
    array: &mut Vec<T>,
    item: T,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    if array.len() == array.capacity() {
        let count = array.capacity().max(2);
        let bytes = count
            .checked_mul(size_of::<T>())
            .ok_or_else(|| invalid("array size overflow"))?;
        let charge = ctx.reserve_bytes("robotics decoded rows", bytes as u64)?;
        try_reserve_exact(array, count, "robotics decoded rows")?;
        charge.commit();
    }
    array.push(item);
    Ok(())
}

pub(crate) fn reserve_map<K: Eq + std::hash::Hash, V>(
    map: &mut HashMap<K, V>,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    if map.len() == map.capacity() {
        let count = map.capacity().max(4);
        let slot = size_of::<(K, V)>().saturating_add(1).saturating_mul(2);
        let bytes = count
            .checked_mul(slot)
            .ok_or_else(|| invalid("lookup size overflow"))?;
        let charge = ctx.reserve_bytes("robotics decoded lookup", bytes as u64)?;
        try_reserve_map(map, count, "robotics decoded lookup")?;
        charge.commit();
    }
    Ok(())
}

pub(crate) fn record_dependency(
    dependencies: &mut Vec<AssetDependency>,
    origin: &AssetPath,
    reference: &str,
    kind: DependencyKind,
    required: bool,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    ctx.check_cancelled()?;
    if reference.is_empty() {
        return Ok(());
    }
    let resolved = match ctx.resolve_reference(origin, reference) {
        Ok(path) => {
            ctx.reserve_bytes("robotics dependency path", path.as_str().len() as u64)?
                .commit();
            Some(path)
        }
        Err(error)
            if matches!(
                error.kind(),
                ImportErrorKind::Asset { .. }
                    | ImportErrorKind::Reference { .. }
                    | ImportErrorKind::InvalidData { .. }
            ) =>
        {
            None
        }
        Err(error) => return Err(error),
    };
    if dependencies.iter().any(|existing| {
        existing.reference == reference && existing.resolved == resolved && existing.kind == kind
    }) {
        return Ok(());
    }
    push(
        dependencies,
        AssetDependency::new(copy_text(reference, ctx)?, resolved, kind, required),
        ctx,
    )
}
