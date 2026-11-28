use baozi_core::{
    Aabb, AnimationTarget, AnimationValues, AuthoredTransform, Axis, CameraProjection, EulerOrder,
    FrontFaceWinding, Handedness, LightKind, LocalAxes, Mat4, Material, MorphDelta, Positions,
    Primitive, Scene, SceneSpace, TangentBasis, TexcoordValues, TextureRole, TopologyKind,
    UvOrigin,
};

use super::ordered;
use super::topology::{
    CHECK_INTERVAL, checkpoint, fixed_face_corners, replace_faces, validate_topology,
};
use super::vertex_map::{Rows, reserved};
use crate::{PassContext, PostProcessError, PostProcessPass};

/// Converts the scene to a new coordinate, unit, and rendering convention.
/// An unspecified target convention inherits the source where possible. An unspecified source
/// convention uses the target. With neither specified, the declaration stays unknown.
#[derive(Debug, Clone, Copy)]
pub struct ConvertSpace {
    target: SceneSpace,
}

impl ConvertSpace {
    /// Creates a conversion pass with the given target conventions.
    pub const fn new(target: SceneSpace) -> Self {
        Self { target }
    }

    /// Converts to [`SceneSpace::WGPU`].
    pub const fn wgpu() -> Self {
        Self::new(SceneSpace::WGPU)
    }

    /// Converts to [`SceneSpace::VULKAN`].
    pub const fn vulkan() -> Self {
        Self::new(SceneSpace::VULKAN)
    }

    /// Converts to [`SceneSpace::OPENGL`].
    pub const fn opengl() -> Self {
        Self::new(SceneSpace::OPENGL)
    }

    /// Converts to [`SceneSpace::DIRECTX`].
    pub const fn directx() -> Self {
        Self::new(SceneSpace::DIRECTX)
    }

    /// Converts to [`SceneSpace::UNITY`].
    pub const fn unity() -> Self {
        Self::new(SceneSpace::UNITY)
    }

    /// Converts to [`SceneSpace::UNREAL`].
    pub const fn unreal() -> Self {
        Self::new(SceneSpace::UNREAL)
    }

    /// Converts to [`SceneSpace::GLTF`].
    pub const fn gltf() -> Self {
        Self::new(SceneSpace::GLTF)
    }

    /// Converts to [`SceneSpace::BLENDER`].
    pub const fn blender() -> Self {
        Self::new(SceneSpace::BLENDER)
    }

    /// Returns whether the source and target specify different front-face winding.
    pub fn changes_front_winding(&self, source: SceneSpace) -> bool {
        differs(source.front_face_winding, self.target.front_face_winding)
    }
}

impl PostProcessPass for ConvertSpace {
    fn name(&self) -> &'static str {
        "convert_space"
    }

    fn validate(&self, scene: &Scene) -> Result<(), PostProcessError> {
        SpaceMap::new(scene.space, self.target).map(|_| ())
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        let source = scene.space;
        let (map, target) = SpaceMap::new(source, self.target)?;
        let spatial = map.basis != Basis::IDENTITY || map.units != 1.0;
        let reverse = self.changes_front_winding(source);
        let flip_uv = differs(source.uv_origin, target.uv_origin);

        if spatial {
            for node in &mut scene.nodes {
                ctx.check_cancelled()?;
                node.transform = map.transform(node.transform)?;
            }
            for transform in scene
                .mesh_instances
                .iter_mut()
                .filter_map(|instance| instance.instance_transforms.as_mut())
                .flatten()
            {
                ctx.check_cancelled()?;
                *transform = map.transform(*transform)?;
            }
            for skin in &mut scene.skins {
                ctx.check_cancelled()?;
                for matrix in &mut skin.inverse_bind_matrices {
                    *matrix = map.matrix(*matrix)?;
                }
            }
            if map.convert_animations(scene, ctx)? {
                ctx.warn(
                    self.name(),
                    "animation pointer values retained without space conversion",
                );
            }
            map.convert_optics(scene, ctx)?;
        }
        if spatial || reverse || flip_uv {
            let convert = |primitive: &mut Primitive, ctx: &PassContext<'_>| {
                if reverse {
                    reverse_winding(primitive, ctx)?;
                }
                if spatial {
                    map.primitive(primitive, ctx)?;
                }
                if flip_uv {
                    flip_primitive_uvs(primitive, ctx)?;
                }
                Ok(())
            };
            let workers = ordered::primitive_workers(ctx, &scene.meshes, ordered::rows);
            let primitives = ordered::primitives(&mut scene.meshes);
            if workers == 1 {
                for primitive in primitives {
                    ctx.check_cancelled()?;
                    convert(primitive, ctx)?;
                }
            } else {
                ordered::for_each(
                    primitives,
                    ctx,
                    workers,
                    |_, primitive, ctx, edit: &mut Option<Primitive>| {
                        ctx.check_cancelled()?;
                        // Space conversion can fail after editing a stream in place.
                        convert(edit.insert(primitive.clone()), ctx)
                    },
                    ordered::replace,
                )?;
            }
        }
        if map.units != 1.0 || flip_uv {
            for material in &mut scene.materials {
                ctx.check_cancelled()?;
                convert_material(material, map.units, flip_uv)?;
            }
        }
        scene.space = target;
        Ok(())
    }
}

