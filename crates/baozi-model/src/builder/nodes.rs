use super::{
    normalize_edge_selector, normalize_numbers, normalize_placements, normalize_selector,
    normalize_transform, surface,
};
use crate::error::{ModelError, ModelErrorKind};
use crate::ops::DeformKind;
use crate::recipe::{ALIGN_AXES_REQUIRED, ExternalCleanupStep, NodeDef, normalize_profile};

pub(super) fn normalize_node(node: &mut NodeDef) -> Result<(), ModelError> {
    match node {
        NodeDef::Box { size } => normalize_numbers(size),
        NodeDef::ChamferedBox { size, chamfer } => {
            normalize_numbers(size.iter_mut().chain([chamfer]))
        }
        NodeDef::Cylinder {
            radius_bottom,
            radius_top,
            height,
            ..
        } => normalize_numbers([radius_bottom, radius_top, height]),
        NodeDef::Cone { radius, height, .. } => normalize_numbers([radius, height]),
        NodeDef::Sphere { radius, .. } => normalize_numbers([radius]),
        NodeDef::Capsule {
            radius,
            cylinder_height,
            ..
        } => normalize_numbers([radius, cylinder_height]),
        NodeDef::Torus {
            major_radius,
            minor_radius,
            ..
        } => normalize_numbers([major_radius, minor_radius]),
        NodeDef::Extrude {
            profile,
            height,
            top_chamfer,
            bottom_chamfer,
            top_fillet_m,
            bottom_fillet_m,
            ..
        } => {
            normalize_profile(profile)?;
            normalize_numbers(
                [height]
                    .into_iter()
                    .chain(top_chamfer)
                    .chain(bottom_chamfer)
                    .chain(top_fillet_m)
                    .chain(bottom_fillet_m),
            )
        }
        NodeDef::Sweep {
            profile,
            path,
            scale_end,
            profile_scale_curve,
        } => {
            normalize_profile(profile)?;
            path.normalize_floats()?;
            normalize_numbers(
                scale_end
                    .iter_mut()
                    .chain(profile_scale_curve.iter_mut().flatten().flatten()),
            )
        }
        NodeDef::Loft { sections, .. } => sections.iter_mut().try_for_each(|section| {
            normalize_profile(&mut section.profile)?;
            normalize_transform(&mut section.transform)
        }),
        NodeDef::SkeletonHull { nodes, .. } => nodes.iter_mut().try_for_each(|node| {
            normalize_numbers(
                node.position
                    .iter_mut()
                    .chain(&mut node.radius)
                    .chain([&mut node.roll_deg]),
            )
            .map_err(|mut error| {
                error.message = format!("skeleton_hull node {:?}: {}", node.id, error.message);
                error
            })
        }),
        NodeDef::Shell {
            thickness,
            open_faces,
            ..
        } => {
            normalize_numbers([thickness])?;
            if let Some(selector) = open_faces {
                normalize_selector(selector)?;
            }
            Ok(())
        }
        NodeDef::InsetFaces {
            selector,
            distance,
            depth,
            ..
        } => {
            normalize_numbers([distance, depth])?;
            normalize_selector(selector)
        }
        NodeDef::ExtrudeFaces {
            selector,
            distance,
            scale,
            ..
        } => {
            normalize_numbers([distance, scale])?;
            normalize_selector(selector)
        }
        NodeDef::FaceFeature {
            selector,
            up,
            operation,
            ..
        } => {
            normalize_selector(selector)?;
            normalize_numbers(up.iter_mut().flatten())?;
            operation.normalize_floats()
        }
        NodeDef::Deform { deform, .. } => match deform {
            DeformKind::Bend { angle_deg, .. }
            | DeformKind::BendCentered { angle_deg, .. }
            | DeformKind::Twist { angle_deg, .. } => normalize_numbers([angle_deg]),
            DeformKind::Taper {
                scale_start,
                scale_end,
                ..
            } => normalize_numbers(scale_start.iter_mut().chain(scale_end)),
        },
        NodeDef::LatticeDeform { offsets, .. } => normalize_numbers(offsets.iter_mut().flatten()),
        NodeDef::TransferNormals {
            mode,
            blend,
            face_selector,
            ..
        } => {
            normalize_numbers([blend])?;
            if let crate::NormalTransferMode::Sphere { center, radii } = mode {
                normalize_numbers(center.iter_mut().chain(radii.iter_mut().flatten()))?;
            }
            face_selector.iter_mut().try_for_each(normalize_selector)
        }
        NodeDef::BevelEdges {
            selector, width, ..
        } => {
            normalize_numbers([width])?;
            normalize_edge_selector(selector)
        }
        NodeDef::Subdivide { creases, .. } => creases.iter_mut().try_for_each(|rule| {
            normalize_numbers([&mut rule.weight])?;
            normalize_edge_selector(&mut rule.selector)
        }),
        NodeDef::Revolve { points_rz, .. } => normalize_numbers(points_rz.iter_mut().flatten()),
        NodeDef::Transform { transform, .. } => normalize_transform(transform),
        NodeDef::Align { x, y, z, .. } => {
            let axes = [x, y, z];
            if axes.iter().all(|axis| axis.is_none()) {
                return Err(ModelError::new(
                    ModelErrorKind::InvalidRecipe,
                    ALIGN_AXES_REQUIRED,
                ));
            }
            normalize_numbers(axes.into_iter().flatten().map(|axis| &mut axis.offset))
        }
        NodeDef::PaintMaterial { selector, .. } | NodeDef::TagFaces { selector, .. } => {
            normalize_selector(selector)
        }
        NodeDef::ArrayLinear { step, .. } => normalize_numbers(step),
        NodeDef::ArrayRadial {
            axis, angle_deg, ..
        } => normalize_numbers(axis.iter_mut().chain([angle_deg])),
        NodeDef::DefineSockets { sockets, .. } => sockets.iter_mut().try_for_each(|socket| {
            normalize_numbers(
                socket
                    .origin
                    .iter_mut()
                    .chain(&mut socket.up)
                    .chain(&mut socket.forward),
            )
        }),
        NodeDef::Group { children } => normalize_placements(children),
        NodeDef::PlaceOnTop { gap, .. } => normalize_numbers([gap]),
        NodeDef::ConditionExternal { steps, .. } => {
            steps.iter_mut().try_for_each(|step| match step {
                ExternalCleanupStep::Simplify {
                    target_ratio,
                    max_error,
                    ..
                } => normalize_numbers(target_ratio.iter_mut().chain(max_error)),
                ExternalCleanupStep::RecomputeNormals {
                    smooth_angle_deg, ..
                } => normalize_numbers(smooth_angle_deg),
                ExternalCleanupStep::RemoveDegenerates {}
                | ExternalCleanupStep::WeldVertices {}
                | ExternalCleanupStep::FixInfacingNormals {} => Ok(()),
            })
        }
        NodeDef::FitBounds {
            target_extent_m,
            fit_box_m,
            ..
        } => normalize_numbers(
            target_extent_m
                .iter_mut()
                .chain(fit_box_m.iter_mut().flatten()),
        ),
        NodeDef::CollisionProxy { kind, margin_m, .. } => {
            kind.validate()?;
            normalize_numbers([margin_m])
        }
        NodeDef::AutoUv {
            angle_threshold_deg,
            ..
        } => normalize_numbers([angle_threshold_deg]),
        NodeDef::BakeSurfaceMaps {
            edge_wear,
            cavity_ao,
            micro_roughness_noise,
            ..
        } => surface::normalize_bake(
            edge_wear.as_mut(),
            cavity_ao.as_mut(),
            micro_roughness_noise.as_mut(),
        ),
        NodeDef::ProjectDecal {
            face_selector,
            projection,
            pattern,
            lift_m,
            ..
        } => {
            normalize_selector(face_selector)?;
            normalize_numbers(lift_m)?;
            surface::normalize_projection(projection)?;
            surface::normalize_pattern(pattern)?;
            crate::ops::decal::validate_pattern_paint(pattern)
        }
        NodeDef::Mirror { .. }
        | NodeDef::AsOrigin { .. }
        | NodeDef::Boolean { .. }
        | NodeDef::AttachSocket { .. }
        | NodeDef::ExternalPart { .. }
        | NodeDef::ExternalSolid { .. } => Ok(()),
    }
}
