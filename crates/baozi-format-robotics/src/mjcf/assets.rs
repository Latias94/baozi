use std::collections::HashMap;

use baozi_core::{
    AlphaMode, BlendMode, LegacyMaterial, Material, MaterialId, MetadataValue, NodeId,
    PbrMetallicRoughness, Quat, SpecularFactors, TextureBinding, TextureId, TextureRole, Vec3,
};
use baozi_import::{ImageLoadPolicy, ImportContext, ImportError};

use crate::{
    Build, MeshTransform,
    build::{GeometryPlacement, reserve_map},
    copy_text, invalid,
    numbers::{floats, floats64, scalar},
    orientation, push,
    xml::Element,
};

use super::{
    at,
    defaults::{Attributes, Defaults},
    document::{Compiler, basename},
    location, metadata,
};

const GEOM_RGBA: [f32; 4] = [0.5, 0.5, 0.5, 1.0];

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct MaterialKey<'a> {
    name: Option<&'a str>,
    rgba: Option<[u32; 4]>,
    friction: Option<[u64; 3]>,
}

#[derive(Default)]
pub(super) struct Assets<'a> {
    meshes: HashMap<&'a str, Attributes<'a>>,
    textures: HashMap<&'a str, Attributes<'a>>,
    materials: HashMap<&'a str, Attributes<'a>>,
    material_ids: HashMap<MaterialKey<'a>, MaterialId>,
}

impl<'a> Assets<'a> {
    pub(super) fn read(
        model: &'a Element,
        defaults: &'a Defaults<'a>,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut assets = Self::default();
        for section in model.named("asset") {
            ctx.check_cancelled()?;
            for element in &section.children {
                ctx.check_cancelled()?;
                let entries = match element.name.as_str() {
                    "mesh" => &mut assets.meshes,
                    "texture" => &mut assets.textures,
                    "material" => &mut assets.materials,
                    _ => continue,
                };
                let attributes = defaults.attributes(element, None)?;
                let name = element.attr("name").or_else(|| {
                    if element.name == "material" {
                        return None;
                    }
                    attributes.attr("file").map(file_stem)
                });
                let Some(name) = name.filter(|name| !name.is_empty()) else {
                    // Unnamed procedural textures include the common default skybox.
                    if element.name == "texture" && element.attr("name").is_none() {
                        continue;
                    }
                    return Err(at(
                        element,
                        format_args!("MJCF {} asset needs a name", element.name),
                    ));
                };
                if entries.contains_key(name) {
                    return Err(at(
                        element,
                        format_args!("duplicate MJCF {} asset {name}", element.name),
                    ));
                }
                reserve_map(entries, ctx)?;
                entries.insert(name, attributes);
            }
        }
        Ok(assets)
    }

