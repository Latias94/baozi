use std::mem::size_of;

use baozi_core::{
    AuthoredTransform, Axis, Handedness, ImageData, ImageId, Mat4, MaterialId, MaterialVariantId,
    MeshId, NodeId, Quat, SamplerId, Scene, SceneSpace, TextureId, UvOrigin, Vec3,
};
use baozi_import::{AssetPath, ImportError, ImportErrorKind, ImportLimits, ImportMode, IoError};

use crate::build::{Build, invalid, push, reserve_map};

mod streams;

#[derive(Clone, Copy)]
pub(crate) struct MeshTransform {
    pub(crate) scale: Vec3,
    pub(crate) ref_pos: Vec3,
    pub(crate) ref_rotation: Quat,
}

impl Default for MeshTransform {
    fn default() -> Self {
        Self {
            scale: Vec3::ONE,
            ref_pos: Vec3::ZERO,
            ref_rotation: Quat::IDENTITY,
        }
    }
}

impl MeshTransform {
    fn matrix(self) -> Result<Mat4, ImportError> {
        let reference = Mat4::from_trs(self.ref_pos, self.ref_rotation, Vec3::ONE);
        let inverse = reference
            .inverse()
            .ok_or_else(|| invalid("noninvertible mesh reference transform"))?;
        let matrix = Mat4::from_trs(Vec3::ZERO, Quat::IDENTITY, self.scale) * inverse;
        if !matrix.is_finite() || !matrix.is_affine() {
            return Err(invalid("non-finite mesh reference transform"));
        }
        Ok(matrix)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Placement {
    mesh: MeshId,
    local: Mat4,
}

pub(super) fn place(
    build: &mut Build<'_, '_>,
    node: NodeId,
    path: &AssetPath,
    transform: MeshTransform,
    material: Option<MaterialId>,
    diagnostic: &'static str,
) -> Result<(), ImportError> {
    build.ctx.check_cancelled()?;
    let transform = transform.matrix()?;
    let path_copy = build
        .ctx
        .reserve_bytes("robotics mesh path", path.as_str().len() as u64)?;
    let key = (path.clone(), material);
    if !build.placements.contains_key(&key) {
        let placements = load(build, path, material, diagnostic)?;
        reserve_map(&mut build.placements, build.ctx)?;
        build.placements.insert(key.clone(), placements);
        path_copy.commit();
    }
    for index in 0..build.placements[&key].len() {
        build.ctx.check_cancelled()?;
        let placement = build.placements[&key][index];
        let local = transform * placement.local;
        if !local.is_finite() || !local.is_affine() {
            return Err(invalid(
                "nested mesh transform is outside the scene coordinate range",
            ));
        }
        let local = if local == Mat4::IDENTITY {
            AuthoredTransform::IDENTITY
        } else {
            AuthoredTransform::Matrix(local)
        };
        build.place(node, placement.mesh, local)?;
    }
    Ok(())
}

fn load(
    build: &mut Build<'_, '_>,
    path: &AssetPath,
    material: Option<MaterialId>,
    diagnostic: &'static str,
) -> Result<Vec<Placement>, ImportError> {
    if diagnostic == "mjcf.mesh_format"
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("msh"))
    {
        build.ctx.recover(
            diagnostic,
            format!("mesh {path} uses the unsupported MuJoCo binary .msh format"),
            None,
        )?;
        return Ok(Vec::new());
    }
    let child = match build.ctx.import_nested(path) {
        Ok(child) => child,
        Err(error) if matches!(error.kind(), ImportErrorKind::UnknownFormat(_)) => {
            build.ctx.recover(
                diagnostic,
                format!("no scene mesh importer recognized {path}"),
                None,
            )?;
            return Ok(Vec::new());
        }
        Err(error)
            if build.ctx.mode() == ImportMode::Lenient
                && (error.is_not_found()
                    || matches!(error.io_error(), Some(IoError::NoBackend))) =>
        {
            build.ctx.recover(diagnostic, error.to_string(), None)?;
            return Ok(Vec::new());
        }
        Err(error) => return Err(error),
    };
    if child.meshes.is_empty() {
        build.ctx.recover(
            diagnostic,
            format!("nested asset {path} contains no mesh geometry"),
            None,
        )?;
        return Ok(Vec::new());
    }
    if !child.skins.is_empty()
        || !child.animations.is_empty()
        || child
            .meshes
            .iter()
            .any(|mesh| !mesh.morph_targets.is_empty())
    {
        build.ctx.recover(diagnostic, format!("nested asset {path} contains animation or deformation outside the static mesh profile"), None)?;
        return Ok(Vec::new());
    }
    move_geometry(build, child, material)
}

fn move_geometry(
    build: &mut Build<'_, '_>,
    mut child: Scene,
    material: Option<MaterialId>,
) -> Result<Vec<Placement>, ImportError> {
    let change = basis(child.space)?;
    build.budget.charge_arrays(&[
        (
            child.nodes.len(),
            size_of::<Mat4>() + 2 * size_of::<(NodeId, Option<NodeId>)>() + 1,
        ),
        (child.meshes.len(), 1),
    ])?;
    let worlds = child.compute_world_transforms();
    let mut pending = Vec::new();
    let mut used = build
        .budget
        .array(child.meshes.len(), "robotics nested mesh usage")?;
    used.resize(child.meshes.len(), false);
    for placement in child.placements_with_unplaced(&worlds) {
        build.ctx.check_cancelled()?;
        used[placement.mesh.index()] = true;
        push(
            &mut pending,
            (placement.mesh, change * placement.transform),
            build.ctx,
        )?;
    }
    if pending.is_empty() {
        return Ok(Vec::new());
    }
    let count = used.iter().filter(|&&used| used).count();
    ImportLimits::check_count(
        "meshes",
        build.scene.meshes.len().saturating_add(count),
        build.ctx.limits().max_meshes,
    )?;
    let flip_uv = child.space.uv_origin == Some(UvOrigin::TopLeft);
    let resources = Resources::new(&build.scene);
    if material.is_none() {
        resources.move_into(build, &mut child, flip_uv)?;
    }
    let mut mapped = build
        .budget
        .array(child.meshes.len(), "robotics nested mesh remap")?;
    mapped.resize(child.meshes.len(), None);
    for (index, mut mesh) in child
        .meshes
        .into_iter()
        .enumerate()
        .filter(|(index, _)| used[*index])
    {
        build.ctx.check_cancelled()?;
        for primitive in &mut mesh.primitives {
            build.ctx.check_cancelled()?;
            streams::convert(primitive, child.space, &build.budget, build.ctx)?;
            build.budget.count_geometry(
                primitive.positions.len(),
                primitive.indices.as_ref().map_or(0, Vec::len),
            )?;
            if let Some(material) = material {
                primitive.material = Some(material);
                primitive.material_variants.clear();
            } else {
                primitive.material = primitive
                    .material
                    .map(|id| resources.material(id))
                    .transpose()?;
                for (variant, material) in &mut primitive.material_variants {
                    *variant = variant
                        .index()
                        .checked_add(resources.variants)
                        .and_then(|index| MaterialVariantId::try_from(index).ok())
                        .ok_or_else(|| invalid("nested material variant index exceeds u32"))?;
                    *material = resources.material(*material)?;
                }
            }
        }
        mesh.source_index = None;
        mapped[index] = Some(build.add_mesh(mesh)?);
    }
    let mut placements = build
        .budget
        .array(pending.len(), "robotics cached mesh placements")?;
    for (source, local) in pending {
        build.ctx.check_cancelled()?;
        let mesh = mapped[source.index()].ok_or_else(|| invalid("invalid nested mesh index"))?;
        placements.push(Placement { mesh, local });
    }
    Ok(placements)
}

fn basis(source: SceneSpace) -> Result<Mat4, ImportError> {
    let resolve = |axis: Option<Axis>, other: Option<Axis>, fallback: [Axis; 3]| {
        axis.or_else(|| {
            fallback
                .into_iter()
                .find(|candidate| other.is_none_or(|other| candidate.is_orthogonal_to(other)))
        })
        .ok_or_else(|| invalid("incomplete nested mesh basis"))
    };
    let up = resolve(
        source.up_axis,
        source.front_axis,
        [Axis::PosZ, Axis::PosY, Axis::PosX],
    )?
    .as_vec3();
    let front = resolve(
        source.front_axis,
        source.up_axis,
        [Axis::NegY, Axis::PosZ, Axis::PosX],
    )?
    .as_vec3();
    let mut side = up.cross(front);
    if source.handedness == Some(Handedness::LeftHanded) {
        side = side * -1.0;
    }
    // Blender's canonical side, front and up are +X, -Y and +Z respectively.
    let units = source.unit_scale_to_meters.unwrap_or(1.0) as f32;
    if !units.is_finite() || units <= 0.0 {
        return Err(invalid(
            "nested mesh units are outside the scene coordinate range",
        ));
    }
    let mut matrix = Mat4::IDENTITY;
    for (i, column) in matrix.columns[..3].iter_mut().enumerate() {
        *column = [
            side.to_array()[i] * units,
            -front.to_array()[i] * units,
            up.to_array()[i] * units,
            0.0,
        ];
    }
    Ok(matrix)
}

struct Resources {
    materials: usize,
    variants: usize,
    images: usize,
    textures: usize,
    samplers: usize,
}

impl Resources {
    fn new(scene: &Scene) -> Self {
        Self {
            materials: scene.materials.len(),
            variants: scene.material_variants.len(),
            images: scene.images.len(),
            textures: scene.textures.len(),
            samplers: scene.samplers.len(),
        }
    }

