//! Apply 3MF triangle property inheritance and project the resulting surfaces.
//! Base materials are discrete. Color and texture coordinate groups can vary
//! by corner without duplicating shared position vertices.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use baozi_core::{
    AlphaMode, AttributeDomain, BlendMode, ColorChannel, ColorInterpretation, Image, ImageData,
    ImageId, LogicalMesh, Material, MaterialId, PbrMetallicRoughness, Positions, Primitive,
    SamplerId, Scene, TexcoordChannel, TexcoordValues, Texture, TextureBinding,
    TextureChannelSwizzle, TextureId, TextureRole, TopologyKind,
};
use baozi_import::util::alloc::try_reserve;
use baozi_import::{
    AssetPath, ByteReservation, DecodeBudget, Diagnostic, ImageLoadPolicy, ImportContext,
    ImportError, ImportMode,
};

use crate::{
    STAGING_BYTES, arena_id, invalid,
    model::{Model, Object, Resource, Triangle},
    opc::{Package, require_relationship},
    push, put, reserve,
};

const DECODED_BYTES: &str = "3MF decoded geometry bytes";

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Style {
    Plain,
    Base(u32, u32),
    Colors,
    Texture(u32),
}

enum Corners {
    Plain,
    Colors([[f32; 4]; 3]),
    Uvs([[f32; 2]; 3]),
}

struct Run {
    style: Style,
    primitive: Primitive,
    vertices: HashMap<u32, u32>,
    remap_bytes: ByteReservation,
}

impl Run {
    fn new(
        style: Style,
        material: Option<MaterialId>,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let channel_bytes = match style {
            Style::Colors => size_of::<ColorChannel>(),
            Style::Texture(_) => size_of::<TexcoordChannel>(),
            _ => 0,
        };
        let charge = context.reserve_bytes(
            DECODED_BYTES,
            (size_of::<Primitive>() + channel_bytes) as u64,
        )?;
        let mut primitive = Primitive::new(TopologyKind::Triangles, Positions::F64(Vec::new()));
        primitive.material = material;
        primitive.indices = Some(Vec::new());
        match style {
            Style::Colors => push(
                &mut primitive.colors,
                ColorChannel {
                    name: None,
                    domain: AttributeDomain::Corner,
                    color_space: ColorInterpretation::LinearColor,
                    values: Vec::new(),
                },
                "primitive color channels",
            )?,
            Style::Texture(_) => push(
                &mut primitive.texcoords,
                TexcoordChannel {
                    name: None,
                    domain: AttributeDomain::Corner,
                    values: TexcoordValues::Vec2(Vec::new()),
                },
                "primitive UV channels",
            )?,
            _ => {}
        }
        charge.commit();
        Ok(Self {
            style,
            primitive,
            vertices: HashMap::new(),
            remap_bytes: context.budget().reserve(STAGING_BYTES, 0)?,
        })
    }

    fn push_triangle(
        &mut self,
        triangle: &Triangle,
        vertices: &[[f64; 3]],
        scale: f64,
        corners: Corners,
        budget: &DecodeBudget,
    ) -> Result<(), ImportError> {
        let corner_bytes = match &corners {
            Corners::Plain => 0,
            Corners::Colors(_) => size_of::<[f32; 4]>(),
            Corners::Uvs(_) => size_of::<[f32; 2]>(),
        };
        budget.charge_arrays(&[(3, size_of::<u32>() + corner_bytes)])?;
        let Positions::F64(positions) = &mut self.primitive.positions else {
            unreachable!()
        };
        let indices = self
            .primitive
            .indices
            .as_mut()
            .expect("indexed 3MF primitive");
        try_reserve(indices, 3, "triangle indices")?;
        for corner in triangle.vertices {
            let mapped = if let Some(&index) = self.vertices.get(&corner) {
                index
            } else {
                budget.count_geometry(1, 0)?;
                let index = arena_id(positions.len())?;
                let position = vertices[corner as usize].map(|value| value * scale);
                if !position.iter().all(|value| value.is_finite()) {
                    return Err(invalid("mesh position overflows in root model units"));
                }
                self.remap_bytes
                    .reserve_more(STAGING_BYTES, size_of::<(u32, u32)>() as u64)?;
                budget.charge_arrays(&[(1, size_of::<[f64; 3]>())])?;
                push(positions, position, "primitive positions")?;
                put(&mut self.vertices, corner, index, "primitive vertex remap")?;
                index
            };
            indices.push(mapped);
        }
        match corners {
            Corners::Plain => {}
            Corners::Colors(colors) => {
                let values = &mut self.primitive.colors[0].values;
                try_reserve(values, 3, "corner colors")?;
                values.extend(colors);
            }
            Corners::Uvs(uvs) => {
                let TexcoordValues::Vec2(values) = &mut self.primitive.texcoords[0].values else {
                    unreachable!()
                };
                try_reserve(values, 3, "corner UVs")?;
                values.extend(uvs);
            }
        }
        Ok(())
    }
}

