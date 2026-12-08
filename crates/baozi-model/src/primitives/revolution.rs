//! Ring-based analytical surfaces with shared geometric vertices and per-corner UVs.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use crate::budget::{ModelBudget, ModelLedger, overflow, product};
use crate::error::{ModelError, ModelErrorKind};
use crate::mesh::PolyMesh;
use crate::profile::Profile2D;

use super::{MeshBuilder, cap_basis, invalid_primitive, positive_finite};

/// Creates a centered cylinder, frustum, or cone along Y.
///
/// Either end radius may be zero to create a single apex. Side UVs use normalized
/// circumferential and axial coordinates, while caps use metric planar projection.
pub fn make_cylinder(
    radius_bottom: f64,
    radius_top: f64,
    height: f64,
    segments: u32,
) -> Result<PolyMesh, ModelError> {
    make_cylinder_with_budget(
        radius_bottom,
        radius_top,
        height,
        segments,
        &ModelBudget::default(),
    )
}

pub(crate) fn make_cylinder_with_budget(
    radius_bottom: f64,
    radius_top: f64,
    height: f64,
    segments: u32,
    budget: &ModelBudget,
) -> Result<PolyMesh, ModelError> {
    make_cylinder_envelope([radius_bottom, radius_top], height, segments, false, budget)
}

pub(crate) fn make_cylinder_envelope(
    radii: [f64; 2],
    height: f64,
    segments: u32,
    circumscribed: bool,
    budget: &ModelBudget,
) -> Result<PolyMesh, ModelError> {
    let count = segments_count(segments, 3, budget)?;
    let [radius_bottom, radius_top] = if circumscribed {
        let factor = (PI / f64::from(segments)).cos().recip();
        radii.map(|radius| radius * factor)
    } else {
        radii
    };
    if !positive_finite(height)
        || !valid_radius(radius_bottom)
        || !valid_radius(radius_top)
        || (radius_bottom == 0.0 && radius_top == 0.0)
    {
        return Err(invalid_primitive("invalid cylinder radii or height"));
    }
    let mut mesh = MeshBuilder::new(2 * count, count + 2);
    let bottom = Ring::push(&mut mesh, [radius_bottom, -height / 2.0], count);
    let top = Ring::push(&mut mesh, [radius_top, height / 2.0], count);
    smooth_band(&mut mesh, bottom, top, [0.0, 1.0], count)?;
    if !bottom.pole {
        mesh.projected(
            bottom.start..bottom.start + count,
            cap_basis(-height / 2.0, false),
            "cap_bottom",
        )?;
    }
    if !top.pole {
        mesh.projected(
            (top.start..top.start + count).rev(),
            cap_basis(height / 2.0, true),
            "cap_top",
        )?;
    }
    mesh.finish()
}

/// Creates a centered sphere with shared north and south pole vertices.
///
/// `segments_u` counts longitudes and `segments_v` counts latitude intervals.
pub fn make_sphere(radius: f64, segments_u: u32, segments_v: u32) -> Result<PolyMesh, ModelError> {
    make_sphere_with_budget(radius, segments_u, segments_v, &ModelBudget::default())
}

pub(crate) fn make_sphere_with_budget(
    radius: f64,
    segments_u: u32,
    segments_v: u32,
    budget: &ModelBudget,
) -> Result<PolyMesh, ModelError> {
    let count = segments_count(segments_u, 3, budget)?;
    let latitudes = segments_count(segments_v, 2, budget)?;
    if !positive_finite(radius) {
        return Err(invalid_primitive(
            "sphere radius must be finite and positive",
        ));
    }
    let mut points = Vec::with_capacity(latitudes + 1);
    points.push([0.0, -radius]);
    for step in 1..latitudes {
        let angle = PI * step as f64 / latitudes as f64 - FRAC_PI_2;
        points.push([radius * angle.cos(), radius * angle.sin()]);
    }
    points.push([0.0, radius]);
    build_surface(&points, count, false, false, budget)
}

/// Creates a centered Y-axis capsule with spherical ends.
///
/// `segments_v` is the number of latitude intervals per hemisphere. A zero
/// `cylinder_height` joins the hemispheres at one shared equator.
pub fn make_capsule(
    radius: f64,
    cylinder_height: f64,
    segments_u: u32,
    segments_v: u32,
) -> Result<PolyMesh, ModelError> {
    make_capsule_with_budget(
        radius,
        cylinder_height,
        segments_u,
        segments_v,
        &ModelBudget::default(),
    )
}

