use std::collections::HashSet;
use std::io::Write;

use baozi_core::{KinematicJointKind, Scene};

use super::robotics::{self, Joint, Link, MeshAsset, Numbers};
use crate::{ExportContext, ExportError, ExportFormatInfo, FormatExporter};

/// Exports a MuJoCo MJCF body hierarchy and its binary STL companion assets.
/// Body frames and geometry use right-handed, Z-up meters with +Y forward.
#[derive(Debug, Clone, Copy, Default)]
pub struct MjcfExporter;

impl FormatExporter for MjcfExporter {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("mjcf", "MuJoCo XML Format (MJCF)", &["mjcf"])
    }

    fn export(
        &self,
        scene: &Scene,
        ctx: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        if scene.roots.is_empty() {
            return Err(ExportError::invalid_data(
                "MJCF requires at least one root body",
            ));
        }
        let links = robotics::project(scene, ctx)?;
        validate_links(&links, ctx)?;
        writeln!(writer, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>")?;
        writeln!(
            writer,
            "<mujoco model=\"{}\">",
            robotics::robot_name(scene, ctx)
        )?;
        writeln!(writer, "  <compiler angle=\"radian\" autolimits=\"true\"/>")?;
        write_assets(scene, &links, ctx, writer)?;
        writeln!(writer, "  <worldbody>")?;
        let mut open = Vec::new();
        for (index, link) in links.iter().enumerate() {
            ctx.check_cancelled()?;
            while open.last().copied() != link.parent {
                ctx.check_cancelled()?;
                close_body(&mut open, writer)?;
            }
            write_body(scene, link, 4 + 2 * open.len(), ctx, writer)?;
            open.push(index);
        }
        while !open.is_empty() {
            ctx.check_cancelled()?;
            close_body(&mut open, writer)?;
        }
        writeln!(writer, "  </worldbody>\n</mujoco>")?;
        Ok(())
    }
}

