#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::{borrow::Cow, collections::HashMap};

use baozi_core::{
    AlphaMode, BlendMode, Material, MaterialId, MetadataValue, Node, NodeId, PbrMetallicRoughness,
    TextureBinding, TextureRole,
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
    build::reserve_map,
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
    for link in links {
        for element in &link.element.children {
            build.ctx.check_cancelled()?;
            let kind = element.name.as_str();
            if !matches!(
                (mode, kind),
                (VisualOnly | VisualAndCollision, "visual")
                    | (CollisionOnly | VisualAndCollision, "collision")
            ) {
                continue;
            }
            let [shape] = child(element, "geometry")?.children.as_slice() else {
                return Err(invalid("URDF <geometry> requires exactly one shape"));
            };
            let mut node = Node::new();
            node.name = Some(copy_text(element.attr("name").unwrap_or(kind), build.ctx)?);
            node.transform = Origin::read(element)?.transform()?;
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
            attach(node, shape, segments, material, build)?;
        }
    }
    Ok(())
}

fn attach(
    node: NodeId,
    element: &Element,
    segments: u32,
    material: Option<MaterialId>,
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
                material,
                "urdf.mesh_format",
            );
        }
        name => return Err(invalid(format_args!("unsupported URDF geometry <{name}>"))),
    };
    build.primitive(node, shape, segments, material)
}

fn resolve_material(
    element: &Element,
    materials: &mut Materials<'_>,
    build: &mut Build<'_, '_>,
) -> Result<Option<MaterialId>, ImportError> {
    if element.child("color").is_some() || element.child("texture").is_some() {
        return read_material(element, build).map(Some);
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