/// Reflects all texture-coordinate channels across V = 0.5.
#[derive(Debug, Clone, Copy, Default)]
pub struct FlipUVs;

impl PostProcessPass for FlipUVs {
    fn name(&self) -> &'static str {
        "flip_uvs"
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        for primitive in scene
            .meshes
            .iter_mut()
            .flat_map(|mesh| &mut mesh.primitives)
        {
            ctx.check_cancelled()?;
            flip_primitive_uvs(primitive, ctx)?;
        }
        for material in &mut scene.materials {
            ctx.check_cancelled()?;
            convert_material(material, 1.0, true)?;
        }
        scene.space.uv_origin = scene.space.uv_origin.map(|origin| match origin {
            UvOrigin::TopLeft => UvOrigin::BottomLeft,
            UvOrigin::BottomLeft => UvOrigin::TopLeft,
        });
        Ok(())
    }
}

pub(super) fn invert_cross_sign(space: SceneSpace) -> bool {
    (space.handedness == Some(Handedness::LeftHanded))
        ^ (space.front_face_winding == Some(FrontFaceWinding::Clockwise))
}

fn differs<T: PartialEq>(source: Option<T>, target: Option<T>) -> bool {
    source.zip(target).is_some_and(|(a, b)| a != b)
}

fn validate_space(space: SceneSpace) -> Result<(), PostProcessError> {
    if space
        .up_axis
        .zip(space.front_axis)
        .is_some_and(|(up, front)| !up.is_orthogonal_to(front))
    {
        return Err(PostProcessError::invalid(
            "up and front axes must be perpendicular",
        ));
    }
    if space
        .unit_scale_to_meters
        .is_some_and(|units| !units.is_finite() || units <= 0.0)
    {
        return Err(PostProcessError::invalid(
            "unit scale must be positive and finite",
        ));
    }
    Ok(())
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
        // If inheritance would introduce a parallel pair, preserve the explicit axis and
        // quarter-turn the counterpart frame when it has both axes.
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
        (None, None) => (PosY, PosZ),
    }
}

/// Each target lane takes one signed source lane.
#[derive(Clone, Copy, PartialEq)]
struct Basis {
    lanes: [usize; 3],
    signs: [i8; 3],
    reflected: bool,
}

impl Basis {
    const IDENTITY: Self = Self {
        lanes: [0, 1, 2],
        signs: [1; 3],
        reflected: false,
    };

    fn new(source: (Axis, Axis), target: (Axis, Axis), reflected: bool) -> Self {
        let frame = |(up, front): (Axis, Axis), side: f32| {
            let (up, front) = (up.as_vec3(), front.as_vec3());
            [
                (up.cross(front) * side).to_array(),
                up.to_array(),
                front.to_array(),
            ]
        };
        let source = frame(source, 1.0);
        let target = frame(target, if reflected { -1.0 } else { 1.0 });
        let mut basis = Self {
            reflected,
            ..Self::IDENTITY
        };
        for (a, b) in source.into_iter().zip(target) {
            let column = a.iter().position(|&v| v != 0.0).expect("signed axis");
            let row = b.iter().position(|&v| v != 0.0).expect("signed axis");
            basis.lanes[row] = column;
            basis.signs[row] = (a[column] * b[row]) as i8;
        }
        basis
    }

