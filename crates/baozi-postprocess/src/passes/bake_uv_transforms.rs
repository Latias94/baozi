use std::collections::{HashMap, hash_map::Entry};

use baozi_core::{
    Material, MaterialId, MetadataValue, Primitive, Scene, TangentBasis, TexcoordChannel,
    TexcoordValues, TextureBinding, TextureRole, TextureTransform, TopologyKind,
};

use super::{
    float_scale::canonical_f64_bits,
    scene_references::{has_pointer_animation, metadata_map, vrm_referenced},
    tangents::TANGENT_SPACE_TEXTURE_ROLES,
    topology::checkpoint,
    vertex_map::{filled, reserved},
};
use crate::{PassContext, PostProcessError, PostProcessPass};

const NAME: &str = "bake_texture_transforms";

/// Bakes static texture transforms into their UV streams while preserving attribute domains.
/// Shared or variant materials are specialized for each distinct binding layout as necessary.
/// Animated or view-space bindings and transforms that would invalidate a required tangent
/// frame remain on the material, with a diagnostic.
#[derive(Debug, Default, Clone, Copy)]
pub struct BakeTextureTransforms;

impl PostProcessPass for BakeTextureTransforms {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        if !scene.materials.iter().any(uses_transform) {
            return Ok(());
        }
        if has_pointer_animation(scene) {
            context.warn(
                NAME,
                "preserved texture transforms targeted by opaque animation pointers",
            );
            return Ok(());
        }
        let mut animated = filled(scene.materials.len(), false)?;
        vrm_referenced(&scene.metadata, "materials", &mut animated);
        for (material, animated) in scene.materials.iter().zip(&mut animated) {
            *animated |= mtoon_animates_uvs(material);
        }
        let mut materials = MaterialEdits::new(scene.materials.len())?;
        let mut edits = Vec::new();
        for (mesh_index, mesh) in scene.meshes.iter().enumerate() {
            for (primitive_index, primitive) in mesh.primitives.iter().enumerate() {
                context.check_cancelled()?;
                if let Some(edit) = bake_primitive(
                    primitive,
                    &scene.materials,
                    &animated,
                    &mut materials,
                    context,
                )? {
                    edits.try_reserve(1)?;
                    edits.push((mesh_index, primitive_index, edit));
                }
            }
        }

        for (mesh, primitive, edit) in &edits {
            scene.meshes[*mesh].primitives[*primitive]
                .texcoords
                .try_reserve(edit.extra_channels)?;
        }
        let version_ids = materials.apply(&mut scene.materials, context)?;
        for (mesh, primitive, edit) in edits {
            edit.apply(&mut scene.meshes[mesh].primitives[primitive], &version_ids);
        }
        Ok(())
    }
}

fn uses_transform(material: &Material) -> bool {
    material
        .bindings
        .iter()
        .any(|binding| binding.transform != TextureTransform::IDENTITY)
}

fn has_untextured_anisotropy(material: &Material) -> bool {
    material
        .anisotropy
        .is_some_and(|factors| factors.strength > 0.0)
        && !material
            .bindings
            .iter()
            .any(|binding| binding.role == TextureRole::Anisotropy)
}

fn mtoon_animates_uvs(material: &Material) -> bool {
    material
        .metadata
        .get("VRMC_materials_mtoon")
        .and_then(metadata_map)
        .is_some_and(|mtoon| {
            [
                "uvAnimationScrollXSpeedFactor",
                "uvAnimationScrollYSpeedFactor",
                "uvAnimationRotationSpeedFactor",
            ]
            .iter()
            .any(|&key| match mtoon.get(key) {
                Some(MetadataValue::Float(v)) => *v != 0.0,
                Some(MetadataValue::Int(v)) => *v != 0,
                Some(MetadataValue::Uint(v)) => *v != 0,
                _ => false,
            })
        })
}