pub(crate) fn make_capsule_with_budget(
    radius: f64,
    cylinder_height: f64,
    segments_u: u32,
    segments_v: u32,
    budget: &ModelBudget,
) -> Result<PolyMesh, ModelError> {
    let count = segments_count(segments_u, 3, budget)?;
    let latitudes = segments_count(segments_v, 1, budget)?;
    if !positive_finite(radius) || !valid_radius(cylinder_height) {
        return Err(invalid_primitive(
            "invalid capsule radius or straight-section height",
        ));
    }
    let points: Vec<_> = capsule_profile(radius, cylinder_height, latitudes).collect();
    build_surface(&points, count, false, false, budget)
}

pub(crate) fn capsule_profile(
    radius: f64,
    cylinder_height: f64,
    latitudes: usize,
) -> impl Iterator<Item = [f64; 2]> {
    let half = cylinder_height / 2.0;
    std::iter::once([0.0, -half - radius])
        .chain((1..latitudes).map(move |step| {
            let angle = FRAC_PI_2 * (step as f64 / latitudes as f64 - 1.0);
            [radius * angle.cos(), -half + radius * angle.sin()]
        }))
        .chain(std::iter::once([radius, -half]))
        .chain((cylinder_height > 0.0).then_some([radius, half]))
        .chain((1..latitudes).map(move |step| {
            let angle = FRAC_PI_2 * step as f64 / latitudes as f64;
            [radius * angle.cos(), half + radius * angle.sin()]
        }))
        .chain(std::iter::once([0.0, half + radius]))
}

/// Creates a centered Y-axis ring torus with a nonzero central hole.
pub fn make_torus(
    major_radius: f64,
    minor_radius: f64,
    major_segments: u32,
    minor_segments: u32,
) -> Result<PolyMesh, ModelError> {
    make_torus_with_budget(
        major_radius,
        minor_radius,
        major_segments,
        minor_segments,
        &ModelBudget::default(),
    )
}

pub(crate) fn make_torus_with_budget(
    major_radius: f64,
    minor_radius: f64,
    major_segments: u32,
    minor_segments: u32,
    budget: &ModelBudget,
) -> Result<PolyMesh, ModelError> {
    let count = segments_count(major_segments, 3, budget)?;
    let tube_count = segments_count(minor_segments, 3, budget)?;
    if !positive_finite(minor_radius) || !major_radius.is_finite() || major_radius <= minor_radius {
        return Err(invalid_primitive(
            "torus major radius must exceed its positive minor radius",
        ));
    }
    let points: Vec<_> = (0..tube_count)
        .map(|step| {
            let angle = TAU * step as f64 / tube_count as f64;
            [
                major_radius + minor_radius * angle.cos(),
                minor_radius * angle.sin(),
            ]
        })
        .collect();
    build_surface(&points, count, true, false, budget)
}

/// Revolves a closed meridian polygon around Y, preserving the supplied heights.
///
/// The coordinates are `[radius, height]`, with nonnegative radius. The final
/// point implicitly connects back to the first, and an optional repeated first
/// point is accepted. Either winding direction is accepted. Boundary segments
/// on the axis produce no surface, and axis-touching ends use single pole vertices.
pub fn revolve_profile(points_rz: &[[f64; 2]], segments: u32) -> Result<PolyMesh, ModelError> {
    revolve_profile_with_budget(points_rz, segments, &ModelBudget::default())
}

pub(crate) fn revolve_profile_with_budget(
    points_rz: &[[f64; 2]],
    segments: u32,
    budget: &ModelBudget,
) -> Result<PolyMesh, ModelError> {
    let count = segments_count(segments, 3, budget)?;
    let points = if points_rz.len() > 1 && points_rz.first() == points_rz.last() {
        &points_rz[..points_rz.len() - 1]
    } else {
        points_rz
    };
    if points.len() > budget.max_profile_points {
        return Err(ModelError::new(
            ModelErrorKind::BudgetExceeded,
            "revolve profile exceeds the point budget",
        ));
    }
    if points.len() < 3
        || points
            .iter()
            .any(|p| !valid_radius(p[0]) || !p[1].is_finite())
    {
        return Err(ModelError::new(
            ModelErrorKind::InvalidProfile,
            "revolve requires a closed finite meridian with nonnegative radii",
        ));
    }
    let mut profile = Profile2D {
        outer: points.to_vec(),
        holes: Vec::new(),
    };
    let [r0, y0] = points[0];
    let signed_area: f64 = points[1..]
        .windows(2)
        .map(|edge| {
            let [a, b] = [edge[0], edge[1]];
            (a[0] - r0) * (b[1] - y0) - (a[1] - y0) * (b[0] - r0)
        })
        .sum();
    if signed_area < 0.0 {
        profile.outer.reverse();
    }
    profile.validate(budget)?;

    let points = &profile.outer;
    let meridian: Vec<_> = points
        .iter()
        .enumerate()
        .filter_map(|(i, &point)| {
            let previous = points[(i + points.len() - 1) % points.len()];
            let next = points[(i + 1) % points.len()];
            (point[0] != 0.0 || previous[0] != 0.0 || next[0] != 0.0).then_some(point)
        })
        .collect();
    build_surface(&meridian, count, true, true, budget)
}

