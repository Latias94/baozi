use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::MaterialSlotId;
use crate::mesh::PolyMesh;
use crate::primitives::*;
use crate::recipe::{NodeDef, UpAxis};

pub(super) fn build(
    op: &NodeDef,
    up_axis: UpAxis,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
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
            circumscribed,
        } => {
            let count = segments_checked(ledger, *segments)?;
            let vertices = if *radius_bottom == 0.0 || *radius_top == 0.0 {
                count.checked_add(1).ok_or_else(overflow)?
            } else {
                product(count, 2)?
            };
            reserve(ledger, vertices, triangle_estimate(vertices, 4)?)?;
            make_cylinder_envelope(
                [*radius_bottom, *radius_top],
                *height,
                *segments,
                *circumscribed,
                ledger.budget(),
            )
        }
        NodeDef::Cone {
            radius,
            height,
            segments,
        } => {
            let vertices = segments_checked(ledger, *segments)?
                .checked_add(1)
                .ok_or_else(overflow)?;
            reserve(ledger, vertices, triangle_estimate(vertices, 4)?)?;
            make_cylinder_with_budget(*radius, 0.0, *height, *segments, ledger.budget())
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
            make_sphere_with_budget(*radius, *segments_u, *segments_v, ledger.budget())
        }
        NodeDef::Capsule {
            radius,
            cylinder_height,
            segments_u,
            segments_v,
        } => capsule(*radius, *cylinder_height, *segments_u, *segments_v, ledger),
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
            make_torus_with_budget(
                *major_radius,
                *minor_radius,
                *major_segments,
                *minor_segments,
                ledger.budget(),
            )
        }
        NodeDef::Sweep {
            profile,
            path,
            scale_end,
            profile_scale_curve,
        } => PolyMesh::make_sweep_with_control(
            profile,
            path,
            *scale_end,
            profile_scale_curve.as_deref(),
            MaterialSlotId(0),
            ledger,
            control,
        ),
        NodeDef::Loft {
            sections,
            closed,
            resample_segments,
        } => PolyMesh::make_loft_with_control(
            sections,
            *closed,
            *resample_segments,
            up_axis,
            MaterialSlotId(0),
            ledger,
            control,
        ),
        NodeDef::SkeletonHull {
            nodes,
            segments,
            cap_style,
        } => make_skeleton_hull(nodes, *segments, *cap_style, ledger, control),
        NodeDef::Extrude {
            profile,
            height,
            top_chamfer,
            bottom_chamfer,
            top_fillet_m,
            bottom_fillet_m,
            fillet_segments,
        } => {
            let steps = fillet_segments.unwrap_or(4);
            if !(2..=32).contains(&steps) {
                return Err(ModelError::new(
                    ModelErrorKind::InvalidRecipe,
                    "fillet_segments must be in 2..=32",
                ));
            }
            if top_fillet_m.is_some() || bottom_fillet_m.is_some() {
                return PolyMesh::extrude_with_fillets(
                    profile,
                    *height,
                    [*bottom_chamfer, *top_chamfer],
                    [*bottom_fillet_m, *top_fillet_m],
                    steps,
                    ledger,
                    control,
                )
                .map(Some);
            }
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
            extrude_profile_with_budget(
                profile,
                *height,
                *top_chamfer,
                *bottom_chamfer,
                ledger.budget(),
            )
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
            revolve_profile_with_budget(points_rz, *segments, ledger.budget())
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

pub(super) fn capsule(
    radius: f64,
    cylinder_height: f64,
    segments_u: u32,
    segments_v: u32,
    ledger: &mut ModelLedger,
) -> Result<PolyMesh, ModelError> {
    let longitude = segments_checked(ledger, segments_u)?;
    let latitude = segments_checked(ledger, segments_v)?;
    let rings = product(latitude, 2)?.saturating_sub(usize::from(cylinder_height == 0.0));
    let vertices = product(longitude, rings)?
        .checked_add(2)
        .ok_or_else(overflow)?;
    reserve(ledger, vertices, triangle_estimate(vertices, 4)?)?;
    make_capsule_with_budget(
        radius,
        cylinder_height,
        segments_u,
        segments_v,
        ledger.budget(),
    )
}

pub(super) fn reserve(
    ledger: &mut ModelLedger,
    vertices: usize,
    triangles: usize,
) -> Result<(), ModelError> {
    ledger.charge_geometry(vertices, triangles)?;
    ledger.charge_buffer(vertices, 40)?;
    ledger.charge_buffer(triangles, 192)
}
