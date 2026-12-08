use std::f64::consts::FRAC_PI_2;
use std::io::Write;

use baozi_core::{JointLimits, KinematicJointKind, PhysicsMaterial, Scene};

use super::robotics::{self, CARDINAL_EPSILON, Link, Names, Numbers, Target, XmlAttr};
use crate::{ExportContext, ExportError, ExportFormatInfo, FormatExporter};

/// Exports a single rooted URDF link tree, with binary STL companion assets.
/// Link frames and geometry use [`baozi_core::SceneSpace::BLENDER`].
#[derive(Debug, Clone, Copy, Default)]
pub struct UrdfExporter;

impl FormatExporter for UrdfExporter {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("urdf", "Unified Robot Description Format (URDF)", &["urdf"])
    }

    fn export(
        &self,
        scene: &Scene,
        ctx: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        if scene.roots.len() != 1 {
            return Err(ExportError::invalid_data(
                "URDF requires exactly one root link",
            ));
        }
        let links = robotics::project(scene, Target::Urdf, ctx)?;
        if !scene.collision_filter_pairs.is_empty() {
            ctx.warn_loss(
                "urdf.collision_filters",
                "URDF has no collision pair exclusion element",
            )?;
        }
        let names = robotics::joint_names(&links);
        let root = &links[0].pose;
        if root.translation != [0.0; 3] || root.rotation != [1.0, 0.0, 0.0, 0.0] {
            ctx.warn_loss(
                "urdf.root_pose",
                "URDF leaves the root link's world pose to the application",
            )?;
        }
        writeln!(writer, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>")?;
        writeln!(
            writer,
            "<robot name=\"{}\">",
            robotics::robot_name(scene, ctx)
        )?;
        let mut geometry_names =
            [(); 2].map(|_| Names::new(links.iter().map(|link| link.name.as_str())));
        for link in &links {
            ctx.check_cancelled()?;
            write_link(scene, link, &mut geometry_names, ctx, writer)?;
            write_gazebo_surface(scene, link, ctx, writer)?;
        }
        for link in &links[1..] {
            ctx.check_cancelled()?;
            let mimic = link.joint.as_ref().and_then(|joint| {
                let follower = joint.authored?;
                Some((follower, follower.mimic.as_ref()?))
            });
            let mimic = match mimic {
                Some((follower, mimic)) => match names.get(mimic.joint.as_str()) {
                    Some(leader) => {
                        let offset = mimic
                            .displacement_offset(leader.authored.expect("named joint"), follower);
                        Some((leader.name.as_str(), mimic.multiplier, offset))
                    }
                    None => {
                        ctx.warn_loss(
                            "urdf.mimic_leader",
                            format!("URDF omits coupling to unexported joint {:?}", mimic.joint),
                        )?;
                        None
                    }
                },
                None => None,
            };
            write_joint(&links, link, mimic, ctx, writer)?;
        }
        writeln!(writer, "</robot>")?;
        Ok(())
    }
}