pub(crate) struct SurfaceAssets<'package> {
    package: &'package Package,
    root_units: f64,
    materials: HashMap<(usize, Style), MaterialId>,
    images: HashMap<Cow<'package, AssetPath>, ImageId>,
    image_bytes: u64,
    decoded: DecodeBudget,
    ignored: HashSet<(usize, u32)>,
}

impl<'package> SurfaceAssets<'package> {
    pub(crate) fn new(
        package: &'package Package,
        root_units: f64,
        context: &ImportContext<'_>,
    ) -> Self {
        Self {
            package,
            root_units,
            materials: HashMap::new(),
            images: HashMap::new(),
            image_bytes: 0,
            decoded: DecodeBudget::new(*context.limits(), context.budget())
                .with_resource(DECODED_BYTES),
            ignored: HashSet::new(),
        }
    }

    pub(crate) fn mesh(
        &mut self,
        part: usize,
        model: &Model,
        object: &Object,
        (vertices, triangles): (&[[f64; 3]], &[Triangle]),
        scene: &mut Scene,
        context: &mut ImportContext<'_>,
    ) -> Result<LogicalMesh, ImportError> {
        if let Some(name) = &object.name {
            context.charge_embedded_bytes(name.len() as u64)?;
        }
        let scale = model.units / self.root_units;
        let mut primitives = Vec::new();
        let mut active: Option<Run> = None;
        for (index, triangle) in triangles.iter().enumerate() {
            if index.is_multiple_of(1024) {
                context.check_cancelled()?;
            }
            let (style, corners) = self.style(part, model, object, triangle, context)?;
            // Split only at style changes to retain triangle order and keep
            // the vertex remap scratch scoped to one primitive at a time.
            if active.as_ref().is_none_or(|run| run.style != style) {
                if let Some(run) = active.take() {
                    push(&mut primitives, run.primitive, "mesh primitives")?;
                }
                let material = self.material(part, model, style, scene, context)?;
                active = Some(Run::new(style, material, context)?);
            }
            active
                .as_mut()
                .expect("3MF has an active material run")
                .push_triangle(triangle, vertices, scale, corners, &self.decoded)?;
        }
        if let Some(run) = active {
            push(&mut primitives, run.primitive, "mesh primitives")?;
        }
        let mut mesh = LogicalMesh::new(primitives);
        mesh.name = object.name.clone();
        Ok(mesh)
    }

    fn style(
        &mut self,
        part: usize,
        model: &Model,
        object: &Object,
        triangle: &Triangle,
        context: &mut ImportContext<'_>,
    ) -> Result<(Style, Corners), ImportError> {
        let [first, second, third] = triangle.properties;
        // Under 3MF Core §4.1.4.1, absent p1 inherits the object property.
        // With p1 present, pid can override the group for all three corners.
        // If either p2 or p3 is missing, p1 supplies the entire triangle.
        let (group, indices) = if let Some(first) = first {
            let group = triangle
                .group
                .or_else(|| object.property.map(|(group, _)| group))
                .ok_or_else(|| invalid("triangle property index has no group"))?;
            let indices = match (second, third) {
                (Some(second), Some(third)) => [first, second, third],
                _ => [first; 3],
            };
            (group, indices)
        } else if let Some((group, Some(index))) = object.property {
            (group, [index; 3])
        } else {
            return Ok((Style::Plain, Corners::Plain));
        };
        let first = indices[0];
        match model.resources.get(&group) {
            Some(Resource::Bases(values)) => {
                property_values(values, indices)?;
                // The core spec defines no interpolation for base materials.
                // Lenient import uses the first corner's material for the face.
                if context.mode() == ImportMode::Strict && indices != [first; 3] {
                    return Err(invalid("base material cannot vary across triangle corners"));
                }
                Ok((Style::Base(group, first), Corners::Plain))
            }
            Some(Resource::Colors(values)) => Ok((
                Style::Colors,
                Corners::Colors(property_values(values, indices)?.map(|value| *value)),
            )),
            Some(Resource::Uvs { texture, values }) => Ok((
                Style::Texture(*texture),
                Corners::Uvs(property_values(values, indices)?.map(|value| *value)),
            )),
            Some(Resource::Unsupported) if context.mode() == ImportMode::Lenient => {
                if !self.ignored.contains(&(part, group)) {
                    self.ignored
                        .try_reserve(1)
                        .map_err(|_| reserve("unsupported property groups", 1))?;
                    self.ignored.insert((part, group));
                    context.warn(Diagnostic::warning(
                        "3mf.unsupported_property",
                        format!(
                            "ignored unsupported property group {group} in {}",
                            model.path
                        ),
                    ));
                }
                Ok((Style::Plain, Corners::Plain))
            }
            _ => Err(invalid(format!(
                "missing or unsupported property group {group} in {}",
                model.path
            ))),
        }
    }

