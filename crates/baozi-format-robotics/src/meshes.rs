use std::mem::size_of;

use baozi_core::{
    AuthoredTransform, Axis, Handedness, ImageData, ImageId, Mat4, MaterialId, MaterialVariantId,
    MeshId, Node, NodeId, Quat, SamplerId, Scene, SceneSpace, TextureId, TextureRole, UvOrigin,
    Vec3,
};
use baozi_import::{AssetPath, ImportError, ImportErrorKind, ImportLimits, ImportMode, IoError};

use crate::build::{Build, GeometryPlacement, invalid, push, reserve_map};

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
    visible: bool,
}

pub(super) fn place(
    build: &mut Build<'_, '_>,
    node: NodeId,
    origin: &AssetPath,
    reference: &str,
    transform: MeshTransform,
    geometry: GeometryPlacement,
    diagnostic: &'static str,
) -> Result<(), ImportError> {
    build.ctx.check_cancelled()?;
    let path = build.ctx.resolve_reference(origin, reference)?;
    let transform = transform.matrix()?;
    let path_copy = build
        .ctx
        .reserve_bytes("robotics mesh path", path.as_str().len() as u64)?;
    let key = (path.clone(), geometry.material);
    if !build.placements.contains_key(&key) {
        let placements = load(
            build,
            origin,
            reference,
            &path,
            geometry.material,
            diagnostic,
        )?;
        reserve_map(&mut build.placements, build.ctx)?;
        build.placements.insert(key.clone(), placements);
        path_copy.commit();
    }
    let mut hidden = None;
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
        let parent = if placement.visible {
            node
        } else if let Some(hidden) = hidden {
            hidden
        } else {
            let mut group = Node::new();
            group.visible = false;
            let id = build.node(Some(node), group)?;
            hidden = Some(id);
            id
        };
        build.place(parent, placement.mesh, local, geometry.role)?;
    }
    Ok(())
}

