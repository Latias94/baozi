use std::collections::BTreeMap;

use baozi_core::{
    AlphaMode, Material, PbrMetallicRoughness, Scene, ShadingModel, TextureBinding, TextureBlendOp,
    TextureId, TextureRole,
};

use super::{invalid, surface_name};
use crate::ModelLedger;
use crate::budget::{overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::lower::bill_material_clone;
use crate::material::{MaterialSlotId, UvScaleMode};
use crate::mesh::PolyMesh;
use crate::ops::surface_atlas::{SurfaceColor, SurfaceTriangle, buffer};
use crate::texture::baked::{GeneratedTextures, ImageSample};

pub(super) struct Palette<'a> {
    sources: Vec<Option<SourceMaterial<'a>>>,
    write_orm: bool,
}

struct SourceMaterial<'a> {
    alpha_mode: AlphaMode,
    pbr: PbrMetallicRoughness,
    samples: Vec<ImageSample<'a>>,
    base_texture: bool,
    orm_texture: bool,
    preserve_orm: bool,
}

pub(super) struct Sampling<'a> {
    pub(super) bake: bool,
    pub(super) reproject: bool,
    pub(super) implicit_rewrap: bool,
    pub(super) decal: bool,
    pub(super) active_faces: Option<&'a [bool]>,
}

impl<'a> Palette<'a> {
    pub(super) fn new(
        scene: &'a Scene,
        generated: &'a GeneratedTextures,
        triangles: &[SurfaceTriangle],
        sampling: Sampling<'_>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let mut sources = buffer(scene.materials.len(), ledger)?;
        sources.resize_with(scene.materials.len(), || None);
        let mut write_orm = sampling.bake;
        ledger.charge_work(triangles.len())?;
        for triangle in triangles {
            control.check()?;
            if sampling
                .active_faces
                .is_some_and(|faces| !faces[triangle.face])
            {
                continue;
            }
            if !triangle.uv0.iter().flatten().all(|uv| uv.is_finite()) {
                return Err(invalid("surface source UV0 must be finite"));
            }
            let index = triangle.material.0 as usize;
            let entry = sources
                .get_mut(index)
                .ok_or_else(|| invalid("surface source material is missing"))?;
            if entry.is_none() {
                let source = SourceMaterial::new(
                    &scene.materials[index],
                    triangle.material,
                    scene,
                    generated,
                    &sampling,
                    ledger,
                    control,
                )?;
                write_orm |= source.orm_texture;
                *entry = Some(source);
            }
        }
        Ok(Self { sources, write_orm })
    }

    fn get(&self, id: MaterialSlotId) -> &SourceMaterial<'a> {
        self.sources[id.0 as usize]
            .as_ref()
            .expect("captured source material")
    }

    pub(super) fn needs_orm(&self) -> bool {
        self.write_orm
    }

    pub(super) fn material_orm(&self, id: MaterialSlotId, painted: bool) -> bool {
        let source = self.get(id);
        source.preserve_orm || (painted && source.orm_texture)
    }

    pub(super) fn material_has_base(&self, id: MaterialSlotId) -> bool {
        self.get(id).base_texture
    }

    pub(super) fn ink_material(&self, id: MaterialSlotId) -> (AlphaMode, bool) {
        let source = self.get(id);
        (source.alpha_mode, source.pbr.metallic > 0.05)
    }

    pub(super) fn sample(
        &self,
        id: MaterialSlotId,
        uv: [f64; 2],
        ledger: &mut ModelLedger,
    ) -> Result<SurfaceColor, ModelError> {
        self.get(id).sample(uv, ledger)
    }
}