    fn direction(self, value: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|lane| f32::from(self.signs[lane]) * value[self.lanes[lane]])
    }

    fn scale(self, value: [f32; 3]) -> [f32; 3] {
        self.lanes.map(|lane| value[lane])
    }

    fn axial(self, value: [f32; 3]) -> [f32; 3] {
        let mapped = self.direction(value);
        if self.reflected {
            mapped.map(|lane| -lane)
        } else {
            mapped
        }
    }

    fn quaternion(self, [x, y, z, w]: [f32; 4]) -> [f32; 4] {
        let [x, y, z] = self.axial([x, y, z]);
        [x, y, z, w]
    }

    fn euler_order(self, order: EulerOrder) -> Result<EulerOrder, PostProcessError> {
        use EulerOrder::{Xyz, Xzy, Yxz, Yzx, Zxy, Zyx};
        let target_lane = |source| {
            self.lanes
                .iter()
                .position(|&lane| lane == source)
                .expect("axis permutation")
        };
        let [x, y, z] = match order {
            Xyz => [0, 1, 2],
            Xzy => [0, 2, 1],
            Yxz => [1, 0, 2],
            Yzx => [1, 2, 0],
            Zxy => [2, 0, 1],
            Zyx => [2, 1, 0],
            _ => return Err(PostProcessError::invalid("unsupported Euler order")),
        }
        .map(target_lane);
        Ok(match [x, y, z] {
            [0, 1, 2] => Xyz,
            [0, 2, 1] => Xzy,
            [1, 0, 2] => Yxz,
            [1, 2, 0] => Yzx,
            [2, 0, 1] => Zxy,
            [2, 1, 0] => Zyx,
            _ => unreachable!("axis permutation"),
        })
    }

    fn axis(self, axis: Axis) -> Axis {
        let source = axis.components();
        signed_axis(std::array::from_fn(|i| {
            source[self.lanes[i]] * self.signs[i]
        }))
    }

    fn local_axes(self, axes: LocalAxes) -> LocalAxes {
        LocalAxes {
            right: self.axis(axes.right),
            up: self.axis(axes.up),
            forward: self.axis(axes.forward),
        }
    }
}

struct SpaceMap {
    basis: Basis,
    units: f64,
}

impl SpaceMap {
    fn new(source: SceneSpace, target: SceneSpace) -> Result<(Self, SceneSpace), PostProcessError> {
        validate_space(source)?;
        validate_space(target)?;
        let source_axes = resolve_axes(source, target);
        let target_axes = resolve_axes(target, source);
        let reflected = differs(source.handedness, target.handedness);
        let units = source
            .unit_scale_to_meters
            .zip(target.unit_scale_to_meters)
            .map_or(1.0, |(a, b)| a / b);
        if units <= 0.0 || !units.is_finite() {
            return Err(PostProcessError::invalid(
                "unit conversion ratio must be positive and finite",
            ));
        }
        let target = SceneSpace {
            up_axis: target.up_axis.or(source.up_axis).map(|_| target_axes.0),
            front_axis: target
                .front_axis
                .or(source.front_axis)
                .map(|_| target_axes.1),
            handedness: target.handedness.or(source.handedness),
            unit_scale_to_meters: target.unit_scale_to_meters.or(source.unit_scale_to_meters),
            front_face_winding: target.front_face_winding.or(source.front_face_winding),
            uv_origin: target.uv_origin.or(source.uv_origin),
        };
        Ok((
            Self {
                basis: Basis::new(source_axes, target_axes, reflected),
                units,
            },
            target,
        ))
    }