    fn material(
        &mut self,
        part: usize,
        model: &Model,
        style: Style,
        scene: &mut Scene,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<MaterialId>, ImportError> {
        // Resource IDs are local to each model part. UV groups can share a
        // texture style within that part because the coordinates live on corners.
        let key = (part, style);
        if let Some(&id) = self.materials.get(&key) {
            return Ok(Some(id));
        }
        let material = match style {
            Style::Plain | Style::Colors => return Ok(None),
            Style::Base(group, index) => {
                let Some(Resource::Bases(bases)) = model.resources.get(&group) else {
                    return Err(invalid("base material group is missing"));
                };
                let base = &bases[index as usize];
                let mut material = display_material(base.color);
                material.name = Some(base.name.clone());
                if base.color[3] < 1.0 {
                    material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
                }
                material
            }
            Style::Texture(resource) => {
                let Some(Resource::Texture(definition)) = model.resources.get(&resource) else {
                    return Err(invalid(format!(
                        "texture group refers to missing texture {resource}"
                    )));
                };
                let policy = context.image_load_policy();
                let path =
                    self.package
                        .texture_target(Some(&model.path), &definition.path, policy)?;
                require_relationship(&model.relationships.textures, &path, &model.path, context)?;
                self.package
                    .check_content_type(&path, definition.media_type, context)?;
                let mut material = display_material([1.0; 4]);
                if policy != ImageLoadPolicy::Skip {
                    let image = self.image(path, definition.media_type, scene, context)?;
                    let sampler = SamplerId(arena_id(scene.samplers.len())?);
                    push(
                        &mut scene.samplers,
                        definition.sampler.clone(),
                        "texture samplers",
                    )?;
                    let texture_id = TextureId(arena_id(scene.textures.len())?);
                    let mut texture = Texture::new(image);
                    texture.sampler = Some(sampler);
                    push(&mut scene.textures, texture, "textures")?;
                    let mut binding = TextureBinding::new(TextureRole::BaseColor, texture_id);
                    binding.swizzle = TextureChannelSwizzle::RGB;
                    push(&mut material.bindings, binding, "texture bindings")?;
                }
                material
            }
        };
        let id = MaterialId(arena_id(scene.materials.len())?);
        push(&mut scene.materials, material, "materials")?;
        put(&mut self.materials, key, id, "property material IDs")?;
        Ok(Some(id))
    }

    fn image(
        &mut self,
        path: Cow<'package, AssetPath>,
        media_type: &str,
        scene: &mut Scene,
        context: &mut ImportContext<'_>,
    ) -> Result<ImageId, ImportError> {
        if let Some(&id) = self.images.get(path.as_ref()) {
            if let ImageData::Encoded {
                media_type: declared,
                ..
            }
            | ImageData::External {
                media_type: declared,
                ..
            } = &scene[id].data
                && declared.as_deref() != Some(media_type)
            {
                return Err(invalid(format!(
                    "conflicting content types for image {path}"
                )));
            }
            return Ok(id);
        }
        let data = if context.image_load_policy() == ImageLoadPolicy::ExternalRefOnly {
            let len = context.source_path().as_str().len() as u64 + 3 + path.as_str().len() as u64;
            context.charge_embedded_bytes(len)?;
            ImageData::External {
                uri: format!("{}[/{path}]", context.source_path()),
                media_type: Some(media_type.to_owned()),
            }
        } else {
            let declared = self.package.image_size(&path)?;
            let total = self
                .image_bytes
                .checked_add(declared)
                .ok_or_else(|| invalid("image byte count overflow"))?;
            context.limits().check_image_bytes(total)?;
            let bytes = self.package.bytes(&path)?;
            let signature: &[u8] = if media_type == "image/png" {
                b"\x89PNG\r\n\x1a\n"
            } else {
                b"\xff\xd8"
            };
            if !bytes.starts_with(signature) {
                return Err(invalid(format!(
                    "image {path} does not match its declared content type"
                )));
            }
            self.image_bytes = total;
            ImageData::Encoded {
                bytes,
                media_type: Some(media_type.to_owned()),
                uri: Some(format!("/{path}")),
            }
        };
        let id = ImageId(arena_id(scene.images.len())?);
        let mut image = Image::new(data);
        image.name = Some(path.as_str().to_owned());
        push(&mut scene.images, image, "images")?;
        put(&mut self.images, path, id, "image paths")?;
        Ok(id)
    }
}

fn display_material(base_color: [f32; 4]) -> Material {
    let mut material = Material::default();
    material.pbr_metallic_roughness = Some(PbrMetallicRoughness {
        base_color,
        metallic: 0.0,
        roughness: 1.0,
    });
    material
}

fn property_values<T>(
    values: &[T],
    [first, second, third]: [u32; 3],
) -> Result<[&T; 3], ImportError> {
    let lookup = |index| {
        values
            .get(index as usize)
            .ok_or_else(|| invalid("triangle property index is out of bounds"))
    };
    Ok([lookup(first)?, lookup(second)?, lookup(third)?])
}