fn valid_radius(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

fn segments_count(value: u32, minimum: u32, budget: &ModelBudget) -> Result<usize, ModelError> {
    ModelLedger::new(budget).check_segments(value)?;
    if value < minimum {
        return Err(invalid_primitive("too few surface subdivisions"));
    }
    Ok(value as usize)
}

fn build_surface(
    points: &[[f64; 2]],
    count: usize,
    closed: bool,
    planar_caps: bool,
    budget: &ModelBudget,
) -> Result<PolyMesh, ModelError> {
    let bands = points.len() - usize::from(!closed);
    let vertices = points.iter().try_fold(0_usize, |total, point| {
        total
            .checked_add(if point[0] == 0.0 { 1 } else { count })
            .ok_or_else(overflow)
    })?;
    let triangles = product(product(bands, count)?, 2)?;
    ModelLedger::new(budget).charge_geometry(vertices, triangles)?;
    let mut mesh = MeshBuilder::new(vertices, product(bands, count)?);
    let rings: Vec<_> = points
        .iter()
        .map(|&point| Ring::push(&mut mesh, point, count))
        .collect();
    for step in 0..bands {
        let a = rings[step];
        let b = rings[(step + 1) % rings.len()];
        if a.pole && b.pole {
            continue;
        }
        if planar_caps && a.height == b.height {
            let top = a.radius > b.radius;
            let basis = cap_basis(a.height, top);
            let tag = if top { "cap_top" } else { "cap_bottom" };
            for i in 0..count {
                let next = (i + 1) % count;
                match (a.pole, b.pole) {
                    (true, false) => mesh.projected([a.start, b.at(i), b.at(next)], basis, tag)?,
                    (false, true) => mesh.projected([a.at(i), b.start, a.at(next)], basis, tag)?,
                    _ => mesh.projected([a.at(i), b.at(i), b.at(next), a.at(next)], basis, tag)?,
                }
            }
        } else {
            let v = [step, step + 1].map(|i| i as f32 / bands as f32);
            smooth_band(&mut mesh, a, b, v, count)?;
        }
    }
    mesh.finish()
}

#[derive(Clone, Copy)]
struct Ring {
    start: usize,
    pole: bool,
    radius: f64,
    height: f64,
}

impl Ring {
    fn push(mesh: &mut MeshBuilder, [radius, height]: [f64; 2], count: usize) -> Self {
        let start = mesh.positions.len();
        let pole = radius == 0.0;
        if pole {
            mesh.positions.push([0.0, height, 0.0]);
        } else {
            mesh.positions
                .extend((0..count).map(|i| ring_position([radius, height], i, count)));
        }
        Self {
            start,
            pole,
            radius,
            height,
        }
    }

    fn at(self, i: usize) -> usize {
        self.start + if self.pole { 0 } else { i }
    }
}

pub(crate) fn ring_position([radius, height]: [f64; 2], index: usize, count: usize) -> [f64; 3] {
    let angle = TAU * index as f64 / count as f64;
    [radius * angle.cos(), height, radius * angle.sin()]
}

/// Wraps the vertex index around each ring while preserving U=1 on the last face.
fn smooth_band(
    mesh: &mut MeshBuilder,
    a: Ring,
    b: Ring,
    [va, vb]: [f32; 2],
    count: usize,
) -> Result<(), ModelError> {
    for i in 0..count {
        let next = (i + 1) % count;
        let u0 = i as f32 / count as f32;
        let u1 = (i + 1) as f32 / count as f32;
        let middle = (u0 + u1) * 0.5;
        let a0 = (a.at(i), [u0, va]);
        let a1 = (a.at(next), [u1, va]);
        let b0 = (b.at(i), [u0, vb]);
        let b1 = (b.at(next), [u1, vb]);
        match (a.pole, b.pole) {
            (true, false) => mesh.smooth([(a.start, [middle, va]), b0, b1])?,
            (false, true) => mesh.smooth([a0, (b.start, [middle, vb]), a1])?,
            (false, false) => mesh.smooth([a0, b0, b1, a1])?,
            (true, true) => return Err(invalid_primitive("surface band has two axial endpoints")),
        }
    }
    Ok(())
}