    fn point(&self, value: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| {
            value[self.basis.lanes[i]] * f64::from(self.basis.signs[i]) * self.units
        })
    }

    fn point32(&self, value: [f32; 3]) -> Result<[f32; 3], PostProcessError> {
        narrow_point(value, self.point(value.map(f64::from)))
    }

    fn transform(
        &self,
        transform: AuthoredTransform,
    ) -> Result<AuthoredTransform, PostProcessError> {
        Ok(match transform {
            AuthoredTransform::Trs {
                translation,
                rotation,
                scale,
            } => AuthoredTransform::Trs {
                translation: self.point32(translation.into())?.into(),
                rotation: self.basis.quaternion(rotation.into()).into(),
                scale: self.basis.scale(scale.into()).into(),
            },
            AuthoredTransform::Matrix(matrix) => AuthoredTransform::Matrix(self.matrix(matrix)?),
            _ => return Err(PostProcessError::invalid("unsupported local transform")),
        })
    }

    fn matrix(&self, matrix: Mat4) -> Result<Mat4, PostProcessError> {
        // Conjugate by diag(units * basis, 1). For affine matrices the unit ratio
        // cancels in the linear block and only affects translation.
        let input = matrix.columns;
        let [x, y, z, w] = input[3];
        let [tx, ty, tz] = self.point32([x, y, z])?;
        Ok(Mat4::from_cols_array_2d(std::array::from_fn(|col| {
            if col == 3 {
                return [tx, ty, tz, w];
            }
            let sign = f32::from(self.basis.signs[col]);
            let [x, y, z, w] = input[self.basis.lanes[col]];
            let [x, y, z] = self.basis.direction([x, y, z]).map(|v| v * sign);
            [x, y, z, (f64::from(w * sign) / self.units) as f32]
        })))
    }

    fn primitive(&self, p: &mut Primitive, ctx: &PassContext<'_>) -> Result<(), PostProcessError> {
        map_positions(&mut p.positions, ctx, |point| self.point(point))?;
        let direction = |value| self.basis.direction(value);
        for attribute in [&mut p.normals, &mut p.bitangents].into_iter().flatten() {
            map_rows(&mut attribute.values, ctx, |value| Ok(direction(value)))?;
        }
        if let Some(tangents) = &mut p.tangents {
            let reverse_sign = self.basis.reflected && tangents.basis != TangentBasis::Unknown;
            map_rows(&mut tangents.values, ctx, |[x, y, z, w]| {
                let [x, y, z] = direction([x, y, z]);
                Ok([x, y, z, if reverse_sign { -w } else { w }])
            })?;
        }
        for morph in &mut p.morph_deltas {
            if let Some(positions) = &mut morph.positions {
                map_rows(morph_values(positions)?, ctx, |value| self.point32(value))?;
            }
            for delta in [&mut morph.normals, &mut morph.tangents]
                .into_iter()
                .flatten()
            {
                map_rows(morph_values(delta)?, ctx, |value| Ok(direction(value)))?;
            }
        }
        if let Some(bounds) = p.bounds {
            let a = self.point(bounds.min.to_array().map(f64::from));
            let b = self.point(bounds.max.to_array().map(f64::from));
            p.bounds = Aabb::try_from_f64_extrema(
                std::array::from_fn(|i| a[i].min(b[i])),
                std::array::from_fn(|i| a[i].max(b[i])),
            );
        }
        Ok(())
    }

    fn convert_animations(
        &self,
        scene: &mut Scene,
        ctx: &PassContext<'_>,
    ) -> Result<bool, PostProcessError> {
        let mut has_pointer = false;
        for channel in scene
            .animations
            .iter_mut()
            .flat_map(|clip| &mut clip.channels)
        {
            ctx.check_cancelled()?;
            match (&mut channel.target, &mut channel.values) {
                (AnimationTarget::NodeTranslation(_), AnimationValues::Vec3(values)) => {
                    for value in values {
                        *value = self.point32(*value)?;
                    }
                }
                (AnimationTarget::NodeRotation(_), AnimationValues::Quat(values)) => {
                    for value in values {
                        *value = self.basis.quaternion(*value);
                    }
                }
                (AnimationTarget::NodeScale(_), AnimationValues::Vec3(values)) => {
                    for value in values {
                        *value = self.basis.scale(*value);
                    }
                }
                (
                    AnimationTarget::NodeEulerRotation { order, .. },
                    AnimationValues::Vec3(values),
                ) => {
                    *order = self.basis.euler_order(*order)?;
                    for value in values {
                        *value = self.basis.axial(*value);
                    }
                }
                (AnimationTarget::Pointer(_), _) => has_pointer = true,
                _ => {}
            }
        }
        Ok(has_pointer)
    }

    fn convert_optics(
        &self,
        scene: &mut Scene,
        ctx: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let length = |value: f32| (f64::from(value) * self.units) as f32;
        for camera in &mut scene.cameras {
            ctx.check_cancelled()?;
            let source = camera.projection;
            match &mut camera.projection {
                CameraProjection::Perspective { znear, zfar, .. } => {
                    *znear = length(*znear);
                    *zfar = zfar.map(length);
                }
                CameraProjection::Orthographic {
                    xmag,
                    ymag,
                    znear,
                    zfar,
                } => {
                    for extent in [xmag, ymag, znear, zfar] {
                        *extent = length(*extent);
                    }
                }
                _ => return Err(PostProcessError::invalid("unsupported camera projection")),
            }
            if !camera.is_valid() {
                camera.projection = source;
                return Err(PostProcessError::invalid(
                    "invalid camera after unit conversion",
                ));
            }
            camera.local_axes = self.basis.local_axes(camera.local_axes);
        }
        for light in &mut scene.lights {
            ctx.check_cancelled()?;
            let (kind, attenuation) = (light.kind, light.attenuation);
            match &mut light.kind {
                LightKind::Point { range } | LightKind::Spot { range, .. } => {
                    *range = range.map(length)
                }
                LightKind::Area { width, height } => {
                    *width = length(*width);
                    *height = length(*height);
                }
                LightKind::Directional | LightKind::Ambient => {}
                _ => return Err(PostProcessError::invalid("unsupported light kind")),
            }
            if let Some(coefficients) = &mut light.attenuation {
                coefficients.linear = (f64::from(coefficients.linear) / self.units) as f32;
                coefficients.quadratic =
                    (f64::from(coefficients.quadratic) / self.units / self.units) as f32;
            }
            if !light.is_valid() {
                (light.kind, light.attenuation) = (kind, attenuation);
                return Err(PostProcessError::invalid(
                    "invalid light after unit conversion",
                ));
            }
            light.local_axes = self.basis.local_axes(light.local_axes);
        }
        Ok(())
    }
}