    fn material(&self, id: MaterialId) -> Result<MaterialId, ImportError> {
        offset(
            id.index(),
            self.materials,
            "nested material index exceeds u32",
        )
    }

    fn move_into(
        &self,
        build: &mut Build<'_, '_>,
        source: &mut Scene,
        flip_uv: bool,
    ) -> Result<(), ImportError> {
        for mut image in source.images.drain(..) {
            build.ctx.check_cancelled()?;
            if let ImageData::Encoded { bytes, .. } | ImageData::Pixels { bytes, .. } = &image.data
            {
                build.budget.count_image_bytes(bytes.len() as u64)?;
            }
            image.source_index = None;
            push(&mut build.scene.images, image, build.ctx)?;
        }
        for sampler in source.samplers.drain(..) {
            push(&mut build.scene.samplers, sampler, build.ctx)?;
        }
        for mut texture in source.textures.drain(..) {
            build.ctx.check_cancelled()?;
            texture.image = offset::<ImageId>(
                texture.image.index(),
                self.images,
                "nested image index exceeds u32",
            )?;
            texture.sampler = texture
                .sampler
                .map(|id| {
                    offset::<SamplerId>(
                        id.index(),
                        self.samplers,
                        "nested sampler index exceeds u32",
                    )
                })
                .transpose()?;
            push(&mut build.scene.textures, texture, build.ctx)?;
        }
        for mut material in source.materials.drain(..) {
            build.ctx.check_cancelled()?;
            material.source_index = None;
            for binding in &mut material.bindings {
                build.ctx.check_cancelled()?;
                binding.texture = offset::<TextureId>(
                    binding.texture.index(),
                    self.textures,
                    "nested texture index exceeds u32",
                )?;
                if flip_uv {
                    binding.transform.pivot.y = 1.0 - binding.transform.pivot.y;
                    binding.transform.offset.y = -binding.transform.offset.y;
                    binding.transform.rotation = -binding.transform.rotation;
                }
            }
            build.material(material)?;
        }
        for variant in source.material_variants.drain(..) {
            push(&mut build.scene.material_variants, variant, build.ctx)?;
        }
        Ok(())
    }
}

fn offset<Id: TryFrom<usize>>(
    original: usize,
    base: usize,
    message: &'static str,
) -> Result<Id, ImportError> {
    original
        .checked_add(base)
        .and_then(|index| Id::try_from(index).ok())
        .ok_or_else(|| invalid(message))
}
