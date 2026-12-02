use std::collections::{BTreeMap, BTreeSet};

use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationPointerValue, AnimationValues, CameraId,
    GltfAnimationPointer, GltfPointerHost, LightId, MaterialId, Scene, SceneSpace,
};
use serde_json::{Map, Value, json};

use super::super::graph::VISIBILITY;
use super::{Builder, CHECK_ROWS, Graph, MaterialUses, POINTER_EXTENSION};
use baozi_export::{ExportContext, ExportError};

pub(super) struct Projection<'a> {
    material_uses: Option<&'a MaterialUses>,
    materials: BTreeMap<usize, BTreeSet<usize>>,
    source_space: SceneSpace,
}

impl<'a> Projection<'a> {
    pub(super) fn new(materials: &'a MaterialUses, source_space: SceneSpace) -> Self {
        Self {
            material_uses: Some(materials),
            materials: BTreeMap::new(),
            source_space,
        }
    }

    pub(super) fn prepare(
        &mut self,
        builder: &mut Builder<'_, '_>,
        scene: &Scene,
        graph: &Graph,
        channel: &AnimationChannel,
        text: &str,
    ) -> Result<Vec<Target>, ExportError> {
        let Some(pointer) = GltfAnimationPointer::parse(text) else {
            return omit(
                builder.ctx,
                "omitted a malformed or unsupported animation pointer",
            );
        };
        if requires_space_conversion(pointer, self.source_space, scene.space) {
            return omit(
                builder.ctx,
                format!("{pointer} requires animation value conversion into glTF space"),
            );
        }
        let Some(base) = pointer.base_value(scene).filter(|value| {
            if pointer.is_bool() {
                value.as_bool().is_some()
            } else {
                pointer.accepts_value(value.as_slice())
            }
        }) else {
            return omit(
                builder.ctx,
                format!("{pointer} has no supported authored or default value"),
            );
        };
        if !pointer.is_bool() && !pointer.accepts_animated_value(base.as_slice()) {
            return omit(
                builder.ctx,
                format!("{pointer} cannot be animated with its authored base value"),
            );
        }
        if !accepts_samples(builder.ctx, pointer, channel)? {
            return omit(
                builder.ctx,
                format!("{pointer} has an incompatible sample shape or value"),
            );
        }
        let base = match base {
            AnimationPointerValue::Bool(value) => Value::Bool(value),
            AnimationPointerValue::Scalar(value) => json!(value),
            value => json!(value.as_slice()),
        };
        let mut targets = Vec::new();
        if let GltfPointerHost::Material(id) = pointer.host() {
            if let Some(uses) = self.material_uses.take() {
                self.materials = uses.destinations(builder.ctx)?;
            }
            if let Some(destinations) = self.materials.get(&id.index()) {
                for &index in destinations {
                    builder.ctx.check_cancelled()?;
                    let id = MaterialId::try_from(index)
                        .map_err(|_| ExportError::invalid_data("glTF material ID exceeds u32"))?;
                    let mapped = pointer
                        .with_host(GltfPointerHost::Material(id))
                        .expect("material pointer");
                    targets.extend(Target::prepare(builder, mapped, &base)?);
                }
            } else {
                targets.extend(Target::prepare(builder, pointer, &base)?);
            }
        } else if pointer.is_bool() && matches!(pointer.host(), GltfPointerHost::Node(_)) {
            // The graph emits source nodes in arena order and appends attachment nodes afterward.
            targets.push(Target {
                pointer,
                base,
                create_extension: None,
            });
        } else if let Some(mapped) = export_attachment(pointer, graph) {
            targets.extend(Target::prepare(builder, mapped, &base)?);
        } else {
            return omit(
                builder.ctx,
                format!("{pointer} targets an object omitted from glTF"),
            );
        }
        Ok(targets)
    }
}

pub(super) struct Target {
    pointer: GltfAnimationPointer,
    base: Value,
    create_extension: Option<(&'static str, &'static str)>,
}

impl Target {
    fn prepare(
        builder: &mut Builder<'_, '_>,
        pointer: GltfAnimationPointer,
        base: &Value,
    ) -> Result<Option<Self>, ExportError> {
        let Some(object) = host(&mut builder.root, pointer.host()) else {
            return omit(
                builder.ctx,
                format!("{pointer} has no exported glTF target object"),
            );
        };
        let parent = pointer.parent_path();
        if parent == "/extensions/KHR_materials_emissive_strength"
            && object.pointer("/extensions/KHR_materials_unlit").is_some()
        {
            return omit(
                builder.ctx,
                format!(
                    "{pointer} cannot animate emissive strength on a KHR_materials_unlit material"
                ),
            );
        }
        let create_extension =
            if let Some(parent) = object.pointer(parent).and_then(Value::as_object) {
                if parent
                    .get(pointer.property_name())
                    .is_some_and(|value| value != base)
                {
                    return omit(
                        builder.ctx,
                        format!("{pointer} has a different base value in exported glTF"),
                    );
                }
                None
            } else if let Some((
                owner,
                name @ ("KHR_texture_transform" | "KHR_materials_emissive_strength"),
            )) = parent.rsplit_once("/extensions/")
                && object.pointer(owner).is_some_and(Value::is_object)
            {
                Some((owner, name))
            } else {
                return omit(
                    builder.ctx,
                    format!("{pointer} has no exported glTF parent object"),
                );
            };
        Ok(Some(Self {
            pointer,
            base: base.clone(),
            create_extension,
        }))
    }