fn bake_primitive(
    primitive: &Primitive,
    materials: &[Material],
    animated: &[bool],
    versions: &mut MaterialEdits,
    context: &mut PassContext<'_>,
) -> Result<Option<PrimitiveEdit>, PostProcessError> {
    let mut ids =
        reserved(primitive.material_variants.len() + usize::from(primitive.material.is_some()))?;
    ids.extend(primitive.material);
    ids.extend(
        primitive
            .material_variants
            .iter()
            .map(|&(_, material)| material),
    );
    ids.sort_unstable();
    ids.dedup();
    if !ids
        .iter()
        .any(|id| materials.get(id.index()).is_some_and(uses_transform))
    {
        for id in ids {
            versions.keep_original(id)?;
        }
        return Ok(None);
    }

    let mut uvs = UvEdits::new(&primitive.texcoords)?;
    let tangent_uvs = TangentUvRequirements::new(primitive, &ids, materials, animated);
    let mut changed = Vec::new();
    for id in ids {
        let material = materials.get(id.index()).ok_or_else(invalid_material)?;
        let mut bindings = Vec::new();
        for (index, binding) in material.bindings.iter().enumerate() {
            checkpoint(Some(context), index)?;
            if let Some(edit) = uvs.request(binding, animated[id.index()], &tangent_uvs, context)? {
                bindings.try_reserve(1)?;
                bindings.push((index, edit));
            }
        }
        if bindings.is_empty() {
            versions.keep_original(id)?;
        } else {
            changed.try_reserve(1)?;
            changed.push((id, bindings));
        }
    }
    if changed.is_empty() {
        return Ok(None);
    }

    let extra_channels = uvs.assign_destinations(context)?;
    let mut materials_for_primitive = reserved(changed.len())?;
    for (id, bindings) in changed {
        let mut updates = reserved(bindings.len())?;
        for (index, edit) in bindings {
            updates.push((index, uvs.projected[edit].destination));
        }
        let version = versions.intern(id, &materials[id.index()], updates)?;
        materials_for_primitive.push((id, version));
    }
    Ok(Some(PrimitiveEdit {
        channels: uvs.projected,
        extra_channels,
        materials: materials_for_primitive,
    }))
}

struct TangentUvRequirements {
    authored_frame: bool,
    authored_uv: Option<u32>,
    shared_authored_uv: Option<u32>,
    uses_default_uv: bool,
    conflicting_generated_uvs: bool,
}

impl TangentUvRequirements {
    fn new(
        primitive: &Primitive,
        ids: &[MaterialId],
        materials: &[Material],
        animated: &[bool],
    ) -> Self {
        let mut used_materials = ids
            .iter()
            .filter_map(|id| Some((materials.get(id.index())?, animated[id.index()])));
        let bindings = used_materials.clone().flat_map(|(material, animated)| {
            material
                .bindings
                .iter()
                .map(move |binding| (binding, animated))
        });
        let authored_frame = primitive.tangents.is_some() || primitive.bitangents.is_some();
        let authored_uv = primitive
            .tangents
            .as_ref()
            .and_then(|tangents| match tangents.basis {
                TangentBasis::MikkTSpace => Some(0),
                TangentBasis::MikkTSpaceUv(set) => Some(set),
                _ => None,
            });
        let shared_authored_uv = authored_uv.filter(|&uv_set| {
            let mut first = None;
            bindings.clone().any(|(binding, animated)| {
                binding.uv_set == uv_set
                    && (animated
                        || binding.role == TextureRole::Matcap
                        || *first.get_or_insert(binding.transform) != binding.transform)
            })
        });
        let mut uses_default_uv =
            used_materials.any(|(material, _)| has_untextured_anisotropy(material));
        let mut conflicting_generated_uvs = false;
        // Tangent generation can replace a bitangent-only frame.
        if primitive.tangents.is_none()
            && primitive.topology == TopologyKind::Triangles
            && primitive.corner_count() != 0
        {
            let mut tangent_bindings =
                bindings.filter(|(binding, _)| TANGENT_SPACE_TEXTURE_ROLES.contains(&binding.role));
            if let Some((first, animated)) = tangent_bindings.next() {
                // An axis change can use one generated frame only if all tangent-space
                // bindings can share the same projected channel.
                let first_affine = UvAffine::from_transform(first.transform).key();
                conflicting_generated_uvs = uses_default_uv
                    || animated
                    || tangent_bindings.any(|(binding, animated)| {
                        animated
                            || binding.uv_set != first.uv_set
                            || UvAffine::from_transform(binding.transform).key() != first_affine
                    });
            } else {
                uses_default_uv = true;
            }
        }
        Self {
            authored_frame,
            authored_uv,
            shared_authored_uv,
            uses_default_uv,
            conflicting_generated_uvs,
        }
    }
}

