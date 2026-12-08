#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::{borrow::Cow, collections::HashMap, mem::size_of};

use baozi_core::{
    AlphaMode, BlendMode, CollisionRole, Material, MaterialId, MetadataValue, Node, NodeId,
    PbrMetallicRoughness, TextureBinding, TextureRole,
};
use baozi_import::{
    AssetPath, ImageLoadPolicy, ImportContext, ImportError, ImportErrorKind, IoError,
    SourceLocation,
};

use super::{
    Origin, UrdfGeometryMode, UrdfOptions, child, kinematics::LinkNode, metadata, required,
};
use crate::{
    Build, MeshTransform,
    build::{GeometryPlacement, reserve_map},
    copy_text, invalid,
    numbers::{floats, scalar},
    primitives::Shape,
    push,
    xml::Element,
};

type Materials<'a> = HashMap<&'a str, (&'a Element, Option<MaterialId>)>;

pub(super) fn add_geometry(
    robot: &Element,
    links: &[LinkNode<'_>],
    build: &mut Build<'_, '_>,
) -> Result<(), ImportError> {
    use UrdfGeometryMode::{CollisionOnly, VisualAndCollision, VisualOnly};

    let defaults = UrdfOptions::default();
    let options = build.ctx.option::<UrdfOptions>().unwrap_or(&defaults);
    let (mode, segments) = (options.geometry_mode, options.primitive_segments);
    let mut materials = Materials::new();
    if mode != CollisionOnly {
        for element in &robot.children {
            build.ctx.check_cancelled()?;
            if element.name == "material" {
                let name = required(element, "name")?;
                reserve_map(&mut materials, build.ctx)?;
                if materials.insert(name, (element, None)).is_some() {
                    return Err(invalid(format_args!("duplicate URDF material {name:?}")));
                }
            }
        }
    }
    let mut collision_omitted = false;
    for link in links {
        for element in &link.element.children {
            build.ctx.check_cancelled()?;
            let kind = element.name.as_str();
            if !matches!(
                (mode, kind),
                (VisualOnly | VisualAndCollision, "visual")
                    | (CollisionOnly | VisualAndCollision, "collision")
            ) {
                collision_omitted |= mode == VisualOnly && kind == "collision";
                continue;
            }
            let [shape] = child(element, "geometry")?.children.as_slice() else {
                return Err(invalid("URDF <geometry> requires exactly one shape"));
            };
            let mut node = Node::new();
            node.name = Some(copy_text(element.attr("name").unwrap_or(kind), build.ctx)?);
            node.set_transform_f64(Origin::read(element)?.transform()?);
            metadata(
                &mut node,
                "urdf.geometry.kind",
                MetadataValue::String(copy_text(kind, build.ctx)?),
                &build.budget,
            )?;
            let node = build.node(Some(link.node), node)?;
            let material = match element.child("material") {
                Some(element) if kind == "visual" => {
                    resolve_material(element, &mut materials, build)?
                }
                _ => None,
            };
            let role = if kind == "visual" {
                CollisionRole::Visual
            } else {
                CollisionRole::Collision
            };
            attach(
                node,
                shape,
                segments,
                GeometryPlacement { material, role },
                build,
            )?;
        }
    }
    if collision_omitted {
        let key = "baozi.robotics.collision_omitted";
        build
            .budget
            .charge_arrays(&[(1, size_of::<(String, MetadataValue)>()), (key.len(), 1)])?;
        build
            .scene
            .metadata
            .insert(key.into(), MetadataValue::Bool(true));
    }
    Ok(())
}

fn attach(
    node: NodeId,
    element: &Element,
    segments: u32,
    placement: GeometryPlacement,
    build: &mut Build<'_, '_>,
) -> Result<(), ImportError> {
    let shape = match element.name.as_str() {
        "box" => Shape::Box {
            half_extents: floats::<3>(required(element, "size")?)?.map(|size| size * 0.5),
        },
        "sphere" => Shape::Sphere {
            radius: scalar(required(element, "radius")?)?,
        },
        "cylinder" | "capsule" => {
            let radius = scalar(required(element, "radius")?)?;
            let half_length = scalar(required(element, "length")?)? * 0.5;
            if element.name == "cylinder" {
                Shape::Cylinder {
                    radius,
                    half_length,
                }
            } else {
                Shape::Capsule {
                    radius,
                    half_length,
                }
            }
        }
        "mesh" => {
            let reference =
                asset_reference(required(element, "filename")?, &element.source, build.ctx)?;
            let scale = element
                .attr("scale")
                .map(floats::<3>)
                .transpose()?
                .unwrap_or([1.0; 3]);
            let transform = MeshTransform {
                scale: scale.into(),
                ..MeshTransform::default()
            };
            return build.mesh(
                node,
                &element.source,
                &reference,
                transform,
                placement,
                "urdf.mesh_format",
            );
        }
        name => return Err(invalid(format_args!("unsupported URDF geometry <{name}>"))),
    };
    build.primitive(node, shape, segments, placement)
}

fn resolve_material<'a>(
    element: &'a Element,
    materials: &mut Materials<'a>,
    build: &mut Build<'_, '_>,
) -> Result<Option<MaterialId>, ImportError> {
    if element.child("color").is_some() || element.child("texture").is_some() {
        let id = read_material(element, build)?;
        if let Some(name) = element.attr("name").filter(|name| !name.is_empty())
            && !materials.contains_key(name)
        {
            reserve_map(materials, build.ctx)?;
            materials.insert(name, (element, Some(id)));
        }
        return Ok(Some(id));
    }
    let name = required(element, "name")?;
    let Some((definition, cached)) = materials.get_mut(name) else {
        build.ctx.recover(
            "urdf.material",
            format!("URDF visual references undefined material {name:?}"),
            Some(SourceLocation::new((*element.source).clone())),
        )?;
        return Ok(None);
    };
    if cached.is_none() {
        *cached = Some(read_material(definition, build)?);
    }
    Ok(*cached)
}

pub(super) fn list_dependencies(
    robot: &Element,
    ctx: &ImportContext<'_>,
) -> Result<Vec<baozi_import::AssetDependency>, ImportError> {
    use UrdfGeometryMode::{CollisionOnly, VisualAndCollision, VisualOnly};

    let defaults = UrdfOptions::default();
    let options = ctx.option::<UrdfOptions>().unwrap_or(&defaults);
    let mode = options.geometry_mode;
    let load_images = mode != CollisionOnly && ctx.image_load_policy() != ImageLoadPolicy::Skip;
    let mut dependencies = Vec::new();
    let mut top_materials: HashMap<&str, &Element> = HashMap::new();
    if load_images {
        for element in &robot.children {
            ctx.check_cancelled()?;
            if element.name == "material"
                && let Some(name) = element.attr("name").filter(|name| !name.is_empty())
            {
                reserve_map(&mut top_materials, ctx)?;
                top_materials.entry(name).or_insert(element);
            }
        }
    }
    for link in &robot.children {
        ctx.check_cancelled()?;
        if link.name != "link" {
            continue;
        }
        for element in &link.children {
            ctx.check_cancelled()?;
            let kind = element.name.as_str();
            if !matches!(
                (mode, kind),
                (VisualOnly | VisualAndCollision, "visual")
                    | (CollisionOnly | VisualAndCollision, "collision")
            ) {
                continue;
            }
            if let Some(geometry) = element.child("geometry")
                && let Some(mesh) = geometry.child("mesh")
                && let Some(filename) = mesh.attr("filename").filter(|f| !f.is_empty())
            {
                let reference = asset_reference(filename, &mesh.source, ctx)?;
                crate::build::record_dependency(
                    &mut dependencies,
                    &mesh.source,
                    &reference,
                    baozi_import::DependencyKind::ModelPart,
                    true,
                    ctx,
                )?;
            }
            if load_images
                && kind == "visual"
                && let Some(material) = element.child("material")
            {
                let texture = material.child("texture").or_else(|| {
                    material
                        .attr("name")
                        .and_then(|name| top_materials.get(name))
                        .and_then(|def| def.child("texture"))
                });
                if let Some(texture) = texture
                    && let Some(filename) = texture.attr("filename").filter(|f| !f.is_empty())
                {
                    let reference = asset_reference(filename, &texture.source, ctx)?;
                    crate::build::record_dependency(
                        &mut dependencies,
                        &texture.source,
                        &reference,
                        baozi_import::DependencyKind::Image,
                        false,
                        ctx,
                    )?;
                }
            }
        }
    }
    Ok(dependencies)
}

fn read_material(element: &Element, build: &mut Build<'_, '_>) -> Result<MaterialId, ImportError> {
    let base_color = element
        .child("color")
        .map(|color| floats::<4>(required(color, "rgba")?))
        .transpose()?
        .unwrap_or([1.0; 4]);
    if base_color.iter().any(|value| !(0.0..=1.0).contains(value)) {
        return Err(invalid("URDF material RGBA components must be in [0, 1]"));
    }
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color,
        metallic: 0.0,
        roughness: 1.0,
    });
    material.name = element
        .attr("name")
        .map(|name| copy_text(name, build.ctx))
        .transpose()?;
    if base_color[3] < 1.0 {
        material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    }
    if build.ctx.image_load_policy() != ImageLoadPolicy::Skip
        && let Some(texture) = element.child("texture")
    {
        let reference =
            asset_reference(required(texture, "filename")?, &texture.source, build.ctx)?;
        if let Some(id) = build.texture(&texture.source, &reference)? {
            push(
                &mut material.bindings,
                TextureBinding::new(TextureRole::BaseColor, id),
                build.ctx,
            )?;
        }
    }
    build.material(material)
}