/// MuJoCo requires a moving body's mass and inertia to come from the body itself or
/// a descendant welded to it. A collision mesh can supply inferred mass properties.
fn validate_links(links: &[Link<'_>], ctx: &ExportContext<'_>) -> Result<(), ExportError> {
    let mut has_mass_source = vec![false; links.len()];
    for (index, link) in links.iter().enumerate().rev() {
        ctx.check_cancelled()?;
        has_mass_source[index] |= link.inertial.is_some() || !link.collisions.is_empty();
        if let Some(joint) = &link.joint
            && joint.kind != KinematicJointKind::Fixed
        {
            if joint
                .limits
                .is_some_and(|limits| limits.lower >= limits.upper)
            {
                return Err(ExportError::invalid_data(format!(
                    "MJCF joint {:?} requires a lower limit strictly below its upper limit",
                    joint.name
                )));
            }
            if !has_mass_source[index] {
                return Err(ExportError::invalid_data(format!(
                    "MJCF moving body {:?} requires mass properties or collision geometry on itself or a welded descendant",
                    link.name
                )));
            }
        } else if let Some(parent) = link.parent {
            has_mass_source[parent] |= has_mass_source[index];
        }
    }
    Ok(())
}

fn mesh_name(mesh: &MeshAsset) -> &str {
    mesh.filename.strip_suffix(".stl").expect("STL sidecar")
}

fn write_assets(
    scene: &Scene,
    links: &[Link<'_>],
    ctx: &ExportContext<'_>,
    writer: &mut dyn Write,
) -> Result<(), ExportError> {
    writeln!(writer, "  <asset>")?;
    let mut materials = HashSet::new();
    for link in links {
        ctx.check_cancelled()?;
        for mesh in link.visuals.iter().chain(&link.collisions) {
            ctx.check_cancelled()?;
            writeln!(
                writer,
                "    <mesh name=\"{}\" file=\"{}\"/>",
                mesh_name(mesh),
                mesh.filename
            )?;
        }
        for mesh in &link.visuals {
            ctx.check_cancelled()?;
            if let Some(id) = mesh.material
                && materials.insert(id)
                && let Some(color) = robotics::base_color(&scene[id])
            {
                writeln!(
                    writer,
                    "    <material name=\"{}\" rgba=\"{}\"/>",
                    robotics::material_name(id),
                    Numbers(color)
                )?;
            }
        }
    }
    writeln!(writer, "  </asset>")?;
    Ok(())
}

fn close_body(open: &mut Vec<usize>, writer: &mut dyn Write) -> Result<(), ExportError> {
    open.pop().expect("open ancestor body");
    let indent = 4 + 2 * open.len();
    writeln!(writer, "{:indent$}</body>", "")?;
    Ok(())
}

fn write_body(
    scene: &Scene,
    link: &Link<'_>,
    indent: usize,
    ctx: &ExportContext<'_>,
    writer: &mut dyn Write,
) -> Result<(), ExportError> {
    writeln!(
        writer,
        "{:indent$}<body name=\"{}\" pos=\"{}\" quat=\"{}\">",
        "",
        link.name,
        Numbers(link.pose.translation),
        Numbers(link.pose.rotation)
    )?;
    let indent = indent + 2;
    if let Some(body) = &link.inertial {
        writeln!(
            writer,
            "{:indent$}<inertial pos=\"{}\" mass=\"{}\" fullinertia=\"{}\"/>",
            "",
            Numbers(body.center_of_mass),
            body.mass_kg,
            Numbers(body.inertia_tensor)
        )?;
    }
    if let Some(joint) = &link.joint
        && joint.kind != KinematicJointKind::Fixed
    {
        write_joint(joint, indent, writer)?;
    }
    for mesh in &link.visuals {
        ctx.check_cancelled()?;
        write!(
            writer,
            "{:indent$}<geom type=\"mesh\" mesh=\"{}\" group=\"0\" contype=\"0\" conaffinity=\"0\"",
            "",
            mesh_name(mesh)
        )?;
        if let Some(id) = mesh.material
            && robotics::base_color(&scene[id]).is_some()
        {
            write!(writer, " material=\"{}\"", robotics::material_name(id))?;
        }
        writeln!(writer, " mass=\"0\"/>")?;
    }
    for mesh in &link.collisions {
        ctx.check_cancelled()?;
        write!(
            writer,
            "{:indent$}<geom type=\"mesh\" mesh=\"{}\" group=\"3\" contype=\"1\" conaffinity=\"1\"",
            "",
            mesh_name(mesh)
        )?;
        if let Some(physics) = mesh.material.and_then(|id| scene[id].physics) {
            if let Some(sliding) = physics.dynamic_friction.or(physics.static_friction) {
                write!(writer, " friction=\"{sliding} 0.005 0.0001\"")?;
            }
            if let Some(density) = physics.density_kg_m3 {
                write!(writer, " density=\"{density}\"")?;
            }
        }
        writeln!(writer, "/>")?;
    }
    Ok(())
}

fn write_joint(
    joint: &Joint<'_>,
    indent: usize,
    writer: &mut dyn Write,
) -> Result<(), ExportError> {
    let kind = match joint.kind {
        KinematicJointKind::Revolute | KinematicJointKind::Continuous => "hinge",
        KinematicJointKind::Prismatic => "slide",
        _ => return Err(ExportError::invalid_data("unsupported MJCF joint kind")),
    };
    write!(
        writer,
        "{:indent$}<joint name=\"{}\" type=\"{kind}\" axis=\"{}\"",
        "",
        joint.name,
        Numbers(joint.axis)
    )?;
    if let Some(limits) = joint.limits {
        write!(
            writer,
            " limited=\"true\" range=\"{}\"",
            Numbers([limits.lower, limits.upper])
        )?;
    } else {
        write!(writer, " limited=\"false\"")?;
    }
    if let Some(authored) = joint.authored {
        for (attribute, value) in [
            ("damping", authored.damping),
            ("frictionloss", authored.friction),
            ("stiffness", authored.stiffness),
        ] {
            if let Some(value) = value {
                write!(writer, " {attribute}=\"{value}\"")?;
            }
        }
    }
    writeln!(writer, "/>")?;
    Ok(())
}
