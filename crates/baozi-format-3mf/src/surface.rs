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
    AssetPath, Diagnostic, ImageLoadPolicy, ImportContext, ImportError, ImportLimits, ImportMode,
};

use crate::{
    arena_id, invalid,
    model::{Model, Object, Resource, Triangle},
    opc::{Package, require_relationship},
    push, put, reserve,
};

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

struct Group {
    primitive: Primitive,
    vertices: HashMap<u32, u32>,
}

pub(crate) struct SurfaceAssets<'package> {
    package: &'package Package,
    root_units: f64,
    materials: HashMap<(usize, Style), MaterialId>,
    images: HashMap<Cow<'package, AssetPath>, ImageId>,
    image_bytes: u64,
    vertices: usize,
    ignored: HashSet<(usize, u32)>,
}

impl<'package> SurfaceAssets<'package> {
    pub(crate) fn new(package: &'package Package, root_units: f64) -> Self {
        Self {
            package,
            root_units,
            materials: HashMap::new(),
            images: HashMap::new(),
            image_bytes: 0,
            vertices: 0,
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
        let mut groups: Vec<Group> = Vec::new();
        let mut lookup = HashMap::new();
        for (index, triangle) in triangles.iter().enumerate() {
            if index.is_multiple_of(1024) {
                context.check_cancelled()?;
            }
            let (style, corners) = self.style(part, model, object, triangle, context)?;
            let slot = if let Some(&slot) = lookup.get(&style) {
                slot
            } else {
                let mut primitive =
                    Primitive::new(TopologyKind::Triangles, Positions::F64(Vec::new()));
                primitive.material = self.material(part, model, style, scene, context)?;
                primitive.indices = Some(Vec::new());
                match style {
                    Style::Colors => primitive.colors.push(ColorChannel {
                        name: None,
                        domain: AttributeDomain::Corner,
                        color_space: ColorInterpretation::LinearColor,
                        values: Vec::new(),
                    }),
                    Style::Texture(_) => primitive.texcoords.push(TexcoordChannel {
                        name: None,
                        domain: AttributeDomain::Corner,
                        values: TexcoordValues::Vec2(Vec::new()),
                    }),
                    _ => {}
                }
                let index = groups.len();
                push(
                    &mut groups,
                    Group {
                        primitive,
                        vertices: HashMap::new(),
                    },
                    "mesh primitives",
                )?;
                put(&mut lookup, style, index, "mesh property groups")?;
                index
            };
            let group = &mut groups[slot];
            let Positions::F64(positions) = &mut group.primitive.positions else {
                unreachable!()
            };
            let indices = group
                .primitive
                .indices
                .as_mut()
                .expect("indexed 3MF primitive");
            try_reserve(indices, 3, "triangle indices")?;
            for corner in triangle.vertices {
                let mapped = if let Some(&index) = group.vertices.get(&corner) {
                    index
                } else {
                    self.vertices += 1;
                    ImportLimits::check_count(
                        "vertices",
                        self.vertices,
                        context.limits().max_vertices,
                    )?;
                    let index = arena_id(positions.len())?;
                    let position = vertices[corner as usize].map(|value| value * scale);
                    if !position.iter().all(|value| value.is_finite()) {
                        return Err(invalid("mesh position overflows in root model units"));
                    }
                    push(positions, position, "primitive positions")?;
                    put(&mut group.vertices, corner, index, "primitive vertex remap")?;
                    index
                };
                indices.push(mapped);
            }
            match corners {
                Corners::Plain => {}
                Corners::Colors(colors) => {
                    let values = &mut group.primitive.colors[0].values;
                    try_reserve(values, 3, "corner colors")?;
                    values.extend(colors);
                }
                Corners::Uvs(uvs) => {
                    let TexcoordValues::Vec2(values) = &mut group.primitive.texcoords[0].values
                    else {
                        unreachable!()
                    };
                    try_reserve(values, 3, "corner UVs")?;
                    values.extend(uvs);
                }
            }
        }
        let mut primitives = Vec::new();
        try_reserve(&mut primitives, groups.len(), "mesh primitives")?;
        primitives.extend(groups.into_iter().map(|group| group.primitive));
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
        let has_indices = triangle.properties.iter().any(Option::is_some);
        // A group with no default index is only usable when the triangle has authored indices.
        let group = triangle.group.or_else(|| {
            object
                .property
                .filter(|(_, index)| index.is_some() || has_indices)
                .map(|(group, _)| group)
        });
        let Some(group) = group else {
            if has_indices {
                return Err(invalid("triangle property index has no group"));
            }
            return Ok((Style::Plain, Corners::Plain));
        };
        let first = first
            .or_else(|| {
                object
                    .property
                    .filter(|&(id, _)| id == group)
                    .and_then(|(_, index)| index)
            })
            .ok_or_else(|| invalid("triangle property group has no first property index"))?;
        let indices = [first, second.unwrap_or(first), third.unwrap_or(first)];
        match model.resources.get(&group) {
            Some(Resource::Bases(values)) => {
                property_values(values, indices)?;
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
    Material {
        pbr_metallic_roughness: Some(PbrMetallicRoughness {
            base_color,
            metallic: 0.0,
            roughness: 1.0,
        }),
        ..Default::default()
    }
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
