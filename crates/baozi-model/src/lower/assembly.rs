use baozi_core::{
    AnimationTarget, AuthoredTransform, FrontFaceWinding, GeometryRoleFlags, GltfAnimationPointer,
    GltfPointerHost, Handedness, ImageData, ImageId, MaterialId, MetadataValue, Node, NodeId,
    Positions, SamplerId, Scene, TextureId,
};

use super::placement::LinkGeometryRole;
use super::rig::PlacedExternal;
use super::{SceneLowerer, core_matrix, scene_error};
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::{
    convert_external_material_uvs, convert_external_primitive_uvs, orient_external_primitive,
    scene_space_matrix, visit_instances,
};
use crate::material::MaterialSlotId;
use crate::math::{Mat4D, mul};

mod accounting;

pub(crate) use accounting::{bill_material_clone, bill_scene_clone};

impl SceneLowerer<'_> {
    pub(crate) fn finish_collision_filters(&mut self) -> Result<(), ModelError> {
        let pending = std::mem::take(&mut self.pending_collision_filters);
        if pending.is_empty() {
            return Ok(());
        }
        let count = pending.len();
        let pairs = &mut self.scene.collision_filter_pairs;
        self.ledger.charge_buffer(count, size_of::<[NodeId; 2]>())?;
        pairs.try_reserve(count).map_err(|_| overflow())?;
        for (node, name) in pending {
            self.control.check()?;
            let message = match self.named.get(&name) {
                Some(&other) if other != node => {
                    pairs.push([node, other]);
                    self.ledger.release_memory(name.len());
                    continue;
                }
                Some(_) => {
                    format!("rigid_body.disable_collision_with cannot reference itself ({name:?})")
                }
                None => format!(
                    "rigid_body.disable_collision_with references unknown placement {name:?}"
                ),
            };
            let source = self.scene[node]
                .name
                .as_deref()
                .unwrap_or("unnamed placement");
            return Err(ModelError::new(ModelErrorKind::InvalidRecipe, message).at_node(source));
        }
        self.ledger
            .release_memory(count * size_of::<(NodeId, String)>());
        for pair in pairs.iter_mut() {
            self.control.check()?;
            pair.sort_unstable();
        }
        self.ledger
            .charge_work(product(pairs.len(), 1 + pairs.len().ilog2() as usize)?)?;
        pairs.sort_unstable();
        pairs.dedup();
        Ok(())
    }

    pub(crate) fn prune_appearance(&mut self, generated_images: usize) -> Result<(), ModelError> {
        if self.scene.meshes.is_empty() && self.scene.nodes.is_empty() {
            return Ok(());
        }
        let scene = &mut self.scene;
        let ledger = &mut self.ledger;
        let control = self.control;
        // Recipes with only the fallback material do not need a heap remap.
        let mut inline_material = [None];
        let mut material_remap = Vec::new();
        let materials = if scene.materials.len() > 1 {
            material_remap = remap_buffer(scene.materials.len(), ledger)?;
            material_remap.as_mut_slice()
        } else {
            ledger.charge_work(scene.materials.len())?;
            &mut inline_material[..scene.materials.len()]
        };
        let mut textures = remap_buffer(scene.textures.len(), ledger)?;
        let mut images = remap_buffer(scene.images.len(), ledger)?;
        let mut samplers = remap_buffer(scene.samplers.len(), ledger)?;

        for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
            control.check()?;
            ledger.charge_work(1 + primitive.material_variants.len())?;
            for id in primitive
                .material
                .into_iter()
                .chain(primitive.material_variants.iter().map(|&(_, id)| id))
            {
                materials[id.index()] = Some(0);
            }
        }
        for channel in scene.animations.iter().flat_map(|clip| &clip.channels) {
            control.check()?;
            ledger.charge_work(1)?;
            if let Some((_, id)) = material_pointer(&channel.target) {
                materials[id.index()] = Some(0);
            }
        }
        if let Some(vrm) = &scene.vrm {
            for id in vrm.referenced_materials() {
                control.check()?;
                ledger.charge_work(1)?;
                materials[id.index()] = Some(0);
            }
            for id in vrm.referenced_images() {
                images[id.index()] = Some(0);
            }
        }

        compact(&mut scene.materials, materials, |_, _| {});
        for material in &scene.materials {
            control.check()?;
            ledger.charge_work(material.bindings.len())?;
            for binding in &material.bindings {
                textures[binding.texture.index()] = Some(0);
            }
        }
        compact(&mut scene.textures, &mut textures, |_, _| {});
        for texture in &scene.textures {
            control.check()?;
            images[texture.image.index()] = Some(0);
            if let Some(id) = texture.sampler {
                samplers[id.index()] = Some(0);
            }
        }
        compact(&mut scene.images, &mut images, |index, image| {
            if index < generated_images
                && let ImageData::Encoded { bytes, .. } = &image.data
            {
                ledger.release_texture_bytes(bytes.len());
            }
        });
        compact(&mut scene.samplers, &mut samplers, |_, _| {});

        let material_id =
            |id: MaterialId| MaterialId(materials[id.index()].expect("live material"));
        let image_id = |id: ImageId| ImageId(images[id.index()].expect("live image"));
        for primitive in scene
            .meshes
            .iter_mut()
            .flat_map(|mesh| &mut mesh.primitives)
        {
            control.check()?;
            primitive.material = primitive.material.map(material_id);
            for (_, id) in &mut primitive.material_variants {
                *id = material_id(*id);
            }
        }
        for channel in scene
            .animations
            .iter_mut()
            .flat_map(|clip| &mut clip.channels)
        {
            control.check()?;
            if let Some((pointer, old)) = material_pointer(&channel.target) {
                let mapped = material_id(old);
                if mapped != old {
                    let pointer = pointer
                        .with_host(GltfPointerHost::Material(mapped))
                        .expect("material pointer");
                    let path = pointer.to_string();
                    ledger.charge_memory(path.len())?;
                    channel.target = AnimationTarget::Pointer(path);
                }
            }
        }
        if let Some(vrm) = &mut scene.vrm {
            vrm.remap_references(Some, |id| Some(material_id(id)), |id| Some(image_id(id)))
                .map_err(scene_error)?;
        }
        for material in &mut scene.materials {
            control.check()?;
            for binding in &mut material.bindings {
                binding.texture =
                    TextureId(textures[binding.texture.index()].expect("live texture"));
            }
        }
        for texture in &mut scene.textures {
            control.check()?;
            texture.image = image_id(texture.image);
            texture.sampler = texture
                .sampler
                .map(|id| SamplerId(samplers[id.index()].expect("live sampler")));
        }
        ledger.release_memory(
            [material_remap, textures, images, samplers]
                .into_iter()
                .map(|map| map.len() * size_of::<Option<u32>>())
                .sum(),
        );
        Ok(())
    }

    pub(super) fn external(
        &mut self,
        source: &Scene,
        parent: NodeId,
        residual: &Mat4D,
        material: Option<MaterialSlotId>,
        has_collision_proxy: bool,
    ) -> Result<PlacedExternal, ModelError> {
        let mut source = prepare_external(source, &mut self.ledger, self.control)?;
        if has_collision_proxy {
            for instance in &mut source.mesh_instances {
                self.control.check()?;
                instance.collision_role = instance.collision_role & !GeometryRoleFlags::COLLIDER;
            }
        }
        let mat = mul(residual, &scene_space_matrix(source.space)?);
        let mut placement = Node::new();
        placement.name = source.name.take();
        placement.set_transform_f64(core_matrix(&mat)?);
        let authored_metadata = std::mem::take(&mut source.metadata);
        if !authored_metadata.is_empty() {
            placement.metadata.insert(
                "baozi_model_external_metadata".into(),
                MetadataValue::Map(authored_metadata),
            );
        }
        source.space = self.scene.space;
        let roots = source.roots.clone();
        let placement_id = self
            .scene
            .add_child_node(parent, placement)
            .map_err(scene_error)?;
        let map = self.scene.append(source).map_err(scene_error)?;
        for root in roots {
            let id = map[root];
            self.scene[id].parent = Some(placement_id);
            self.scene[placement_id].children.push(id);
        }
        self.scene
            .roots
            .truncate(self.scene.roots.len() - self.scene[placement_id].children.len());
        let materials = &self.scene.materials;
        let material = material.map(|slot| MaterialId::new(slot.0));
        for &id in &map.meshes {
            for primitive in &mut self.scene.meshes[id.index()].primitives {
                super::tangents::prepare(
                    primitive,
                    materials,
                    material,
                    &mut self.ledger,
                    self.control,
                )?;
            }
        }
        Ok(PlacedExternal::new(placement_id, map, Vec::new()))
    }

    pub(super) fn external_on_link(
        &mut self,
        source: &Scene,
        node: NodeId,
        residual: &Mat4D,
        material: Option<MaterialSlotId>,
        role: LinkGeometryRole,
    ) -> Result<PlacedExternal, ModelError> {
        let basis = mul(residual, &scene_space_matrix(source.space)?);
        let mut staged = prepare_external(source, &mut self.ledger, self.control)?;
        staged.space = self.scene.space;
        let mut instances = std::mem::take(&mut staged.mesh_instances);
        self.ledger
            .charge_buffer(instances.len(), size_of::<bool>())?;
        let mut attached = vec![false; instances.len()];
        visit_instances(
            source,
            None,
            &mut self.ledger,
            self.control,
            |placed, ledger| {
                let Some(role) = role.map_role(placed.instance.collision_role) else {
                    return Ok(());
                };
                if placed.instance.skin.is_some() {
                    return Err(ModelError::new(
                        ModelErrorKind::InvalidRecipe,
                        "an external link mesh requires a static placement without skinning",
                    ));
                }
                let instance = &mut instances[placed.id.index()];
                attached[placed.id.index()] = true;
                ledger.charge_buffer(placed.placements().len(), size_of::<AuthoredTransform>())?;
                let mut transforms = Vec::with_capacity(placed.placements().len());
                for local in placed.placements() {
                    self.control.check()?;
                    transforms.push(core_matrix(&mul(&basis, &local))?.to_f32());
                }
                instance.collision_role = role;
                instance.instance_transforms = Some(transforms);
                Ok(())
            },
        )?;
        // Imported node placement is folded into each mesh occurrence at the
        // rest pose. Append only the arenas needed by those mesh occurrences.
        staged.name = None;
        staged.metadata.clear();
        staged.roots.clear();
        staged.nodes.clear();
        staged.cameras.clear();
        staged.lights.clear();
        staged.skins.clear();
        staged.animations.clear();
        staged.vrm = None;
        let mut map = self.scene.append(staged).map_err(scene_error)?;
        let material = material.map(|slot| MaterialId::new(slot.0));
        for mesh in map.meshes.iter().copied() {
            for primitive in &mut self.scene.meshes[mesh.index()].primitives {
                self.control.check()?;
                if let Some(material) = material {
                    primitive.material = Some(material);
                    primitive.material_variants.clear();
                }
                super::tangents::prepare(
                    primitive,
                    &self.scene.materials,
                    material,
                    &mut self.ledger,
                    self.control,
                )?;
            }
        }
        let mut source_names = Vec::new();
        for (active, mut instance) in attached.into_iter().zip(instances) {
            self.control.check()?;
            if active {
                if role != LinkGeometryRole::Collision {
                    let name = &source[instance.node].name;
                    self.ledger.charge_buffer(1, size_of::<Option<String>>())?;
                    self.ledger
                        .charge_memory(name.as_ref().map_or(0, String::len))?;
                    source_names.push(name.clone());
                }
                instance.node = node;
                instance.mesh = map[instance.mesh];
                let id = self
                    .scene
                    .add_mesh_instance(node, instance.mesh)
                    .map_err(scene_error)?;
                self.scene[id] = instance;
                map.mesh_instances.push(id);
            }
        }
        Ok(PlacedExternal::new(node, map, source_names))
    }
}