fn morph_values(delta: &mut MorphDelta) -> Result<&mut [[f32; 3]], PostProcessError> {
    match delta {
        MorphDelta::Dense(values) | MorphDelta::Sparse { values, .. } => Ok(values),
        _ => Err(PostProcessError::invalid(
            "unsupported morph delta encoding",
        )),
    }
}

fn narrow_point(input: [f32; 3], output: [f64; 3]) -> Result<[f32; 3], PostProcessError> {
    let output = output.map(|value| value as f32);
    if !output.into_iter().all(f32::is_finite) && input.into_iter().all(f32::is_finite) {
        return Err(PostProcessError::invalid(
            "converted position exceeds f32 range",
        ));
    }
    Ok(output)
}

pub(super) fn map_positions(
    positions: &mut Positions,
    ctx: &PassContext<'_>,
    mut map: impl FnMut([f64; 3]) -> [f64; 3],
) -> Result<(), PostProcessError> {
    match positions {
        Positions::F32(values) => {
            map_rows(values, ctx, |value| {
                narrow_point(value, map(value.map(f64::from)))
            })?;
        }
        Positions::F64(values) => {
            for chunk in values.chunks_mut(CHECK_INTERVAL / 2) {
                ctx.check_cancelled()?;
                for value in chunk {
                    let mapped = map(*value);
                    if !mapped.into_iter().all(f64::is_finite)
                        && value.iter().all(|v| v.is_finite())
                    {
                        return Err(PostProcessError::invalid(
                            "converted position exceeds f64 range",
                        ));
                    }
                    *value = mapped;
                }
            }
        }
        _ => return Err(PostProcessError::invalid("unsupported position encoding")),
    }
    Ok(())
}

fn map_rows<T: Copy>(
    values: &mut [T],
    ctx: &PassContext<'_>,
    mut map: impl FnMut(T) -> Result<T, PostProcessError>,
) -> Result<(), PostProcessError> {
    for chunk in values.chunks_mut(CHECK_INTERVAL) {
        ctx.check_cancelled()?;
        for value in chunk {
            *value = map(*value)?;
        }
    }
    Ok(())
}