fn write_link(
    scene: &Scene,
    link: &Link<'_>,
    [visual_names, collision_names]: &mut [Names<'_>; 2],
    ctx: &ExportContext<'_>,
    writer: &mut dyn Write,
) -> Result<(), ExportError> {
    if link.is_site {
        writeln!(writer, "  <link name=\"{}\"/>", XmlAttr(&link.name))?;
        return Ok(());
    }
    writeln!(writer, "  <link name=\"{}\">", XmlAttr(&link.name))?;
    if let Some(body) = &link.inertial {
        let [xx, yy, zz, xy, xz, yz] = body.inertia_tensor;
        writeln!(writer, "    <inertial>")?;
        writeln!(
            writer,
            "      <origin xyz=\"{}\" rpy=\"0 0 0\"/>",
            Numbers(body.center_of_mass)
        )?;
        writeln!(writer, "      <mass value=\"{}\"/>", body.mass_kg)?;
        writeln!(
            writer,
            "      <inertia ixx=\"{xx}\" ixy=\"{xy}\" ixz=\"{xz}\" iyy=\"{yy}\" iyz=\"{yz}\" izz=\"{zz}\"/>"
        )?;
        writeln!(writer, "    </inertial>")?;
    }
    for (role, meshes, names) in [
        ("visual", &link.visuals, visual_names),
        ("collision", &link.collisions, collision_names),
    ] {
        for mesh in meshes {
            ctx.check_cancelled()?;
            let name = names.allocate(Some(&link.name), role);
            writeln!(writer, "    <{role} name=\"{}\">", XmlAttr(&name))?;
            writeln!(
                writer,
                "      <geometry><mesh filename=\"{}\"/></geometry>",
                mesh.filename
            )?;
            if role == "visual"
                && let Some(id) = mesh.material
                && let Some(color) = robotics::base_color(&scene[id])
            {
                writeln!(
                    writer,
                    "      <material name=\"{}\"><color rgba=\"{}\"/></material>",
                    robotics::material_name(id),
                    Numbers(color)
                )?;
            }
            if role == "collision"
                && let Some(physics) = mesh.material.and_then(|id| scene[id].physics)
            {
                write_collision_friction(physics, writer)?;
            }
            writeln!(writer, "    </{role}>")?;
        }
    }
    writeln!(writer, "  </link>")?;
    Ok(())
}

fn write_collision_friction(
    physics: PhysicsMaterial,
    writer: &mut dyn Write,
) -> Result<(), ExportError> {
    if physics.static_friction.is_none() && physics.dynamic_friction.is_none() {
        return Ok(());
    }
    writeln!(
        writer,
        "      <drake:proximity_properties xmlns:drake=\"http://drake.mit.edu\">"
    )?;
    for (name, value) in [
        ("mu_static", physics.static_friction),
        ("mu_dynamic", physics.dynamic_friction),
    ] {
        if let Some(value) = value {
            writeln!(writer, "        <drake:{name} value=\"{value}\"/>")?;
        }
    }
    writeln!(writer, "      </drake:proximity_properties>")?;
    Ok(())
}

fn write_gazebo_surface(
    scene: &Scene,
    link: &Link<'_>,
    ctx: &mut ExportContext<'_>,
    writer: &mut dyn Write,
) -> Result<(), ExportError> {
    let mut friction = None;
    let mut restitution = None;
    for mesh in &link.collisions {
        ctx.check_cancelled()?;
        if let Some(physics) = mesh.material.and_then(|id| scene[id].physics) {
            let sliding = physics.dynamic_friction.or(physics.static_friction);
            if friction.zip(sliding).is_some_and(|(a, b)| a != b)
                || restitution
                    .zip(physics.restitution)
                    .is_some_and(|(a, b)| a != b)
            {
                ctx.warn_loss("urdf.collision_materials", format!(
                    "URDF Gazebo collision settings are shared by link {:?}; using the first authored friction and restitution",
                    link.name,
                ))?;
            }
            friction = friction.or(sliding);
            restitution = restitution.or(physics.restitution);
        }
    }
    if friction.is_none() && restitution.is_none() {
        return Ok(());
    }
    // Gazebo's URDF converter copies the SDF surface to the link's collisions.
    writeln!(writer, "  <gazebo reference=\"{}\">", XmlAttr(&link.name))?;
    writeln!(writer, "    <collision><surface>")?;
    if let Some(value) = friction {
        writeln!(
            writer,
            "      <friction><ode><mu>{value}</mu><mu2>{value}</mu2></ode></friction>"
        )?;
    }
    if let Some(value) = restitution {
        writeln!(
            writer,
            "      <bounce><restitution_coefficient>{value}</restitution_coefficient><threshold>0</threshold></bounce>"
        )?;
    }
    writeln!(writer, "    </surface></collision>\n  </gazebo>")?;
    Ok(())
}

fn write_joint(
    links: &[Link<'_>],
    link: &Link<'_>,
    mimic: Option<(&str, f64, f64)>,
    ctx: &mut ExportContext<'_>,
    writer: &mut dyn Write,
) -> Result<(), ExportError> {
    let joint = link.joint.as_ref().expect("non-root link has a joint");
    let parent = &links[link.parent.expect("non-root link has a parent")];
    let kind = match joint.kind {
        KinematicJointKind::Fixed => "fixed",
        KinematicJointKind::Revolute => "revolute",
        KinematicJointKind::Continuous => "continuous",
        KinematicJointKind::Prismatic => "prismatic",
        _ => return Err(ExportError::invalid_data("unsupported URDF joint kind")),
    };
    writeln!(
        writer,
        "  <joint name=\"{}\" type=\"{kind}\">",
        XmlAttr(&joint.name)
    )?;
    writeln!(writer, "    <parent link=\"{}\"/>", XmlAttr(&parent.name))?;
    writeln!(writer, "    <child link=\"{}\"/>", XmlAttr(&link.name))?;
    writeln!(
        writer,
        "    <origin xyz=\"{}\" rpy=\"{}\"/>",
        Numbers(link.pose.translation),
        Numbers(roll_pitch_yaw(link.pose.rotation))
    )?;
    if joint.kind != KinematicJointKind::Fixed {
        writeln!(writer, "    <axis xyz=\"{}\"/>", Numbers(joint.axis))?;
        let bounds = if matches!(
            joint.kind,
            KinematicJointKind::Revolute | KinematicJointKind::Prismatic
        ) {
            Some(match joint.limits {
                Some(limits) => limits,
                None => {
                    ctx.warn_loss(
                        "urdf.joint_limits",
                        format!(
                            "joint {:?} has no bounds; URDF uses zero lower and upper limits",
                            joint.name
                        ),
                    )?;
                    JointLimits::new(0.0, 0.0)
                }
            })
        } else {
            None
        };
        if joint.effort.is_none() || joint.velocity.is_none() {
            ctx.warn_loss(
                "urdf.joint_actuator_limits",
                format!("URDF joint {:?} is missing an effort or velocity limit; defaults are 100 and 10 respectively", joint.name),
            )?;
        }
        {
            let effort = joint
                .effort
                .map_or_else(|| "100.0".to_owned(), |value| value.to_string());
            let velocity = joint
                .velocity
                .map_or_else(|| "10.0".to_owned(), |value| value.to_string());
            write!(writer, "    <limit")?;
            if let Some(limits) = bounds {
                write!(
                    writer,
                    " lower=\"{}\" upper=\"{}\"",
                    limits.lower, limits.upper
                )?;
            }
            writeln!(writer, " effort=\"{effort}\" velocity=\"{velocity}\"/>")?;
        }
        if let Some(authored) = joint.authored {
            if authored.damping.is_some() || authored.friction.is_some() {
                writeln!(
                    writer,
                    "    <dynamics damping=\"{}\" friction=\"{}\"/>",
                    authored.damping.unwrap_or(0.0),
                    authored.friction.unwrap_or(0.0)
                )?;
            }
            if authored.stiffness.is_some() {
                ctx.warn_loss(
                    "urdf.joint_stiffness",
                    "URDF 1.0 has no joint spring stiffness field",
                )?;
            }
        }
    }
    if let Some((leader, multiplier, offset)) = mimic {
        if !offset.is_finite() {
            return Err(ExportError::invalid_data(format!(
                "URDF mimic offset for joint {:?} exceeds the finite range",
                joint.name
            )));
        }
        writeln!(
            writer,
            "    <mimic joint=\"{}\" multiplier=\"{multiplier}\" offset=\"{offset}\"/>",
            XmlAttr(leader)
        )?;
    }
    writeln!(writer, "  </joint>")?;
    Ok(())
}

/// URDF applies roll about X, pitch about Y, then yaw about Z (Rz * Ry * Rx).
/// At gimbal lock the remaining rotation is represented entirely by yaw.
fn roll_pitch_yaw([w, x, y, z]: [f64; 4]) -> [f64; 3] {
    let r00 = 1.0 - 2.0 * (y * y + z * z);
    let r10 = 2.0 * (x * y + w * z);
    let cos_pitch = r00.hypot(r10);
    let pitch = (2.0 * (w * y - x * z)).atan2(cos_pitch);
    let angles = if cos_pitch <= CARDINAL_EPSILON {
        let r01 = 2.0 * (x * y - w * z);
        let r11 = 1.0 - 2.0 * (x * x + z * z);
        [0.0, pitch, (-r01).atan2(r11)]
    } else {
        let roll = (2.0 * (y * z + w * x)).atan2(1.0 - 2.0 * (x * x + y * y));
        [roll, pitch, r10.atan2(r00)]
    };
    angles.map(|angle| {
        let cardinal = (angle / FRAC_PI_2).round() * FRAC_PI_2;
        if (angle - cardinal).abs() < CARDINAL_EPSILON {
            cardinal
        } else {
            angle
        }
    })
}