fn remap_buffer(count: usize, ledger: &mut ModelLedger) -> Result<Vec<Option<u32>>, ModelError> {
    ledger.charge_work(count)?;
    ledger.charge_buffer(count, size_of::<Option<u32>>())?;
    let mut map = Vec::new();
    map.try_reserve_exact(count).map_err(|_| overflow())?;
    map.resize(count, None);
    Ok(map)
}

fn compact<T>(arena: &mut Vec<T>, map: &mut [Option<u32>], mut each: impl FnMut(usize, &T)) {
    let mut next = 0;
    let mut slots = map.iter_mut().enumerate();
    arena.retain(|item| {
        let (index, slot) = slots.next().expect("arena remap slot");
        if slot.is_some() {
            *slot = Some(next);
            next += 1;
            true
        } else {
            each(index, item);
            false
        }
    });
}

fn material_pointer(target: &AnimationTarget) -> Option<(GltfAnimationPointer, MaterialId)> {
    let AnimationTarget::Pointer(path) = target else {
        return None;
    };
    let pointer = GltfAnimationPointer::parse(path)?;
    let GltfPointerHost::Material(id) = pointer.host() else {
        return None;
    };
    Some((pointer, id))
}

fn prepare_external(
    scene: &Scene,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Scene, ModelError> {
    bill_external(scene, ledger, control)?;
    let mut source = scene.clone();
    let space = source.space;
    // A mirrored occurrence carries the basis reflection in its transform.
    let reverse = (space.handedness == Some(Handedness::LeftHanded))
        ^ (space.front_face_winding == Some(FrontFaceWinding::Clockwise));
    for mesh in &mut source.meshes {
        for primitive in &mut mesh.primitives {
            control.check()?;
            if reverse {
                orient_external_primitive(primitive, true, ledger, control)?;
            }
            convert_external_primitive_uvs(space, primitive, control)?;
            if matches!(primitive.positions, Positions::F32(_)) {
                primitive.positions =
                    Positions::F64(std::mem::take(&mut primitive.positions).into_f64_vec());
            }
        }
    }
    convert_external_material_uvs(space, &mut source.materials, control)?;
    Ok(source)
}

fn bill_external(
    scene: &Scene,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    bill_scene_clone(scene, ledger, control)?;
    ledger.charge_instances(scene.nodes.len().checked_add(1).ok_or_else(overflow)?)?;
    ledger.charge_buffer(1, size_of::<Node>())?;
    ledger.charge_buffer(scene.roots.len(), size_of::<NodeId>())?;
    for mesh in &scene.meshes {
        control.check()?;
        for primitive in &mesh.primitives {
            ledger.charge_geometry(primitive.positions.len(), primitive.face_count())?;
            if let Positions::F32(positions) = &primitive.positions {
                ledger.charge_buffer(positions.len(), size_of::<[f64; 3]>())?;
            }
        }
    }
    for instance in &scene.mesh_instances {
        let count = instance.instance_transforms.as_ref().map_or(1, Vec::len);
        ledger.charge_instances(count)?;
        for primitive in &scene[instance.mesh].primitives {
            ledger.charge_geometry(
                product(count, primitive.positions.len())?,
                product(count, primitive.face_count())?,
            )?;
        }
    }
    Ok(())
}