fn flip_primitive_uvs(p: &mut Primitive, ctx: &PassContext<'_>) -> Result<(), PostProcessError> {
    fn flip<const N: usize>(
        values: &mut [[f32; N]],
        ctx: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        map_rows(values, ctx, |mut uv| {
            uv[1] = 1.0 - uv[1];
            Ok(uv)
        })
    }
    for channel in &mut p.texcoords {
        match &mut channel.values {
            TexcoordValues::Vec2(values) => flip(values, ctx)?,
            TexcoordValues::Vec3(values) => flip(values, ctx)?,
            _ => return Err(PostProcessError::invalid("unsupported UV encoding")),
        }
    }
    if let Some(tangents) = &mut p.tangents
        && tangents.basis != TangentBasis::Unknown
    {
        map_rows(&mut tangents.values, ctx, |[x, y, z, w]| Ok([x, y, z, -w]))?;
    }
    if let Some(bitangents) = &mut p.bitangents {
        map_rows(&mut bitangents.values, ctx, |value| {
            Ok(value.map(|lane| -lane))
        })?;
    }
    Ok(())
}

fn convert_material(
    material: &mut Material,
    units: f64,
    flip_uv: bool,
) -> Result<(), PostProcessError> {
    let length = |value: f32| (f64::from(value) * units) as f32;
    if units != 1.0
        && let Some(volume) = &mut material.volume
    {
        let thickness = length(volume.thickness);
        let distance = volume.attenuation_distance.map(length);
        if !thickness.is_finite() || distance.is_some_and(|d| !d.is_finite() || d <= 0.0) {
            return Err(PostProcessError::invalid(
                "invalid material volume after unit conversion",
            ));
        }
        volume.thickness = thickness;
        volume.attenuation_distance = distance;
    }
    if flip_uv && let Some(anisotropy) = &mut material.anisotropy {
        anisotropy.rotation = -anisotropy.rotation;
    }
    for binding in &mut material.bindings {
        if units != 1.0 && binding.role == TextureRole::Displacement {
            let strength = length(binding.strength);
            if !strength.is_finite() {
                return Err(PostProcessError::invalid(
                    "invalid displacement strength after unit conversion",
                ));
            }
            binding.strength = strength;
        }
        if flip_uv {
            // Conjugate the affine texture map by (u, v) -> (u, 1 - v).
            binding.transform.pivot.y = 1.0 - binding.transform.pivot.y;
            binding.transform.offset.y = -binding.transform.offset.y;
            binding.transform.rotation = -binding.transform.rotation;
        }
    }
    Ok(())
}

pub(super) fn reverse_winding(
    p: &mut Primitive,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if !matches!(
        p.topology,
        TopologyKind::Triangles
            | TopologyKind::TriangleStrip
            | TopologyKind::TriangleFan
            | TopologyKind::Polygons
    ) {
        return Ok(());
    }
    let ctx = Some(ctx);
    validate_topology(p, ctx)?;
    let count = p.corner_count();
    if count == 0 {
        return Ok(());
    }
    let face_count = p.face_count();
    let faces = Rows::range(0..face_count);
    if let Some(sizes) = &p.polygon_face_sizes {
        let mut corners = reserved(count)?;
        let mut start = 0;
        for (face, &size) in sizes.iter().enumerate() {
            checkpoint(ctx, face)?;
            let end = start + size as usize;
            corners.push(start);
            corners.extend((start + 1..end).rev());
            start = end;
        }
        let mut output_sizes = reserved(sizes.len())?;
        output_sizes.extend_from_slice(sizes);
        replace_faces(
            p,
            TopologyKind::Polygons,
            Some(output_sizes),
            &corners,
            faces,
            ctx,
        )
    } else {
        let count_out = face_count
            .checked_mul(3)
            .ok_or_else(|| PostProcessError::invalid("reversed index count overflows"))?;
        let mut corners = reserved(count_out)?;
        for face in 0..face_count {
            checkpoint(ctx, face)?;
            let [a, b, c] = fixed_face_corners(p, face)?;
            corners.extend([a, c, b]);
        }
        replace_faces(p, TopologyKind::Triangles, None, &corners, faces, ctx)
    }
}
