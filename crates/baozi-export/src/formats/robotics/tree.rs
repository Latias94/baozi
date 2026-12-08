use baozi_core::{AuthoredTransform64, NodeId, Scene, physics::robotics_geometry_parent};

use super::{
    Joint, Link, Names, Pose, RoboticsSpaceMap, Target, geometry, source_joint_name,
    warn_animation_loss, warn_joint_loss,
};
use crate::{ExportContext, ExportError};

struct Visit {
    id: NodeId,
    parent: Option<usize>,
    inherited: Option<AuthoredTransform64>,
    owner_has_explicit_collision: bool,
}

/// Projects the validated tree in authored depth-first order and stages link-local meshes.
pub(in crate::formats) fn project<'a>(
    scene: &'a Scene,
    target: Target,
    ctx: &mut ExportContext<'_>,
) -> Result<Vec<Link<'a>>, ExportError> {
    ctx.check_cancelled()?;
    let map = RoboticsSpaceMap::new(scene.space)?;
    let mut link_names = Names::new(scene.nodes.iter().filter_map(|node| node.name.as_deref()));
    let mut joint_names = Names::new(scene.nodes.iter().filter_map(source_joint_name));
    let mut filter_endpoints = std::collections::HashSet::new();
    for &pair in &scene.collision_filter_pairs {
        ctx.check_cancelled()?;
        filter_endpoints.extend(pair);
    }
    let mut geometry = geometry::Projection::new(scene, map, target);
    let mut links = Vec::with_capacity(scene.nodes.len());
    let mut pending: Vec<_> = scene
        .roots
        .iter()
        .rev()
        .map(|&id| Visit {
            id,
            parent: None,
            inherited: None,
            owner_has_explicit_collision: false,
        })
        .collect();
    while let Some(Visit {
        id,
        mut parent,
        inherited,
        owner_has_explicit_collision,
    }) = pending.pop()
    {
        ctx.check_cancelled()?;
        let node = &scene[id];
        let authored = node.local_transform_f64();
        let local = inherited.map_or(authored, |frame| frame.compose(authored));
        let physical = node.joint.is_some() || node.rigid_body.is_some();
        if node.transform_pivot
            && !physical
            && !node.is_site
            && node.mesh_instances.is_empty()
            && !filter_endpoints.contains(&id)
        {
            pending.extend(node.children.iter().rev().copied().map(|id| Visit {
                id,
                parent,
                inherited: Some(local),
                owner_has_explicit_collision,
            }));
            continue;
        }

        let name = if target.is_mjcf() && node.is_site {
            node.name.clone().expect("validated named site")
        } else {
            link_names.allocate(node.name.as_deref(), "link")
        };
        warn_joint_loss(node, &name, target, ctx)?;
        let rebase_urdf_root = !target.is_mjcf() && parent.is_none() && inherited.is_some();
        let (pose, residual) = if rebase_urdf_root && links.is_empty() && !physical {
            // The first concrete link supplies URDF's root. Its geometry and
            // its descendants absorb the pose of the omitted root pivot.
            (identity_pose(), Some(local))
        } else {
            if rebase_urdf_root {
                if links.is_empty() {
                    // URDF needs an explicit parent for an articulated root branch.
                    links.push(Link {
                        source: scene.roots[0],
                        name: link_names.allocate(None, "world"),
                        is_site: false,
                        parent: None,
                        pose: identity_pose(),
                        inertial: None,
                        joint: None,
                        visuals: Vec::new(),
                        collisions: Vec::new(),
                    });
                }
                parent = Some(0);
            }
            let exact = node.is_site || inherited.is_some() || node.transform_f64.is_some();
            match map.pose(local, exact, &name) {
                Ok(pose) => (pose, None),
                Err(_) if inherited.is_some() && !physical => {
                    // A rigid body frame cannot carry scale or shear. Bake the
                    // linear part of a visual branch into its link-local geometry.
                    let mut matrix = local.to_matrix_f64();
                    let [x, y, z, _] = matrix[3];
                    matrix[3] = [0.0, 0.0, 0.0, 1.0];
                    let pose = Pose {
                        translation: map.point([x, y, z])?,
                        ..identity_pose()
                    };
                    (pose, Some(AuthoredTransform64::Matrix(matrix)))
                }
                Err(error) => return Err(error),
            }
        };
        let inertial = map.inertial(node, &name, ctx)?;
        let joint = (parent.is_some() || node.joint.is_some() && target.is_mjcf())
            .then(|| Joint::new(node, &name, &mut joint_names, map))
            .transpose()?;
        let geometry::LinkGeometry {
            visuals,
            collisions,
            has_explicit_collision,
        } = geometry.stage_link(
            node,
            residual,
            &name,
            !physical && owner_has_explicit_collision,
            ctx,
        )?;
        let owner_has_explicit_collision = if physical {
            has_explicit_collision
        } else {
            owner_has_explicit_collision
        };
        let index = links.len();
        links.push(Link {
            source: id,
            name,
            is_site: node.is_site,
            parent,
            pose,
            inertial,
            joint,
            visuals,
            collisions,
        });
        pending.extend(
            node.children
                .iter()
                .rev()
                .copied()
                .filter(|&child| robotics_geometry_parent(&scene[child]).is_none())
                .map(|id| Visit {
                    id,
                    parent: if target.is_mjcf() && node.is_site {
                        parent
                    } else {
                        Some(index)
                    },
                    inherited: if target.is_mjcf() && node.is_site {
                        Some(local)
                    } else {
                        residual
                    },
                    owner_has_explicit_collision,
                }),
        );
    }
    if links.is_empty() {
        return Err(ExportError::invalid_data(
            "robotics export requires at least one link",
        ));
    }
    warn_animation_loss(scene, &links, &geometry.visual_materials, ctx)?;
    Ok(links)
}

fn identity_pose() -> Pose {
    Pose {
        translation: [0.0; 3],
        rotation: [1.0, 0.0, 0.0, 0.0],
    }
}
