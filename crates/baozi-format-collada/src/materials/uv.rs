use std::collections::HashMap;

use baozi_core::{AlphaMode, MaterialId, MetadataValue, Primitive, Scene, TextureRole};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{extra, invalid, reserve_map, xml::Element};

use super::{
    MAX_BINDINGS, Materials, TEXCOORD_SEMANTICS, TRANSPARENT_OPAQUE, append_material,
    copy_material, implicit_uv_set,
};

const DIAGNOSTIC: &str = "collada.texture_coordinates";
type Sets = [Option<u32>; MAX_BINDINGS];

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(crate) struct BoundMaterial {
    base: MaterialId,
    authored_sets: Sets,
}

impl BoundMaterial {
    pub(crate) fn read(
        base: MaterialId,
        instance_material: Element<'_>,
        scene: &Scene,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut bound = Self {
            base,
            authored_sets: [None; MAX_BINDINGS],
        };
        let Some(MetadataValue::Array(semantics)) = scene[base].metadata.get(TEXCOORD_SEMANTICS)
        else {
            return Ok(bound);
        };
        for bind in instance_material.children_named("bind_vertex_input") {
            ctx.check_cancelled()?;
            let Some(semantic) = bind.attr("semantic") else {
                ctx.recover(
                    DIAGNOSTIC,
                    "bind_vertex_input is missing its semantic",
                    None,
                )?;
                continue;
            };
            let matches_semantic = |value: &MetadataValue| matches!(value, MetadataValue::String(text) if text == semantic);
            let Some(first) = semantics.iter().position(matches_semantic) else {
                continue;
            };
            if bound.authored_sets[first].is_some() {
                ctx.recover(
                    DIAGNOSTIC,
                    format!(
                        "multiple bind_vertex_input entries target texture semantic {semantic:?}"
                    ),
                    None,
                )?;
                continue;
            }
            if bind.attr("input_semantic") != Some("TEXCOORD") {
                ctx.recover(DIAGNOSTIC, "a texture semantic must bind to TEXCOORD", None)?;
                continue;
            }
            let Ok(set) = bind.attr("input_set").unwrap_or("0").trim().parse() else {
                ctx.recover(
                    DIAGNOSTIC,
                    "bind_vertex_input input_set must be a u32 index",
                    None,
                )?;
                continue;
            };
            for (slot, value) in bound.authored_sets.iter_mut().zip(semantics) {
                if matches_semantic(value) {
                    *slot = Some(set);
                }
            }
        }
        Ok(bound)
    }
}

#[derive(Default)]
pub(crate) struct UvVariants {
    variants: HashMap<(MaterialId, Sets), MaterialId>,
}

impl UvVariants {
    pub(crate) fn resolve(
        &mut self,
        bound: BoundMaterial,
        primitive: &Primitive,
        materials: &Materials<'_>,
        scene: &mut Scene,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<MaterialId, ImportError> {
        let material = &scene[bound.base];
        let semantics = match material.metadata.get(TEXCOORD_SEMANTICS) {
            Some(MetadataValue::Array(values)) => values.as_slice(),
            _ => &[],
        };
        let mut sets = [None; MAX_BINDINGS];
        for (index, placed) in sets.iter_mut().enumerate().take(material.bindings.len()) {
            let semantic = match semantics.get(index) {
                Some(MetadataValue::String(semantic)) => Some(semantic.as_str()),
                _ => None,
            };
            *placed = resolve_set(primitive, bound.authored_sets[index], semantic, ctx)?;
        }
        if material
            .bindings
            .iter()
            .zip(sets)
            .all(|(binding, set)| Some(binding.uv_set) == set)
        {
            return Ok(bound.base);
        }
        let key = (bound.base, sets);
        if let Some(&id) = self.variants.get(&key) {
            return Ok(id);
        }

        let had_opacity_texture = material.binding(TextureRole::Opacity).is_some();
        let mut material = copy_material(material, budget)?;
        let mut resolved = sets.into_iter();
        material.bindings.retain_mut(|binding| {
            let set = resolved.next().flatten();
            if let Some(set) = set {
                binding.uv_set = set;
            }
            set.is_some()
        });
        if let Some(MetadataValue::Array(semantics)) = material.metadata.get_mut(TEXCOORD_SEMANTICS)
        {
            let mut resolved = sets.into_iter();
            semantics.retain(|_| resolved.next().flatten().is_some());
        }
        if had_opacity_texture && material.binding(TextureRole::Opacity).is_none() {
            material.metadata.remove(TRANSPARENT_OPAQUE);
            if material.legacy.is_none_or(|legacy| legacy.opacity == 1.0)
                && material
                    .pbr_metallic_roughness
                    .is_none_or(|pbr| pbr.base_color[3] == 1.0)
            {
                material.alpha_mode = AlphaMode::Opaque;
            }
        }
        if let Some(source) = materials.extra_source(bound.base) {
            extra::capture(source, &mut material.metadata, budget, ctx)?;
        }
        let id = append_material(scene, material, ctx)?;
        reserve_map(&mut self.variants, budget, "COLLADA material UV variants")?;
        self.variants.insert(key, id);
        Ok(id)
    }
}

fn resolve_set(
    primitive: &Primitive,
    explicit: Option<u32>,
    semantic: Option<&str>,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<u32>, ImportError> {
    let inferred = semantic.map_or(Some(0), implicit_uv_set);
    let authored = explicit.or(inferred);
    if let Some(source) = authored
        && let Some(index) = primitive.texcoords.iter().position(|channel| {
            channel
                .name
                .as_deref()
                .and_then(|name| name.strip_prefix("TEXCOORD_"))
                .and_then(|set| set.parse().ok())
                == Some(source)
        })
    {
        return u32::try_from(index)
            .map(Some)
            .map_err(|_| invalid("texture coordinate index exceeds u32"));
    }

    if explicit.is_none() && primitive.texcoords.len() == 1 {
        return Ok(Some(0));
    }
    let message = if let Some(set) = authored {
        format!("texture binding references absent TEXCOORD set {set}")
    } else if primitive.texcoords.is_empty() {
        "texture binding requires a TEXCOORD input".into()
    } else {
        format!("texture semantic {semantic:?} requires bind_vertex_input")
    };
    ctx.recover(DIAGNOSTIC, message, None)?;
    Ok((!primitive.texcoords.is_empty()).then_some(0))
}
