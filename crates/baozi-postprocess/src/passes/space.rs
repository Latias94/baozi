use baozi_core::{
    Axis, Camera, FrontFaceWinding, Handedness, Light, Material, Primitive, Scene, SceneSpace,
    TextureRole, UvOrigin,
};

mod animation;
mod geometry;
mod mating;
mod node;
mod physics;
mod texture;
mod vrm;

use geometry::flip_primitive_uvs;
pub(super) use geometry::{map_positions, map_rows, reverse_winding};

use super::ordered;
use crate::{PassContext, PostProcessError, PostProcessPass};

/// Converts the scene to a new coordinate, unit, and rendering convention.
/// An unspecified target convention inherits the source where possible. An unspecified source
/// convention uses the target. With neither specified, the declaration stays unknown.
#[derive(Debug, Clone, Copy, PartialEq)]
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

    /// Returns whether the conversion can change only the scene's space declaration.
    ///
    /// Returns an error if either convention cannot define a valid coordinate space.
    pub fn is_identity(&self, source: SceneSpace) -> Result<bool, PostProcessError> {
        let (map, target) = SpaceMap::new(source, self.target)?;
        Ok(map.basis == Basis::IDENTITY
            && map.units == 1.0
            && !self.changes_front_winding(source)
            && !differs(source.uv_origin, target.uv_origin))
    }

    /// Converts the scene and returns the `(clip, channel)` indices of UV pointer tracks
    /// whose original motion could only be approximated or was retained without conversion.
    /// The indices refer to the converted scene and are independent of the diagnostic limit.
    pub fn run_with_uv_animation_losses(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
    ) -> Result<Vec<(usize, usize)>, PostProcessError> {
        let mut losses = Vec::new();
        self.convert(scene, ctx, |clip, channel| {
            losses.try_reserve(1)?;
            losses.push((clip, channel));
            Ok(())
        })?;
        losses.sort_unstable();
        Ok(losses)
    }

    fn convert(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
        uv_animation_loss: impl FnMut(usize, usize) -> Result<(), PostProcessError>,
    ) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        let source = scene.space;
        let (map, target) = SpaceMap::new(source, self.target)?;
        let spatial = map.basis != Basis::IDENTITY || map.units != 1.0;
        let reverse = self.changes_front_winding(source);
        let flip_uv = differs(source.uv_origin, target.uv_origin);
        let physics_edits = if spatial {
            map.physics_edits(&scene.nodes, ctx)?
        } else {
            Vec::new()
        };

        if spatial {
            for node in &mut scene.nodes {
                ctx.check_cancelled()?;
                if let Some(exact) = node.exact_transform_f64() {
                    node.set_transform_f64(map.transform_f64(exact)?);
                } else {
                    node.transform_f64 = None;
                    node.transform = map.transform(node.transform)?;
                }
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
            if map.convert_animations(scene, flip_uv, ctx)? {
                ctx.warn(
                    self.name(),
                    "animation pointer values retained without space conversion",
                );
            }
            map.convert_optics(&mut scene.cameras, &mut scene.lights, ctx)?;
        }
        if flip_uv {
            texture::flip_animations(scene, ctx, self.name(), uv_animation_loss)?;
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
        for edit in physics_edits {
            edit.apply(&mut scene.nodes);
        }
        if (spatial || flip_uv)
            && let Some(vrm) = scene.vrm.as_deref_mut()
        {
            map.convert_vrm(vrm, spatial, flip_uv, ctx)?;
        }
        if spatial {
            map.convert_mating_relations(&mut scene.metadata, ctx)?;
        }
        scene.space = target;
        Ok(())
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
        self.convert(scene, ctx, |_, _| Ok(()))
    }
}

/// Re-parameterizes all texture coordinates across V = 0.5 and changes the UV origin.
///
/// This conjugates texture transforms without changing the image-up tangent frame.
/// Animation pointer channels that cannot express the exact converted transform report a warning.
/// Unspecified UV origins are treated as top-left.
#[derive(Debug, Clone, Copy, Default)]
pub struct FlipUVs;

impl PostProcessPass for FlipUVs {
    fn name(&self) -> &'static str {
        "flip_uvs"
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        texture::flip_animations(scene, ctx, self.name(), |_, _| Ok(()))?;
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
        if let Some(vrm) = scene.vrm.as_deref_mut() {
            vrm::flip_vrm_uvs(vrm, ctx)?;
        }
        scene.space.uv_origin = Some(match scene.space.uv_origin.unwrap_or(UvOrigin::TopLeft) {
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

pub(super) fn scale_optics(
    scale: f64,
    cameras: &mut [Camera],
    lights: &mut [Light],
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    SpaceMap {
        basis: Basis::IDENTITY,
        units: scale,
    }
    .convert_optics(cameras, lights, ctx)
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

    fn direction64(self, value: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|lane| value[self.lanes[lane]] * f64::from(self.signs[lane]))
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
}

pub(super) struct SpaceMap {
    basis: Basis,
    units: f64,
}

impl SpaceMap {
    pub(super) fn new(
        source: SceneSpace,
        target: SceneSpace,
    ) -> Result<(Self, SceneSpace), PostProcessError> {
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

    pub(super) fn point(&self, value: [f64; 3]) -> [f64; 3] {
        self.basis.direction64(value).map(|lane| lane * self.units)
    }

    fn point32(&self, value: [f32; 3]) -> Result<[f32; 3], PostProcessError> {
        narrow_point(value, self.point(value.map(f64::from)))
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
    if let Some(toon) = &mut material.toon {
        if units != 1.0
            && toon.outline_width_mode == baozi_core::ToonOutlineWidthMode::WorldCoordinates
        {
            let width = length(toon.outline_width);
            if !width.is_finite() || width < 0.0 {
                return Err(PostProcessError::invalid(
                    "invalid toon outline width after unit conversion",
                ));
            }
            toon.outline_width = width;
        }
        if flip_uv {
            toon.uv_animation_scroll_y = if toon.uv_animation_scroll_y == 0.0 {
                0.0
            } else {
                -toon.uv_animation_scroll_y
            };
            toon.uv_animation_rotation = if toon.uv_animation_rotation == 0.0 {
                0.0
            } else {
                -toon.uv_animation_rotation
            };
        }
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
            texture::flip_transform(&mut binding.transform)?;
        }
    }
    Ok(())
}