    pub(super) fn emit(
        self,
        builder: &mut Builder<'_, '_>,
        nodes: &mut [Map<String, Value>],
    ) -> Value {
        let Self {
            pointer,
            base,
            create_extension,
        } = self;
        if let GltfPointerHost::Node(id) = pointer.host() {
            let extensions = nodes[id.index()]
                .entry("extensions")
                .or_insert_with(|| json!({}));
            extensions[VISIBILITY][pointer.property_name()] = base;
            builder.extend(VISIBILITY);
        } else {
            let object = host(&mut builder.root, pointer.host()).expect("prepared pointer host");
            if let Some((owner, name)) = create_extension {
                let owner = object
                    .pointer_mut(owner)
                    .and_then(Value::as_object_mut)
                    .expect("prepared extension parent");
                super::super::extension(owner, name, json!({}));
            }
            let parent = object
                .pointer_mut(pointer.parent_path())
                .and_then(Value::as_object_mut)
                .expect("prepared property parent");
            parent.entry(pointer.property_name()).or_insert(base);
        }
        if let Some((_, name)) = create_extension {
            builder.extend(name);
        }
        builder.extend(POINTER_EXTENSION);
        json!({"path": "pointer", "extensions": {POINTER_EXTENSION: {"pointer": pointer.to_string()}}})
    }
}

fn requires_space_conversion(
    pointer: GltfAnimationPointer,
    source: SceneSpace,
    target: SceneSpace,
) -> bool {
    let units = differs(source.unit_scale_to_meters, target.unit_scale_to_meters);
    let axes = differs(source.handedness, target.handedness)
        || differs(source.up_axis, target.up_axis)
        || differs(source.front_axis, target.front_axis);
    let name = pointer.property_name();
    match pointer.host() {
        GltfPointerHost::Material(_) => {
            units && matches!(name, "attenuationDistance" | "thicknessFactor")
        }
        GltfPointerHost::Camera(_) => {
            (units && matches!(name, "znear" | "zfar"))
                || ((units || axes) && matches!(name, "xmag" | "ymag"))
        }
        GltfPointerHost::Light(_) => units && name == "range",
        _ => false,
    }
}

fn differs<T: PartialEq>(source: Option<T>, target: Option<T>) -> bool {
    source
        .zip(target)
        .is_some_and(|(before, after)| before != after)
}

fn omit<T: Default>(
    ctx: &mut ExportContext<'_>,
    message: impl Into<String>,
) -> Result<T, ExportError> {
    ctx.warn_loss("gltf.animation_pointer", message)?;
    Ok(T::default())
}

fn export_attachment(pointer: GltfAnimationPointer, graph: &Graph) -> Option<GltfAnimationPointer> {
    pointer.with_host(match pointer.host() {
        GltfPointerHost::Camera(id) => GltfPointerHost::Camera(
            CameraId::try_from(graph.camera_ids.get(id.index()).copied().flatten()?).ok()?,
        ),
        GltfPointerHost::Light(id) => GltfPointerHost::Light(
            LightId::try_from(graph.light_ids.get(id.index()).copied().flatten()?).ok()?,
        ),
        _ => return None,
    })
}

fn host(root: &mut Map<String, Value>, host: GltfPointerHost) -> Option<&mut Value> {
    match host {
        GltfPointerHost::Material(id) => root.get_mut("materials")?.get_mut(id.index()),
        GltfPointerHost::Camera(id) => root.get_mut("cameras")?.get_mut(id.index()),
        GltfPointerHost::Light(id) => root
            .get_mut("extensions")?
            .pointer_mut("/KHR_lights_punctual/lights")?
            .get_mut(id.index()),
        _ => None,
    }
}

fn accepts_samples(
    ctx: &ExportContext<'_>,
    pointer: GltfAnimationPointer,
    channel: &AnimationChannel,
) -> Result<bool, ExportError> {
    if pointer.is_bool() {
        return Ok(channel.interpolation == AnimationInterpolation::Step
            && matches!(channel.values, AnimationValues::Bool(_)));
    }
    let stride = match channel.interpolation {
        AnimationInterpolation::Step | AnimationInterpolation::Linear => 1,
        AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier => 3,
        _ => return Ok(false),
    };
    match &channel.values {
        AnimationValues::Scalar(values) => {
            check_keys(ctx, pointer, stride, values, std::slice::from_ref)
        }
        AnimationValues::Vec2(values) => check_keys(ctx, pointer, stride, values, |value| value),
        AnimationValues::Vec3(values) => check_keys(ctx, pointer, stride, values, |value| value),
        AnimationValues::Vec4(values) => check_keys(ctx, pointer, stride, values, |value| value),
        _ => Ok(false),
    }
}

fn check_keys<T>(
    ctx: &ExportContext<'_>,
    pointer: GltfAnimationPointer,
    stride: usize,
    values: &[T],
    components: impl Fn(&T) -> &[f32],
) -> Result<bool, ExportError> {
    for chunk in values.chunks(stride * CHECK_ROWS) {
        ctx.check_cancelled()?;
        if chunk
            .iter()
            .skip(stride / 2)
            .step_by(stride)
            .any(|value| !pointer.accepts_animated_value(components(value)))
        {
            return Ok(false);
        }
    }
    Ok(true)
}