impl<'a> SourceMaterial<'a> {
    fn new(
        material: &'a Material,
        slot: MaterialSlotId,
        scene: &'a Scene,
        generated: &'a GeneratedTextures,
        sampling: &Sampling<'_>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        ledger.charge_work(product(material.bindings.len(), 4)?)?;
        if !matches!(
            material.shading_model,
            ShadingModel::PbrMetallicRoughness | ShadingModel::Unlit
        ) || !material.is_valid()
        {
            return Err(invalid(
                "surface baking requires a valid metallic-roughness or unlit material",
            ));
        }
        let pbr = material.pbr_metallic_roughness.unwrap_or_default();
        let base_texture = material.binding(TextureRole::BaseColor).is_some();
        let preserve_orm = sampling.bake
            || (sampling.reproject && material.bindings.iter().any(|b| orm_role(b.role)));
        let orm_texture = preserve_orm || (sampling.decal && pbr.metallic > 0.05);
        let relevant = |b: &TextureBinding| {
            b.role == TextureRole::BaseColor || (orm_texture && orm_role(b.role))
        };
        if sampling.implicit_rewrap {
            for binding in &material.bindings {
                control.check()?;
                if binding.uv_set == 0 && !relevant(binding) {
                    return Err(invalid(format!(
                        "cannot re-unwrap UV0 with a {:?} texture binding on material {:?} (slot {}); apply auto_uv at the intended resolution and gutter before baking or projecting decals",
                        binding.role,
                        material.name.as_deref().unwrap_or("<default>"),
                        slot.0,
                    )));
                }
            }
        }
        let mut samples = buffer(
            material.bindings.iter().filter(|b| relevant(b)).count(),
            ledger,
        )?;
        for &binding in material.bindings.iter().filter(|b| relevant(b)) {
            control.check()?;
            samples.push(ImageSample::new(
                binding,
                scene,
                generated,
                material.name.as_deref(),
                slot.0,
            )?);
        }
        Ok(Self {
            alpha_mode: material.alpha_mode,
            pbr,
            samples,
            base_texture,
            orm_texture,
            preserve_orm,
        })
    }

    fn sample(&self, uv: [f64; 2], ledger: &mut ModelLedger) -> Result<SurfaceColor, ModelError> {
        ledger.charge_bake_work(product(self.samples.len(), 4)?)?;
        let mut base = [1.0; 4];
        let mut orm = [1.0; 3];
        for image in &self.samples {
            let Some(mut sample) = image.sample(uv)? else {
                continue;
            };
            let binding = image.binding();
            let blend = |old, value| layer(binding.blend_op, old, value);
            match binding.role {
                TextureRole::BaseColor => {
                    for channel in &mut sample[..3] {
                        *channel *= binding.strength;
                    }
                    for (value, incoming) in base.iter_mut().zip(sample) {
                        *value = blend(*value, incoming);
                    }
                }
                TextureRole::MetallicRoughness => {
                    orm[2] = blend(orm[2], sample[0]);
                    orm[1] = blend(orm[1], sample[1]);
                }
                TextureRole::Roughness => orm[1] = blend(orm[1], sample[0]),
                TextureRole::Metallic => orm[2] = blend(orm[2], sample[0]),
                TextureRole::Occlusion => {
                    orm[0] = blend(orm[0], 1.0 + binding.strength * (sample[0] - 1.0))
                }
                _ => unreachable!("filtered material roles"),
            }
        }
        for (base, factor) in base.iter_mut().zip(self.pbr.base_color) {
            *base = (*base * factor).clamp(0.0, 1.0);
        }
        orm[1] *= self.pbr.roughness;
        orm[2] *= self.pbr.metallic;
        Ok(SurfaceColor {
            base,
            orm: orm.map(|value| value.clamp(0.0, 1.0)),
        })
    }
}

fn layer(op: TextureBlendOp, old: f32, value: f32) -> f32 {
    match op {
        TextureBlendOp::Multiply => old * value,
        TextureBlendOp::Add => old + value,
        TextureBlendOp::Subtract => old - value,
        TextureBlendOp::Screen => 1.0 - (1.0 - old) * (1.0 - value),
        _ => value,
    }
}

fn orm_role(role: TextureRole) -> bool {
    matches!(
        role,
        TextureRole::MetallicRoughness
            | TextureRole::Occlusion
            | TextureRole::Metallic
            | TextureRole::Roughness
    )
}

pub(super) struct Rebind<'a> {
    pub(super) base: TextureId,
    pub(super) orm: Option<TextureId>,
    pub(super) painted: &'a [bool],
    pub(super) needs_orm: &'a [bool],
    pub(super) name_suffix: &'static str,
}