fn load(
    build: &mut Build<'_, '_>,
    origin: &AssetPath,
    reference: &str,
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
    let child = match build.ctx.import_nested_from(origin, reference) {
        Ok((_, child)) => child,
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
    let space = SpaceMap::to_blender(child.space)?;
    let traversal_row = 2 * size_of::<(NodeId, Option<NodeId>)>() + size_of::<bool>();
    build.budget.charge_arrays(&[
        (
            child.nodes.len(),
            size_of::<Mat4>() + size_of::<bool>() + 2 * traversal_row,
        ),
        (child.meshes.len(), size_of::<bool>()),
    ])?;
    let worlds = child.compute_world_transforms();
    build.ctx.check_cancelled()?;
    let visibility = child.compute_effective_visibility();
    build.ctx.check_cancelled()?;
    let mut placements = Vec::new();
    let mut used = build
        .budget
        .array(child.meshes.len(), "robotics nested mesh usage")?;
    used.resize(child.meshes.len(), false);
    for placement in child.placements_with_unplaced(&worlds) {
        build.ctx.check_cancelled()?;
        used[placement.mesh.index()] = true;
        let local = space.matrix(placement.transform)?;
        push(
            &mut placements,
            Placement {
                mesh: placement.mesh,
                local,
                visible: placement.node.is_none_or(|node| visibility[node.index()]),
            },
            build.ctx,
        )?;
    }
    if placements.is_empty() {
        return Ok(placements);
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
        resources.move_into(build, &mut child, space.units, flip_uv)?;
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
            streams::convert(primitive, &space, child.space, &build.budget, build.ctx)?;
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
    for placement in &mut placements {
        build.ctx.check_cancelled()?;
        placement.mesh =
            mapped[placement.mesh.index()].ok_or_else(|| invalid("invalid nested mesh index"))?;
    }
    Ok(placements)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct SpaceMap {
    lanes: [usize; 3],
    signs: [i8; 3],
    pub(super) reflected: bool,
    pub(super) units: f64,
}

impl SpaceMap {
    fn to_blender(source: SceneSpace) -> Result<Self, ImportError> {
        if source
            .up_axis
            .zip(source.front_axis)
            .is_some_and(|(up, front)| !up.is_orthogonal_to(front))
        {
            return Err(invalid("nested mesh up and front axes are not orthogonal"));
        }
        let units = source.unit_scale_to_meters.unwrap_or(1.0);
        if !units.is_finite() || units <= 0.0 {
            return Err(invalid(
                "nested mesh units are outside the scene coordinate range",
            ));
        }
        let target = SceneSpace::BLENDER;
        let source_axes = resolve_axes(source, target);
        let target_axes = (Axis::PosZ, Axis::NegY);
        let reflected = source.handedness == Some(Handedness::LeftHanded);
        let frame = |(up, front): (Axis, Axis), side: f32| {
            let (up, front) = (up.as_vec3(), front.as_vec3());
            [
                (up.cross(front) * side).to_array(),
                up.to_array(),
                front.to_array(),
            ]
        };
        let src_frame = frame(source_axes, 1.0);
        let dst_frame = frame(target_axes, if reflected { -1.0 } else { 1.0 });
        let mut lanes = [0, 1, 2];
        let mut signs = [1i8; 3];
        for (a, b) in src_frame.into_iter().zip(dst_frame) {
            let column = a.iter().position(|&v| v != 0.0).expect("signed axis");
            let row = b.iter().position(|&v| v != 0.0).expect("signed axis");
            lanes[row] = column;
            signs[row] = (a[column] * b[row]) as i8;
        }
        Ok(Self {
            lanes,
            signs,
            reflected,
            units,
        })
    }

    pub(super) fn is_spatial_identity(self) -> bool {
        self.lanes == [0, 1, 2] && self.signs == [1, 1, 1] && self.units == 1.0
    }

    pub(super) fn point(self, value: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| value[self.lanes[i]] * f64::from(self.signs[i]) * self.units)
    }

    pub(super) fn direction(self, value: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| f32::from(self.signs[i]) * value[self.lanes[i]])
    }

    fn point32(self, value: [f32; 3]) -> Result<[f32; 3], ImportError> {
        let mapped = self.point(value.map(f64::from)).map(|v| v as f32);
        if !mapped.into_iter().all(f32::is_finite) && value.into_iter().all(f32::is_finite) {
            return Err(invalid(
                "nested mesh transform exceeds finite f32 coordinate range",
            ));
        }
        Ok(mapped)
    }

    fn matrix(self, matrix: Mat4) -> Result<Mat4, ImportError> {
        // Conjugate by diag(units * basis, 1) so det(matrix) stays invariant.
        let input = matrix.columns;
        let [x, y, z, w] = input[3];
        let [tx, ty, tz] = self.point32([x, y, z])?;
        Ok(Mat4::from_cols_array_2d(std::array::from_fn(|col| {
            if col == 3 {
                return [tx, ty, tz, w];
            }
            let sign = f32::from(self.signs[col]);
            let [x, y, z, w] = input[self.lanes[col]];
            let [x, y, z] = self.direction([x, y, z]).map(|v| v * sign);
            [x, y, z, (f64::from(w * sign) / self.units) as f32]
        })))
    }
}

fn signed_axis(components: [i8; 3]) -> Axis {
    match components {
        [1, 0, 0] => Axis::PosX,
        [-1, 0, 0] => Axis::NegX,
        [0, 1, 0] => Axis::PosY,
        [0, -1, 0] => Axis::NegY,
        [0, 0, 1] => Axis::PosZ,
        [0, 0, -1] => Axis::NegZ,
        _ => unreachable!("signed unit axis"),
    }
}

fn orthogonal_axis(
    preferred: impl IntoIterator<Item = Axis>,
    fixed: Axis,
    other: Option<Axis>,
) -> Axis {
    preferred
        .into_iter()
        .find(|&axis| {
            axis.is_orthogonal_to(fixed) && other.is_none_or(|other| axis.is_orthogonal_to(other))
        })
        .expect("at least one axis is perpendicular to two signed axes")
}

fn resolve_axes(space: SceneSpace, other: SceneSpace) -> (Axis, Axis) {
    use Axis::{PosX, PosY, PosZ};
    let alternate = |axis: Axis, same_sign| {
        if same_sign {
            signed_axis(axis.components().map(|v| -v))
        } else {
            axis
        }
    };
    let up = space.up_axis.or(other.up_axis);
    let front = space.front_axis.or(other.front_axis);
    match (up, front) {
        (Some(up), Some(front)) if up.is_orthogonal_to(front) => (up, front),
        (Some(up), Some(front)) if space.up_axis.is_some() => {
            let rotated = other.up_axis.map(|axis| alternate(axis, up == front));
            (
                up,
                orthogonal_axis(rotated.into_iter().chain([PosZ, PosY, PosX]), up, None),
            )
        }
        (Some(up), Some(front)) => {
            let rotated = other.front_axis.map(|axis| alternate(axis, up == front));
            (
                orthogonal_axis(rotated.into_iter().chain([PosY, PosZ, PosX]), front, None),
                front,
            )
        }
        (Some(up), None) => (up, orthogonal_axis([PosZ, PosY, PosX], up, other.up_axis)),
        (None, Some(front)) => (
            orthogonal_axis([PosY, PosZ, PosX], front, other.front_axis),
            front,
        ),
        (None, None) => (PosZ, Axis::NegY),
    }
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
        units: f64,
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
        let scale_len = |value: f32| (f64::from(value) * units) as f32;
        for mut material in source.materials.drain(..) {
            build.ctx.check_cancelled()?;
            material.source_index = None;
            if units != 1.0
                && let Some(volume) = &mut material.volume
            {
                let thickness = scale_len(volume.thickness);
                let distance = volume.attenuation_distance.map(scale_len);
                if !thickness.is_finite() || distance.is_some_and(|d| !d.is_finite() || d <= 0.0) {
                    return Err(invalid(
                        "nested material volume exceeds finite range after unit conversion",
                    ));
                }
                volume.thickness = thickness;
                volume.attenuation_distance = distance;
            }
            for binding in &mut material.bindings {
                build.ctx.check_cancelled()?;
                binding.texture = offset::<TextureId>(
                    binding.texture.index(),
                    self.textures,
                    "nested texture index exceeds u32",
                )?;
                if units != 1.0 && binding.role == TextureRole::Displacement {
                    let strength = scale_len(binding.strength);
                    if !strength.is_finite() {
                        return Err(invalid(
                            "nested displacement strength exceeds finite range after unit conversion",
                        ));
                    }
                    binding.strength = strength;
                }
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