fn asset_reference<'a>(
    reference: &'a str,
    origin: &AssetPath,
    ctx: &ImportContext<'_>,
) -> Result<Cow<'a, str>, ImportError> {
    let Some((_, uri)) = reference
        .split_once(':')
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("package"))
    else {
        return Ok(Cow::Borrowed(reference));
    };
    let (package, suffix) = uri
        .strip_prefix("//")
        .and_then(|uri| uri.split_once('/'))
        .filter(|(package, _)| !package.is_empty())
        .ok_or_else(|| invalid("expected a URDF package://<package>/<asset> reference"))?;
    let root = ctx
        .option::<UrdfOptions>()
        .and_then(|options| options.package_roots.get(package))
        .filter(|root| !root.trim().is_empty())
        .ok_or_else(|| {
            invalid(format_args!(
                "no URDF package root configured for {package:?}"
            ))
        })?;
    let outside_root = || {
        ImportErrorKind::Reference {
            origin: origin.clone(),
            reference: reference.to_owned(),
            source: IoError::OutsideRoot,
        }
        .into()
    };
    // Reject alternate separators and encoded path syntax before normalizing the relative suffix.
    if suffix.starts_with('/')
        || suffix.ends_with('/')
        || suffix.contains(['\\', ':', '%', '?', '#', '\0'])
        || suffix
            .split('/')
            .any(|part| matches!(part.trim_end_matches(' '), "." | "..") && part.ends_with(' '))
    {
        return Err(outside_root());
    }
    let length = root.len().saturating_add(suffix.len()).saturating_add(1);
    let charge = ctx.reserve_bytes(
        "URDF package paths",
        (length as u64).saturating_add(suffix.len() as u64),
    )?;
    let suffix = AssetPath::new(suffix).map_err(|_| outside_root())?;
    if suffix.as_str() == "." {
        return Err(outside_root());
    }
    let mut expanded = String::new();
    expanded
        .try_reserve_exact(length)
        .map_err(|_| ImportError::allocation("URDF package path", length))?;
    expanded.push_str(root);
    if !root.ends_with('/') {
        expanded.push('/');
    }
    expanded.push_str(suffix.as_str());
    charge.commit();
    Ok(Cow::Owned(expanded))
}