pub(super) fn rebind(
    mesh: &mut PolyMesh,
    scene: &mut Scene,
    rebind: Rebind<'_>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let mut materials = buffer(scene.materials.len(), ledger)?;
    materials.resize(scene.materials.len(), None);
    ledger.charge_work(mesh.faces.len())?;
    for (face, &painted) in mesh.faces.iter_mut().zip(rebind.painted) {
        control.check()?;
        if !painted {
            continue;
        }
        let index = face.meta.material.0 as usize;
        let slot = &mut materials[index];
        let material = match *slot {
            Some(material) => material,
            None => {
                let orm = rebind.orm.filter(|_| rebind.needs_orm[index]);
                let id = clone_baked_material(
                    scene,
                    index,
                    rebind.base,
                    orm,
                    rebind.name_suffix,
                    ledger,
                    control,
                )?;
                *slot = Some(id);
                id
            }
        };
        face.meta.material = material;
        face.meta.uv_scale_mode = UvScaleMode::AttachedToLocal;
        face.meta.uv_basis = None;
        face.meta.uv_metric_tangents = None;
    }
    Ok(())
}

fn clone_baked_material(
    scene: &mut Scene,
    index: usize,
    base: TextureId,
    orm: Option<TextureId>,
    name_suffix: &str,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<MaterialSlotId, ModelError> {
    let source = &scene.materials[index];
    let id = MaterialSlotId(u32::try_from(scene.materials.len()).map_err(|_| overflow())?);
    bill_material_clone(source, ledger, control)?;
    let mut material = source.clone();
    let base_name = source
        .name
        .as_deref()
        .filter(|name| !name.is_empty())
        .unwrap_or("material");
    material.name = Some(surface_name(base_name, name_suffix, ledger)?);
    ledger.release_memory(source.name.as_ref().map_or(0, String::len));
    material.source_index = None;
    material
        .bindings
        .retain(|b| b.role != TextureRole::BaseColor && !(orm.is_some() && orm_role(b.role)));
    let extra = if orm.is_some() { 3 } else { 1 };
    if material.bindings.len() + extra > material.bindings.capacity() {
        ledger.charge_buffer(material.bindings.len() + extra, size_of::<TextureBinding>())?;
        material
            .bindings
            .try_reserve_exact(extra)
            .map_err(allocation)?;
    }
    let factors = material
        .pbr_metallic_roughness
        .get_or_insert_with(PbrMetallicRoughness::default);
    factors.base_color = [1.0; 4];
    material
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, base));
    if let Some(orm) = orm {
        factors.roughness = 1.0;
        factors.metallic = 1.0;
        material
            .bindings
            .push(TextureBinding::new(TextureRole::MetallicRoughness, orm));
        material
            .bindings
            .push(TextureBinding::new(TextureRole::Occlusion, orm));
    }
    scene.materials.try_reserve_exact(1).map_err(allocation)?;
    scene.add_material(material);
    Ok(id)
}

pub(in crate::compile) fn disambiguate_material_names(
    scene: &mut Scene,
    slots: Vec<usize>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    if slots.is_empty() {
        return Ok(());
    }
    let map_bytes = product(scene.materials.len(), size_of::<(&str, usize)>() + 32)?;
    ledger.charge_memory(map_bytes)?;
    ledger.charge_work(scene.materials.len())?;
    let slot_count = slots.len();
    let mut pending = buffer(slot_count, ledger)?;
    let mut names = BTreeMap::<&str, usize>::new();
    let mut slots = slots.into_iter().peekable();
    // Imported materials may be appended after the surface stacks are evaluated.
    for (index, material) in scene.materials.iter_mut().enumerate() {
        control.check()?;
        if slots.next_if_eq(&index).is_some() {
            pending.push(material.name.as_mut().expect("named surface material"));
        } else if let Some(name) = material.name.as_deref() {
            names.insert(name, 1);
        }
    }
    for name in pending {
        control.check()?;
        if let Some(&first) = names.get(name.as_str()) {
            for index in first.. {
                control.check()?;
                ledger.charge_work(1)?;
                let candidate = surface_name(name, &format!("_{index}"), ledger)?;
                if !names.contains_key(candidate.as_str()) {
                    *names.get_mut(name.as_str()).expect("reserved name") = index + 1;
                    ledger.release_memory(name.len());
                    *name = candidate;
                    break;
                }
                ledger.release_memory(candidate.len());
            }
        }
        names.insert(name, 1);
    }
    drop(names);
    drop(slots);
    ledger.release_memory(map_bytes + slot_count * (size_of::<usize>() + size_of::<&mut String>()));
    Ok(())
}

fn allocation(err: std::collections::TryReserveError) -> ModelError {
    ModelError::new(ModelErrorKind::BudgetExceeded, err.to_string())
}