struct PrimitiveEdit {
    channels: Vec<ChannelEdit>,
    extra_channels: usize,
    materials: Vec<(MaterialId, usize)>,
}

impl PrimitiveEdit {
    fn apply(self, primitive: &mut Primitive, version_ids: &[MaterialId]) {
        for edit in self.channels {
            if let Some(channel) = edit.duplicate {
                primitive.texcoords.push(channel);
            } else {
                edit.affine
                    .transform(&mut primitive.texcoords[edit.source].values);
            }
        }
        for id in primitive
            .material
            .iter_mut()
            .chain(primitive.material_variants.iter_mut().map(|(_, id)| id))
        {
            if let Ok(index) = self
                .materials
                .binary_search_by_key(id, |&(original, _)| original)
            {
                *id = version_ids[self.materials[index].1];
            }
        }
    }
}

struct ChannelEdit {
    source: usize,
    destination: u32,
    affine: UvAffine,
    duplicate: Option<TexcoordChannel>,
}

struct UvEdits<'a> {
    source: &'a [TexcoordChannel],
    keep_source: Vec<bool>,
    lookup: HashMap<(usize, [u64; 6]), Option<usize>>,
    projected: Vec<ChannelEdit>,
}

impl<'a> UvEdits<'a> {
    fn new(source: &'a [TexcoordChannel]) -> Result<Self, PostProcessError> {
        Ok(Self {
            source,
            keep_source: filled(source.len(), false)?,
            lookup: HashMap::new(),
            projected: Vec::new(),
        })
    }

    fn request(
        &mut self,
        binding: &TextureBinding,
        animated: bool,
        tangent_uvs: &TangentUvRequirements,
        context: &mut PassContext<'_>,
    ) -> Result<Option<usize>, PostProcessError> {
        let source = binding.uv_set as usize;
        if binding.transform == TextureTransform::IDENTITY {
            if let Some(keep) = self.keep_source.get_mut(source) {
                *keep = true;
            }
            return Ok(None);
        }
        if !binding.transform.is_valid() {
            return Err(PostProcessError::invalid("invalid texture transform"));
        }
        let Some(channel) = self.source.get(source) else {
            context.warn(
                NAME,
                format!("preserved texture transform for missing UV set {source}"),
            );
            return Ok(None);
        };
        let affine = UvAffine::from_transform(binding.transform);
        let changes_tangent_axes = affine.changes_tangent_axes();
        let uses_tangent_space = TANGENT_SPACE_TEXTURE_ROLES.contains(&binding.role);
        let preserve = if animated {
            Some("retained an animated material's texture transform")
        } else if binding.role == TextureRole::Matcap {
            Some("retained a view-space texture transform")
        } else if uses_tangent_space
            && (binding.transform.scale.x == 0.0
                || binding.transform.scale.y == 0.0
                || (tangent_uvs.authored_frame
                    && (changes_tangent_axes
                        || tangent_uvs.shared_authored_uv == Some(binding.uv_set))))
        {
            Some("retained a texture transform to preserve tangent-space sampling")
        } else if uses_tangent_space
            && changes_tangent_axes
            && tangent_uvs.conflicting_generated_uvs
        {
            Some("retained a texture transform due to conflicting tangent-space UV requirements")
        } else {
            None
        };
        if let Some(message) = preserve {
            self.keep_source[source] = true;
            context.warn(NAME, message);
            return Ok(None);
        }
        // Even an axis-preserving bake can collapse UV differences after rounding to f32.
        if (tangent_uvs.uses_default_uv && binding.uv_set == 0)
            || (tangent_uvs.authored_uv == Some(binding.uv_set) && changes_tangent_axes)
        {
            self.keep_source[source] = true;
        }

        let key = (source, affine.key());
        if let Some(&edit) = self.lookup.get(&key) {
            return Ok(edit);
        }
        self.lookup.try_reserve(1)?;
        let finite = match &channel.values {
            TexcoordValues::Vec2(values) => affine.is_finite(values, context)?,
            TexcoordValues::Vec3(values) => affine.is_finite(values, context)?,
        };
        let edit = if finite {
            self.projected.try_reserve(1)?;
            let index = self.projected.len();
            self.projected.push(ChannelEdit {
                source,
                destination: 0,
                affine,
                duplicate: None,
            });
            Some(index)
        } else {
            self.keep_source[source] = true;
            context.warn(
                NAME,
                format!(
                    "preserved texture transform for UV set {source} outside the finite f32 range"
                ),
            );
            None
        };
        self.lookup.insert(key, edit);
        Ok(edit)
    }

