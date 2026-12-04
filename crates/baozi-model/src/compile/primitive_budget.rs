use crate::budget::{ModelLedger, overflow, product};
use crate::error::{ModelError, ModelErrorKind};
use crate::mesh::PolyMesh;
use crate::primitives::*;
use crate::recipe::NodeDef;

pub(super) fn build(
    op: &NodeDef,
    ledger: &mut ModelLedger,
) -> Result<Option<PolyMesh>, ModelError> {
    let mesh = match op {
        NodeDef::Box { size } => {
            reserve(ledger, 8, 12)?;
            make_box(*size)
        }
        NodeDef::ChamferedBox { size, chamfer } => {
            reserve(ledger, 24, 44)?;
            make_chamfered_box(*size, *chamfer)
        }
        NodeDef::Cylinder {
            radius_bottom,
            radius_top,
            height,
            segments,
        } => {
            let count = segments_checked(ledger, *segments)?;
            let vertices = if *radius_bottom == 0.0 || *radius_top == 0.0 {
                count + 1
            } else {
                product(count, 2)?
            };
            reserve(ledger, vertices, triangle_estimate(vertices, 4)?)?;
            make_cylinder(*radius_bottom, *radius_top, *height, *segments)
        }
        NodeDef::Cone {
            radius,
            height,
            segments,
        } => {
            let count = segments_checked(ledger, *segments)?;
            reserve(ledger, count + 1, triangle_estimate(count + 1, 4)?)?;
            make_cylinder(*radius, 0.0, *height, *segments)
        }
        NodeDef::Sphere {
            radius,
            segments_u,
            segments_v,
        } => {
            let longitude = segments_checked(ledger, *segments_u)?;
            let latitude = segments_checked(ledger, *segments_v)?;
            let vertices = product(longitude, latitude.saturating_sub(1))?
                .checked_add(2)
                .ok_or_else(overflow)?;
            reserve(ledger, vertices, triangle_estimate(vertices, 4)?)?;
            make_sphere(*radius, *segments_u, *segments_v)
        }
        NodeDef::Capsule {
            radius,
            cylinder_height,
            segments_u,
            segments_v,
        } => {
            let longitude = segments_checked(ledger, *segments_u)?;
            let latitude = segments_checked(ledger, *segments_v)?;
            let rings = product(latitude, 2)?.saturating_sub(usize::from(*cylinder_height == 0.0));
            let vertices = product(longitude, rings)?
                .checked_add(2)
                .ok_or_else(overflow)?;
            reserve(ledger, vertices, triangle_estimate(vertices, 4)?)?;
            make_capsule(*radius, *cylinder_height, *segments_u, *segments_v)
        }
        NodeDef::Torus {
            major_radius,
            minor_radius,
            major_segments,
            minor_segments,
        } => {
            let major = segments_checked(ledger, *major_segments)?;
            let minor = segments_checked(ledger, *minor_segments)?;
            let vertices = product(major, minor)?;
            reserve(ledger, vertices, product(vertices, 2)?)?;
            make_torus(
                *major_radius,
                *minor_radius,
                *major_segments,
                *minor_segments,
            )
        }
        NodeDef::Extrude {
            profile,
            height,
            top_chamfer,
            bottom_chamfer,
        } => {
            let count = profile
                .holes
                .iter()
                .try_fold(profile.outer.len(), |sum, ring| {
                    sum.checked_add(ring.len()).ok_or_else(overflow)
                })?;
            profile_bound(count, ledger)?;
            let vertices = product(
                count,
                2 + usize::from(top_chamfer.is_some()) + usize::from(bottom_chamfer.is_some()),
            )?;
            let triangles = triangle_estimate(vertices, 4)?
                .checked_add(product(profile.holes.len(), 4)?)
                .ok_or_else(overflow)?;
            reserve(ledger, vertices, triangles)?;
            extrude_profile(profile, *height, *top_chamfer, *bottom_chamfer)
        }
        NodeDef::Revolve {
            points_rz,
            segments,
        } => {
            let count = segments_checked(ledger, *segments)?;
            profile_bound(points_rz.len(), ledger)?;
            let vertices = points_rz.iter().try_fold(0usize, |sum, point| {
                sum.checked_add(if point[0] == 0.0 { 1 } else { count })
                    .ok_or_else(overflow)
            })?;
            reserve(ledger, vertices, product(vertices, 2)?)?;
            revolve_profile(points_rz, *segments)
        }
        _ => return Ok(None),
    }?;
    Ok(Some(mesh))
}

fn segments_checked(ledger: &ModelLedger, segments: u32) -> Result<usize, ModelError> {
    ledger.check_segments(segments)?;
    Ok(segments as usize)
}

fn profile_bound(points: usize, ledger: &ModelLedger) -> Result<(), ModelError> {
    if points > ledger.budget().max_profile_points {
        return Err(ModelError::new(
            ModelErrorKind::BudgetExceeded,
            format!("profile has {points} points"),
        ));
    }
    Ok(())
}

fn triangle_estimate(vertices: usize, discount: usize) -> Result<usize, ModelError> {
    Ok(product(vertices, 2)?.saturating_sub(discount))
}

fn reserve(ledger: &mut ModelLedger, vertices: usize, triangles: usize) -> Result<(), ModelError> {
    ledger.charge_geometry(vertices, triangles)?;
    ledger.charge_buffer(vertices, 40)?;
    ledger.charge_buffer(triangles, 192)
}