    pub(super) fn list_dependencies(
        &self,
        compiler: Compiler<'a>,
        dependencies: &mut Vec<baozi_import::AssetDependency>,
        ctx: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let mut meshes: Vec<_> = self.meshes.iter().collect();
        meshes.sort_unstable_by_key(|&(name, _)| *name);
        for (_, attributes) in meshes {
            ctx.check_cancelled()?;
            if let Some((declaration, file)) = attributes.declaration("file") {
                let reference = compiler.reference(compiler.meshdir, file, ctx)?;
                crate::build::record_dependency(
                    dependencies,
                    &declaration.source,
                    &reference,
                    baozi_import::DependencyKind::ModelPart,
                    true,
                    ctx,
                )?;
            }
        }
        if ctx.image_load_policy() == ImageLoadPolicy::Skip {
            return Ok(());
        }
        let mut textures: Vec<_> = self.textures.iter().collect();
        textures.sort_unstable_by_key(|&(name, _)| *name);
        for (_, attributes) in textures {
            ctx.check_cancelled()?;
            for attr in [
                "file",
                "fileright",
                "fileleft",
                "fileup",
                "filedown",
                "filefront",
                "fileback",
            ] {
                if let Some((declaration, file)) = attributes.declaration(attr) {
                    let reference = compiler.reference(compiler.texturedir, file, ctx)?;
                    crate::build::record_dependency(
                        dependencies,
                        &declaration.source,
                        &reference,
                        baozi_import::DependencyKind::Image,
                        false,
                        ctx,
                    )?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn mesh(
        &self,
        geom: Attributes<'_>,
        node: NodeId,
        compiler: Compiler<'a>,
        placement: GeometryPlacement,
        build: &mut Build<'_, '_>,
    ) -> Result<(), ImportError> {
        let name = geom.attr("mesh").filter(|name| !name.is_empty());
        let Some(attributes) = name.and_then(|name| self.meshes.get(name)) else {
            let reason = match name {
                Some(name) => format!("unknown MJCF mesh asset {name}"),
                None => String::from("MJCF mesh geom requires a mesh asset name"),
            };
            return build
                .ctx
                .recover("mjcf.mesh_reference", reason, Some(location(geom.element)));
        };
        let Some((declaration, file)) = attributes.declaration("file") else {
            return build.ctx.recover(
                "mjcf.mesh_format",
                "MJCF inline meshes are unsupported",
                Some(location(attributes.element)),
            );
        };
        let reference = compiler.reference(compiler.meshdir, file, build.ctx)?;
        let transform = MeshTransform {
            scale: attributes
                .parse("scale", floats)?
                .map_or(Vec3::ONE, Vec3::from),
            ref_pos: attributes
                .parse("refpos", floats)?
                .map_or(Vec3::ZERO, Vec3::from),
            ref_rotation: attributes
                .parse("refquat", |value| {
                    floats64(value).and_then(orientation::quat)
                })?
                .map_or(Quat::IDENTITY, |rotation| {
                    Quat::from_array(rotation.map(|lane| lane as f32))
                }),
        };
        build.mesh(
            node,
            &declaration.source,
            &reference,
            transform,
            placement,
            "mjcf.mesh_format",
        )
    }

    pub(super) fn material(
        &mut self,
        geom: Attributes<'a>,
        primitive: bool,
        friction: Option<[f64; 3]>,
        compiler: Compiler<'a>,
        build: &mut Build<'_, '_>,
    ) -> Result<Option<MaterialId>, ImportError> {
        let name = geom.attr("material").filter(|name| !name.is_empty());
        let color = geom.parse("rgba", rgba)?;
        if name.is_none() && color.is_none() && friction.is_none() && !primitive {
            return Ok(None);
        }
        let color = if name.is_some() {
            // MuJoCo treats the built-in geom color as the material's sentinel.
            color.filter(|color| *color != GEOM_RGBA)
        } else {
            Some(color.unwrap_or(GEOM_RGBA))
        };
        let key = MaterialKey {
            name,
            rgba: color.map(|color| color.map(f32::to_bits)),
            friction: friction.map(|coefficients| coefficients.map(f64::to_bits)),
        };
        if let Some(&id) = self.material_ids.get(&key) {
            return Ok(Some(id));
        }

        let mut material = if let Some(name) = name {
            if let Some(&attributes) = self.materials.get(name) {
                self.read_material(name, attributes, color, compiler, build)?
            } else {
                build.ctx.recover(
                    "mjcf.material",
                    format!("unknown MJCF material asset {name}"),
                    Some(location(geom.element)),
                )?;
                surface(color.unwrap_or(GEOM_RGBA), 0.0, 0.5)
            }
        } else {
            surface(color.unwrap_or(GEOM_RGBA), 0.0, 0.5)
        };
        if let Some(name) = name {
            material.name = Some(copy_text(name, build.ctx)?);
        }
        if let Some([sliding, torsion, rolling]) = friction {
            let physics = material.physics.get_or_insert_default();
            physics.static_friction = Some(sliding);
            physics.dynamic_friction = Some(sliding);
            physics.torsional_friction = Some(torsion);
            physics.rolling_friction = Some(rolling);
        }
        let id = build.material(material)?;
        reserve_map(&mut self.material_ids, build.ctx)?;
        self.material_ids.insert(key, id);
        Ok(Some(id))
    }

    fn read_material(
        &self,
        attributes_name: &str,
        attributes: Attributes<'a>,
        color_override: Option<[f32; 4]>,
        compiler: Compiler<'a>,
        build: &mut Build<'_, '_>,
    ) -> Result<Material, ImportError> {
        let color = color_override
            .or(attributes.parse("rgba", rgba)?)
            .unwrap_or([1.0; 4]);
        let shininess = attributes.parse("shininess", unit)?.unwrap_or(0.5);
        let specular = attributes.parse("specular", unit)?.unwrap_or(0.5);
        let metallic = attributes
            .parse("metallic", optional_factor)?
            .flatten()
            .unwrap_or(0.0);
        let roughness = attributes
            .parse("roughness", optional_factor)?
            .flatten()
            .unwrap_or(1.0 - shininess);
        let mut material = surface(color, metallic, roughness);

        let legacy = material.legacy.get_or_insert_with(LegacyMaterial::default);
        legacy.diffuse = [color[0], color[1], color[2]];
        legacy.specular = [specular; 3];
        legacy.shininess = 128.0 * shininess;
        legacy.opacity = color[3];
        material
            .specular
            .get_or_insert_with(SpecularFactors::default)
            .factor = specular;
        if let Some(reflectance) = attributes.parse("reflectance", unit)? {
            metadata(
                &mut material.metadata,
                "mjcf.material.reflectance",
                MetadataValue::Float(f64::from(reflectance)),
                build,
            )?;
        }
        if let Some(name) = attributes.attr("texture").filter(|name| !name.is_empty())
            && let Some((id, kind)) =
                self.texture(attributes, name, attributes_name, compiler, build)?
        {
            push(
                &mut material.bindings,
                TextureBinding::new(TextureRole::BaseColor, id),
                build.ctx,
            )?;
            metadata(
                &mut material.metadata,
                "mjcf.texture.type",
                MetadataValue::String(copy_text(kind, build.ctx)?),
                build,
            )?;
        }
        Ok(material)
    }

    fn texture(
        &self,
        material: Attributes<'a>,
        name: &str,
        material_name: &str,
        compiler: Compiler<'a>,
        build: &mut Build<'_, '_>,
    ) -> Result<Option<(TextureId, &'a str)>, ImportError> {
        if build.ctx.image_load_policy() == ImageLoadPolicy::Skip {
            return Ok(None);
        }
        let Some(attributes) = self.textures.get(name) else {
            build.ctx.recover(
                "mjcf.texture",
                format!("unknown MJCF texture asset {name} on material {material_name}"),
                Some(location(material.element)),
            )?;
            return Ok(None);
        };
        let kind = attributes.attr("type").unwrap_or("cube");
        let Some((declaration, file)) = attributes
            .declaration("file")
            .filter(|_| matches!(kind, "2d" | "cube"))
        else {
            build.ctx.recover(
                "mjcf.texture",
                format!("MJCF texture {name} requires a file-backed 2d or cube texture"),
                Some(location(attributes.element)),
            )?;
            return Ok(None);
        };
        let reference = compiler.reference(compiler.texturedir, file, build.ctx)?;
        Ok(build
            .texture(&declaration.source, &reference)?
            .map(|id| (id, kind)))
    }
}

fn file_stem(file: &str) -> &str {
    let name = basename(file);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

fn surface(color: [f32; 4], metallic: f32, roughness: f32) -> Material {
    let mut material = Material::default();
    let pbr = material
        .pbr_metallic_roughness
        .get_or_insert_with(PbrMetallicRoughness::default);
    pbr.base_color = color;
    pbr.metallic = metallic;
    pbr.roughness = roughness;
    if color[3] < 1.0 {
        material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    }
    material
}

fn rgba(value: &str) -> Result<[f32; 4], ImportError> {
    let color = floats(value)?;
    if color
        .into_iter()
        .all(|component| (0.0..=1.0).contains(&component))
    {
        Ok(color)
    } else {
        Err(invalid("MJCF RGBA components must be between 0 and 1"))
    }
}

fn unit(value: &str) -> Result<f32, ImportError> {
    let factor = scalar(value)?;
    if (0.0..=1.0).contains(&factor) {
        Ok(factor)
    } else {
        Err(invalid("MJCF material factor must be between 0 and 1"))
    }
}

fn optional_factor(value: &str) -> Result<Option<f32>, ImportError> {
    let factor = scalar(value)?;
    if factor > 1.0 {
        Err(invalid("MJCF material factor must be at most 1"))
    } else {
        Ok((factor >= 0.0).then_some(factor))
    }
}