    fn assign_destinations(
        &mut self,
        context: &PassContext<'_>,
    ) -> Result<usize, PostProcessError> {
        let mut next = self.source.len();
        for edit in &mut self.projected {
            let duplicate = std::mem::replace(&mut self.keep_source[edit.source], true);
            let destination = if duplicate { next } else { edit.source };
            edit.destination = u32::try_from(destination)
                .map_err(|_| PostProcessError::invalid("UV set exceeds u32"))?;
            if duplicate {
                let source = &self.source[edit.source];
                let values = match &source.values {
                    TexcoordValues::Vec2(values) => {
                        TexcoordValues::Vec2(edit.affine.copy_transformed(values, context)?)
                    }
                    TexcoordValues::Vec3(values) => {
                        TexcoordValues::Vec3(edit.affine.copy_transformed(values, context)?)
                    }
                };
                edit.duplicate = Some(TexcoordChannel {
                    name: Some(format!("TEXCOORD_{}", edit.destination)),
                    domain: source.domain,
                    values,
                });
                next += 1;
            }
        }
        Ok(next - self.source.len())
    }
}

struct UvAffine([[f64; 3]; 2]);

impl UvAffine {
    fn from_transform(transform: TextureTransform) -> Self {
        let [sx, sy] = transform.scale.to_array().map(f64::from);
        let [px, py] = transform.pivot.to_array().map(f64::from);
        let [ox, oy] = transform.offset.to_array().map(f64::from);
        let (sin, cos) = f64::from(transform.rotation).sin_cos();
        let (a, b, c, d) = (cos * sx, -sin * sy, sin * sx, cos * sy);
        Self([
            [a, b, ox + (1.0 - a) * px - b * py],
            [c, d, oy - c * px + (1.0 - d) * py],
        ])
    }

    fn key(&self) -> [u64; 6] {
        std::array::from_fn(|i| canonical_f64_bits(self.0[i / 3][i % 3]))
    }

    fn changes_tangent_axes(&self) -> bool {
        let [[a, b, _], [c, d, _]] = self.0;
        b != 0.0 || c != 0.0 || a <= 0.0 || d <= 0.0
    }

    fn coordinate<const N: usize>(&self, value: [f32; N]) -> [f32; N] {
        let mut baked = value;
        for (slot, [u, v, offset]) in baked.iter_mut().zip(self.0) {
            *slot = (u * f64::from(value[0]) + v * f64::from(value[1]) + offset) as f32;
        }
        baked
    }

