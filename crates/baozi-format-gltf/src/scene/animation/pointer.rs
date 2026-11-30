use baozi_core::{AnimationValues, GltfAnimationPointer, GltfPointerHost, Scene};
use baozi_import::{Diagnostic, ImportContext, ImportError, ImportMode};
use serde::Deserialize;

use super::{RawTarget, SceneProjection};
use crate::{
    accessor::{AccessorData, Shape},
    materials::Appearance,
    resources::Resources,
    schema::{Document, item},
};

const NAME: &str = "KHR_animation_pointer";

#[derive(Deserialize)]
struct RawPointer<'a> {
    #[serde(borrow)]
    pointer: std::borrow::Cow<'a, str>,
}

pub(super) fn is_pointer(target: &RawTarget) -> bool {
    target.path == "pointer"
        || target
            .extensions
            .as_ref()
            .is_some_and(|extensions| extensions.contains_key(NAME))
}

pub(super) struct Projection<'a> {
    doc: &'a Document,
    appearance: &'a Appearance,
    required: bool,
}

pub(super) enum Resolution {
    Retained(GltfAnimationPointer),
    OutsideScene,
    SkippedTexture,
}

impl<'a> Projection<'a> {
    pub(super) fn new(doc: &'a Document, appearance: &'a Appearance) -> Self {
        let required = doc
            .extensions_required
            .as_ref()
            .is_some_and(|names| names.iter().any(|name| name == NAME));
        Self {
            doc,
            appearance,
            required,
        }
    }

    pub(super) fn resolve(
        &self,
        target: &RawTarget,
        graph: &SceneProjection,
        scene: &Scene,
    ) -> Result<Resolution, ImportError> {
        if target.path != "pointer" || target.node.is_some() {
            return Err(ImportError::invalid_data(
                "requires path 'pointer' and no target node",
            ));
        }
        let raw = target
            .extensions
            .as_ref()
            .and_then(|extensions| extensions.get(NAME))
            .ok_or_else(|| ImportError::invalid_data("has no KHR_animation_pointer payload"))?;
        let raw = serde_json::from_str::<RawPointer<'_>>(raw.get()).map_err(|error| {
            ImportError::invalid_data(format!("has an invalid {NAME} payload: {error}"))
        })?;
        let pointer = GltfAnimationPointer::parse(&raw.pointer).ok_or_else(|| {
            ImportError::invalid_data("has a malformed or unsupported property path")
        })?;
        let host = match pointer.host() {
            GltfPointerHost::Material(source) => {
                let Some(id) = *item(&self.appearance.material_ids, source.index(), "material")?
                else {
                    return Ok(Resolution::OutsideScene);
                };
                let parent = pointer.parent_path();
                let texture_transform = parent.strip_suffix("/extensions/KHR_texture_transform");
                if !self.doc.materials[source.index()].has_pointer_parent(parent)
                    || texture_transform
                        .is_some_and(|slot| !self.texture_transform_defined(source.index(), slot))
                {
                    return Err(ImportError::invalid_data(format!(
                        "{pointer} has no authored parent object"
                    )));
                }
                if self
                    .appearance
                    .skips_texture_pointer(id, parent, texture_transform.is_some())
                {
                    return Ok(Resolution::SkippedTexture);
                }
                Some(GltfPointerHost::Material(id))
            }
            GltfPointerHost::Camera(source) => {
                item(&self.doc.cameras, source.index(), "camera")?;
                graph
                    .cameras
                    .get(&source.index())
                    .copied()
                    .map(GltfPointerHost::Camera)
            }
            GltfPointerHost::Light(source) => {
                if source.index() >= self.doc.pointer_hosts.lights {
                    return Err(ImportError::invalid_data(format!(
                        "light index {} is out of range",
                        source.0
                    )));
                }
                graph
                    .lights
                    .get(&source.index())
                    .copied()
                    .map(GltfPointerHost::Light)
            }
            _ => return Err(ImportError::invalid_data("has an unsupported arena")),
        };
        let Some(projected) = host.and_then(|host| pointer.with_host(host)) else {
            return Ok(Resolution::OutsideScene);
        };
        if projected.base_value(scene).is_none() {
            return Err(ImportError::invalid_data(format!(
                "{pointer} has no supported authored or default value"
            )));
        }
        Ok(Resolution::Retained(projected))
    }

    fn texture_transform_defined(&self, material: usize, slot: &'static str) -> bool {
        let Some((group, slot)) = slot.rsplit_once('/') else {
            return false;
        };
        let group = group
            .strip_prefix('/')
            .map(|group| group.strip_prefix("extensions/").unwrap_or(group));
        self.doc
            .pointer_hosts
            .texture_transforms
            .contains(&(material, group, slot))
    }

    pub(super) fn report_loss(
        &self,
        ctx: &mut ImportContext<'_>,
        clip: usize,
        channel: usize,
        reason: impl std::fmt::Display,
    ) -> Result<(), ImportError> {
        let message = format!("animation pointer in animation {clip} channel {channel} {reason}");
        if self.required || ctx.mode() == ImportMode::Strict {
            return Err(ImportError::invalid_data(message));
        }
        ctx.warn(Diagnostic::warning("gltf-animation-pointer", message));
        Ok(())
    }
}

pub(super) fn read_values(
    doc: &Document,
    resources: &Resources<'_>,
    index: usize,
    count: usize,
    stride: usize,
    pointer: GltfAnimationPointer,
    ctx: &mut ImportContext<'_>,
) -> Result<AnimationValues, ImportError> {
    let output = item(&doc.accessors, index, "animation pointer output accessor")?;
    let (shape, component, normalized) = output.encoding();
    if shape.lanes() != pointer.components()
        || matches!(shape, Shape::Mat2 | Shape::Mat3 | Shape::Mat4)
        || output.count() != count
        || (normalized && component.normalization_divisor().is_none())
    {
        return Err(ImportError::invalid_data(format!(
            "animation pointer output accessor {index} has incompatible format or count for {pointer}"
        )));
    }
    resources
        .budget()
        .check_array::<f32>(super::checked_product(count, pointer.components())?)?;
    let data = AccessorData::open(&resources.buffers, index, count, false, ctx)?;
    match shape {
        Shape::Scalar => Ok(AnimationValues::Scalar(
            rows::<1>(&data, resources, pointer, stride, ctx)?.into_flattened(),
        )),
        Shape::Vec2 => Ok(AnimationValues::Vec2(rows(
            &data, resources, pointer, stride, ctx,
        )?)),
        Shape::Vec3 => Ok(AnimationValues::Vec3(rows(
            &data, resources, pointer, stride, ctx,
        )?)),
        Shape::Vec4 => Ok(AnimationValues::Vec4(rows(
            &data, resources, pointer, stride, ctx,
        )?)),
        _ => Err(ImportError::invalid_data(
            "unsupported animation pointer shape",
        )),
    }
}

fn rows<const N: usize>(
    data: &AccessorData<'_>,
    resources: &Resources<'_>,
    pointer: GltfAnimationPointer,
    stride: usize,
    ctx: &mut ImportContext<'_>,
) -> Result<Vec<[f32; N]>, ImportError> {
    let rows = data.floats(ctx, resources.budget())?;
    for chunk in rows.chunks(stride * 1024) {
        ctx.check_cancelled()?;
        if chunk
            .iter()
            .skip(stride / 2)
            .step_by(stride)
            .any(|row: &[f32; N]| !pointer.accepts_value(row))
        {
            return Err(ImportError::invalid_data(format!(
                "animation pointer sample is outside the valid range for {pointer}"
            )));
        }
    }
    Ok(rows)
}
