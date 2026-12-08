use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Write;

use baozi_core::{KinematicJointKind, Scene};

use super::robotics::{self, Joint, Link, MeshAsset, Numbers, Target, XmlAttr};
use crate::{ExportContext, ExportError, ExportFormatInfo, FormatExporter};

/// Exports a MuJoCo MJCF body hierarchy and its binary STL companion assets.
/// Body frames and geometry use [`baozi_core::SceneSpace::BLENDER`].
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
        let links = robotics::project(scene, Target::Mjcf, ctx)?;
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
        writeln!(writer, "  </worldbody>")?;
        write_couplings(&links, ctx, writer)?;
        write_exclusions(scene, &links, ctx, writer)?;
        writeln!(writer, "</mujoco>")?;
        Ok(())
    }
}

fn write_couplings(
    links: &[Link<'_>],
    ctx: &mut ExportContext<'_>,
    writer: &mut dyn Write,
) -> Result<(), ExportError> {
    let names = robotics::joint_names(links);
    let mut open = false;
    for follower in links.iter().filter_map(|link| link.joint.as_ref()) {
        ctx.check_cancelled()?;
        let Some(mimic) = follower.authored.and_then(|joint| joint.mimic.as_ref()) else {
            continue;
        };
        let Some(leader) = names.get(mimic.joint.as_str()).filter(|leader| {
            follower.kind != KinematicJointKind::Fixed && leader.kind != KinematicJointKind::Fixed
        }) else {
            ctx.warn_loss(
                "mjcf.mimic_joint",
                format!(
                    "MJCF joint equality requires two exported movable joints for {:?}",
                    follower.name
                ),
            )?;
            continue;
        };
        if !open {
            writeln!(writer, "  <equality>")?;
            open = true;
        }
        writeln!(
            writer,
            "    <joint joint1=\"{}\" joint2=\"{}\" polycoef=\"{} {} 0 0 0\"/>",
            XmlAttr(&follower.name),
            XmlAttr(&leader.name),
            mimic.offset,
            mimic.multiplier
        )?;
    }
    if open {
        writeln!(writer, "  </equality>")?;
    }
    Ok(())
}

fn write_exclusions(
    scene: &Scene,
    links: &[Link<'_>],
    ctx: &mut ExportContext<'_>,
    writer: &mut dyn Write,
) -> Result<(), ExportError> {
    if scene.collision_filter_pairs.is_empty() {
        return Ok(());
    }
    let names: HashMap<_, _> = links
        .iter()
        .map(|link| (link.source, link.name.as_str()))
        .collect();
    let mut pairs = BTreeSet::new();
    for mut pair in scene.collision_filter_pairs.iter().copied() {
        ctx.check_cancelled()?;
        pair.sort_unstable();
        if let [Some(a), Some(b)] = pair.map(|id| names.get(&id)) {
            pairs.insert([*a, *b]);
        } else {
            ctx.warn_loss(
                "mjcf.collision_filter",
                format!("MJCF could not export both bodies for collision filter {pair:?}"),
            )?;
        }
    }
    if !pairs.is_empty() {
        writeln!(writer, "  <contact>")?;
        for [a, b] in pairs {
            ctx.check_cancelled()?;
            writeln!(
                writer,
                "    <exclude body1=\"{}\" body2=\"{}\"/>",
                XmlAttr(a),
                XmlAttr(b)
            )?;
        }
        writeln!(writer, "  </contact>")?;
    }
    Ok(())
}

/// MuJoCo requires a moving body's mass and inertia to come from the body itself or
/// a descendant welded to it. Mesh geoms with mass or density can supply inferred mass properties.
fn validate_links(links: &[Link<'_>], ctx: &mut ExportContext<'_>) -> Result<(), ExportError> {
    let mut has_mass_source = vec![false; links.len()];
    for (index, link) in links.iter().enumerate().rev() {
        ctx.check_cancelled()?;
        if let Some(body) = &link.inertial {
            validate_inertia(&link.name, body.inertia_tensor)?;
        }
        has_mass_source[index] |= link.inertial.is_some()
            || !link.collisions.is_empty()
            || link.visuals.iter().any(|mesh| mesh.contact != [0, 0]);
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
            if joint.effort.is_some() || joint.velocity.is_some() {
                ctx.warn_loss(
                    "mjcf.joint_actuator_limits",
                    format!(
                        "MJCF export omits effort or velocity limits for joint {:?}",
                        joint.name
                    ),
                )?;
            }
        } else if let Some(parent) = link.parent {
            has_mass_source[parent] |= has_mass_source[index];
        }
    }
    Ok(())
}

fn validate_inertia(body: &str, [xx, yy, zz, xy, xz, yz]: [f64; 6]) -> Result<(), ExportError> {
    // Scale the positive definite tensor before Jacobi rotations and the trace comparison.
    let scale = xx.max(yy).max(zz);
    let mut tensor =
        [[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]].map(|row| row.map(|value| value / scale));
    for _ in 0..24 {
        let (p, q) = [(0, 1), (0, 2), (1, 2)]
            .into_iter()
            .max_by(|&(a, b), &(c, d)| tensor[a][b].abs().total_cmp(&tensor[c][d].abs()))
            .expect("off-diagonal entries");
        let off_diagonal = tensor[p][q];
        if off_diagonal.abs() <= f64::EPSILON {
            break;
        }
        let half_gap = (tensor[q][q] - tensor[p][p]) / 2.0;
        let tangent = off_diagonal / (half_gap + half_gap.hypot(off_diagonal).copysign(half_gap));
        let cosine = 1.0 / tangent.hypot(1.0);
        let sine = tangent * cosine;
        tensor[p][p] -= tangent * off_diagonal;
        tensor[q][q] += tangent * off_diagonal;
        tensor[p][q] = 0.0;
        tensor[q][p] = 0.0;
        let r = 3 - p - q;
        let a = cosine * tensor[p][r] - sine * tensor[q][r];
        let b = sine * tensor[p][r] + cosine * tensor[q][r];
        tensor[p][r] = a;
        tensor[r][p] = a;
        tensor[q][r] = b;
        tensor[r][q] = b;
    }
    let mut moments = [tensor[0][0], tensor[1][1], tensor[2][2]];
    moments.sort_by(f64::total_cmp);
    let [smallest, middle, largest] = moments;
    if largest > smallest + middle + 1e-6 * (smallest + middle + largest) {
        let moments = moments.map(|value| value * scale);
        return Err(ExportError::invalid_data(format!(
            "MJCF body {body:?} has principal moments {moments:?} that violate the inertia triangle inequality"
        )));
    }
    Ok(())
}

fn mesh_name(mesh: &MeshAsset) -> XmlAttr<'_> {
    XmlAttr(mesh.name.as_deref().expect("MJCF mesh has a name"))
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
        XmlAttr(&link.name),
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
    for (group, meshes) in [(0, &link.visuals), (3, &link.collisions)] {
        for mesh in meshes {
            ctx.check_cancelled()?;
            let [contype, conaffinity] = mesh.contact;
            write!(
                writer,
                "{:indent$}<geom type=\"mesh\" mesh=\"{}\" group=\"{group}\" contype=\"{contype}\" conaffinity=\"{conaffinity}\"",
                "",
                mesh_name(mesh)
            )?;
            if group == 0
                && let Some(id) = mesh.material
                && robotics::base_color(&scene[id]).is_some()
            {
                write!(writer, " material=\"{}\"", robotics::material_name(id))?;
            }
            let massless = group == 0 && mesh.contact == [0, 0];
            let physics = mesh.material.and_then(|id| scene[id].physics);
            let sliding =
                physics.and_then(|physics| physics.dynamic_friction.or(physics.static_friction));
            if let Some([source_sliding, torsion, rolling]) =
                robotics::geom_friction(scene, mesh.instance)
            {
                let sliding = sliding.unwrap_or(f64::from(source_sliding));
                write!(writer, " friction=\"{sliding} {torsion} {rolling}\"")?;
            } else if !massless && let Some(sliding) = sliding {
                write!(writer, " friction=\"{sliding} 0.005 0.0001\"")?;
            }
            if !massless && let Some(restitution) = physics.and_then(|physics| physics.restitution)
            {
                // Convert restitution to the damping ratio of an underdamped spring-damper.
                // MuJoCo's contact impedance and solver also affect the resulting bounce.
                let log = restitution.max(f64::MIN_POSITIVE).ln();
                let ratio = (-log / log.hypot(std::f64::consts::PI)).max(1e-6);
                write!(writer, " solref=\"0.02 {ratio}\"")?;
            }
            if massless {
                write!(writer, " mass=\"0\"")?;
            } else if let Some(density) = physics.and_then(|physics| physics.density_kg_m3) {
                write!(writer, " density=\"{density}\"")?;
            }
            writeln!(writer, "/>")?;
        }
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
        XmlAttr(&joint.name),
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