    fn is_finite<const N: usize>(
        &self,
        source: &[[f32; N]],
        context: &PassContext<'_>,
    ) -> Result<bool, PostProcessError> {
        for (index, &value) in source.iter().enumerate() {
            checkpoint(Some(context), index)?;
            if self.coordinate(value).iter().any(|lane| !lane.is_finite()) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn copy_transformed<const N: usize>(
        &self,
        source: &[[f32; N]],
        context: &PassContext<'_>,
    ) -> Result<Vec<[f32; N]>, PostProcessError> {
        let mut result = reserved(source.len())?;
        for (index, &value) in source.iter().enumerate() {
            checkpoint(Some(context), index)?;
            result.push(self.coordinate(value));
        }
        Ok(result)
    }

    fn transform(&self, values: &mut TexcoordValues) {
        match values {
            TexcoordValues::Vec2(values) => values
                .iter_mut()
                .for_each(|value| *value = self.coordinate(*value)),
            TexcoordValues::Vec3(values) => values
                .iter_mut()
                .for_each(|value| *value = self.coordinate(*value)),
        }
    }
}

type BindingUpdates = Vec<(usize, u32)>;

struct MaterialEdits {
    original_needed: Vec<bool>,
    versions: Vec<(MaterialId, Material)>,
    lookup: HashMap<(MaterialId, BindingUpdates), usize>,
}

impl MaterialEdits {
    fn new(material_count: usize) -> Result<Self, PostProcessError> {
        Ok(Self {
            original_needed: filled(material_count, false)?,
            versions: Vec::new(),
            lookup: HashMap::new(),
        })
    }

    fn keep_original(&mut self, id: MaterialId) -> Result<(), PostProcessError> {
        *self
            .original_needed
            .get_mut(id.index())
            .ok_or_else(invalid_material)? = true;
        Ok(())
    }

    fn intern(
        &mut self,
        id: MaterialId,
        source: &Material,
        updates: BindingUpdates,
    ) -> Result<usize, PostProcessError> {
        self.lookup.try_reserve(1)?;
        match self.lookup.entry((id, updates)) {
            Entry::Occupied(entry) => Ok(*entry.get()),
            Entry::Vacant(entry) => {
                let mut material = source.clone();
                for &(index, uv_set) in &entry.key().1 {
                    let binding = &mut material.bindings[index];
                    binding.transform = TextureTransform::IDENTITY;
                    binding.uv_set = uv_set;
                }
                self.versions.try_reserve(1)?;
                let version = self.versions.len();
                self.versions.push((id, material));
                entry.insert(version);
                Ok(version)
            }
        }
    }

    fn apply(
        mut self,
        materials: &mut Vec<Material>,
        context: &PassContext<'_>,
    ) -> Result<Vec<MaterialId>, PostProcessError> {
        let mut ids = reserved(self.versions.len())?;
        let mut next = materials.len();
        for &(source, _) in &self.versions {
            let append = std::mem::replace(&mut self.original_needed[source.index()], true);
            let destination = if append { next } else { source.index() };
            let id = u32::try_from(destination)
                .map_err(|_| PostProcessError::invalid("material arena exceeds u32 IDs"))?;
            ids.push(MaterialId(id));
            next += usize::from(append);
        }
        materials.try_reserve(next - materials.len())?;
        context.check_cancelled()?;
        for ((_, material), &id) in self.versions.into_iter().zip(&ids) {
            if id.index() == materials.len() {
                materials.push(material);
            } else {
                materials[id.index()] = material;
            }
        }
        Ok(ids)
    }
}

fn invalid_material() -> PostProcessError {
    PostProcessError::invalid("invalid material ID for texture transform baking")
}

#[cfg(test)]
mod tests {
    use baozi_core::{
        AnisotropyFactors, AttributeDomain, ColorInterpretation, Image, ImageData, ImageId,
        LogicalMesh, MaterialVariant, MaterialVariantId, TangentAttribute, Texture, TextureBlendOp,
        TextureChannelSwizzle, TextureId, TopologyKind, Vec2,
    };

    use super::*;

    #[test]
    fn axis_changing_color_bakes_preserve_tangent_source_uvs() {
        let rotated = TextureTransform {
            rotation: std::f32::consts::FRAC_PI_2,
            ..Default::default()
        };
        let collapsed = TextureTransform {
            scale: Vec2::new(0.0, 1.0),
            ..Default::default()
        };
        let reflected = TextureTransform {
            scale: Vec2::new(-1.0, 1.0),
            ..Default::default()
        };
        for (basis, uv_set, strength, transform, expected_u, expected_v) in [
            (Some(TangentBasis::MikkTSpace), 0, 0.0, rotated, 0.0, 1.0),
            (
                Some(TangentBasis::MikkTSpaceUv(1)),
                1,
                0.0,
                collapsed,
                0.0,
                0.0,
            ),
            (None, 0, 0.5, reflected, -1.0, 0.0),
        ] {
            let source = vec![
                TexcoordChannel {
                    name: None,
                    domain: AttributeDomain::Vertex,
                    values: TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
                };
                uv_set as usize + 1
            ];
            let tangents = basis.map(|basis| TangentAttribute {
                domain: AttributeDomain::Vertex,
                basis,
                values: vec![[1.0, 0.0, 0.0, 1.0]; 3],
            });
            let mut scene = Scene {
                meshes: vec![LogicalMesh {
                    primitives: vec![Primitive {
                        texcoords: source.clone(),
                        tangents: tangents.clone(),
                        material: Some(MaterialId(0)),
                        material_variants: vec![(MaterialVariantId(0), MaterialId(1))],
                        ..Primitive::new(
                            TopologyKind::Triangles,
                            vec![[0.0_f32; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
                        )
                    }],
                    ..Default::default()
                }],
                materials: vec![
                    Material {
                        bindings: vec![TextureBinding {
                            texture: TextureId(0),
                            role: TextureRole::BaseColor,
                            blend_op: TextureBlendOp::Replace,
                            strength: 1.0,
                            uv_set,
                            transform,
                            swizzle: TextureChannelSwizzle::RGB,
                            color_interpretation: ColorInterpretation::SrgbColor,
                        }],
                        ..Default::default()
                    },
                    Material {
                        anisotropy: Some(AnisotropyFactors {
                            strength,
                            rotation: 0.0,
                        }),
                        ..Default::default()
                    },
                ],
                material_variants: vec![MaterialVariant::default()],
                images: vec![Image {
                    name: None,
                    data: ImageData::External {
                        uri: "color.png".into(),
                        media_type: None,
                    },
                    metadata: Default::default(),
                }],
                textures: vec![Texture {
                    image: ImageId(0),
                    sampler: None,
                    name: None,
                    metadata: Default::default(),
                }],
                ..Default::default()
            };

            BakeTextureTransforms
                .run(&mut scene, &mut PassContext::default())
                .unwrap();

            scene.validate().unwrap();
            let primitive = &scene.meshes[0].primitives[0];
            assert_eq!(primitive.texcoords.len(), source.len() + 1);
            assert_eq!(&primitive.texcoords[..source.len()], source.as_slice());
            assert_eq!(primitive.tangents, tangents);
            let binding = &scene[primitive.material.unwrap()].bindings[0];
            assert_eq!(binding.transform, TextureTransform::IDENTITY);
            assert_eq!(binding.uv_set as usize, source.len());
            let TexcoordValues::Vec2(values) = &primitive.texcoords[binding.uv_set as usize].values
            else {
                panic!("expected 2D texture coordinates");
            };
            assert!((values[1][0] - expected_u).abs() < 1e-6);
            assert!((values[1][1] - expected_v).abs() < 1e-6);
        }
    }
}
