//! Profile extrusion with mapped hole boundaries and checked miter insets.

use crate::budget::{ModelBudget, ModelLedger, overflow, product};
use crate::error::{ModelError, ModelErrorKind};
use crate::mesh::PolyMesh;
use crate::profile::{Profile2D, ProfileTriangulation};

use super::{
    BEVEL_MARGIN, MeshBuilder, cap_basis, invalid_bevel, invalid_primitive, positive_finite,
};

type Point = [f64; 2];

/// Extrudes an XZ profile between `-height / 2` and `height / 2` on the Y axis.
///
/// The sketch coordinates are preserved. A chamfer spends the specified
/// distance both vertically and on the profile's inward miter offset. Profiles
/// with holes can be extruded but do not support cap chamfers.
pub fn extrude_profile(
    profile: &Profile2D,
    height: f64,
    top_chamfer: Option<f64>,
    bottom_chamfer: Option<f64>,
) -> Result<PolyMesh, ModelError> {
    extrude_profile_with_budget(
        profile,
        height,
        top_chamfer,
        bottom_chamfer,
        &ModelBudget::default(),
    )
}

pub(crate) fn extrude_profile_with_budget(
    profile: &Profile2D,
    height: f64,
    top_chamfer: Option<f64>,
    bottom_chamfer: Option<f64>,
    budget: &ModelBudget,
) -> Result<PolyMesh, ModelError> {
    if !positive_finite(height) {
        return Err(invalid_primitive(
            "extrusion height must be finite and positive",
        ));
    }
    profile.validate(budget)?;
    let top = top_chamfer.unwrap_or(0.0);
    let bottom = bottom_chamfer.unwrap_or(0.0);
    if top_chamfer.or(bottom_chamfer).is_some() {
        if !top_chamfer
            .into_iter()
            .chain(bottom_chamfer)
            .all(positive_finite)
            || top + bottom >= height - BEVEL_MARGIN
        {
            return Err(invalid_bevel(
                "cap chamfers must be positive and sum to less than height minus 1e-6",
            ));
        }
        if !profile.holes.is_empty() {
            return Err(invalid_bevel("cap chamfers require a hole-free profile"));
        }
    }

    let beveled = usize::from(top_chamfer.is_some()) + usize::from(bottom_chamfer.is_some());
    let triangulated = if profile.holes.is_empty() {
        None
    } else {
        Some(profile.triangulate()?)
    };
    let source = triangulated
        .as_ref()
        .map_or(profile.outer.as_slice(), |tri| &tri.positions);
    let count = source.len();
    let cap_triangles = triangulated
        .as_ref()
        .map_or(count - 2, |tri| tri.triangles.len());
    let wall_faces = product(count, beveled + 1)?;
    let triangles = product(cap_triangles, 2)?
        .checked_add(product(wall_faces, 2)?)
        .ok_or_else(overflow)?;
    let vertices = product(count, beveled + 2)?;
    ModelLedger::new(budget).charge_geometry(vertices, triangles)?;

    let low = -height / 2.0;
    let high = height / 2.0;
    let bottom_inset = bottom_chamfer
        .map(|distance| inset(source, "bottom_chamfer", distance, budget))
        .transpose()?;
    let top_inset = top_chamfer
        .map(|distance| inset(source, "top_chamfer", distance, budget))
        .transpose()?;
    if (bottom_inset.is_some() && low + bottom <= low)
        || (top_inset.is_some() && high - top >= high)
    {
        return Err(invalid_bevel(
            "cap chamfer height is not distinguishable from the cap",
        ));
    }
    let cap_faces = if triangulated.is_some() {
        cap_triangles
    } else {
        1
    };
    let mut mesh = MeshBuilder::new(vertices, wall_faces + 2 * cap_faces);
    if let Some(points) = &bottom_inset {
        push_layer(&mut mesh, points, low);
    }
    push_layer(&mut mesh, source, low + bottom);
    push_layer(&mut mesh, source, high - top);
    if let Some(points) = &top_inset {
        push_layer(&mut mesh, points, high);
    }

    add_cap(&mut mesh, triangulated.as_ref(), 0, count, low, false)?;
    add_cap(
        &mut mesh,
        triangulated.as_ref(),
        vertices - count,
        count,
        high,
        true,
    )?;
    for layer in 0..beveled + 1 {
        let start = layer * count;
        let is_bevel =
            (layer == 0 && bottom_inset.is_some()) || (layer == beveled && top_inset.is_some());
        let tag = if is_bevel { "chamfer" } else { "side" };
        let mut offset = 0;
        for ring in std::iter::once(&profile.outer).chain(&profile.holes) {
            for index in 0..ring.len() {
                let a = start + offset + index;
                let b = start + offset + (index + 1) % ring.len();
                mesh.planar(&[a, a + count, b + count, b], tag)?;
            }
            offset += ring.len();
        }
    }
    mesh.finish()
}

fn push_layer(mesh: &mut MeshBuilder, points: &[Point], height: f64) {
    mesh.positions
        .extend(points.iter().map(|&[x, z]| [x, height, z]));
}

fn add_cap(
    mesh: &mut MeshBuilder,
    triangulated: Option<&ProfileTriangulation>,
    offset: usize,
    count: usize,
    height: f64,
    top: bool,
) -> Result<(), ModelError> {
    let basis = cap_basis(height, top);
    let tag = if top { "cap_top" } else { "cap_bottom" };
    if let Some(triangulation) = triangulated {
        for &triangle in &triangulation.triangles {
            let [a, b, c] = triangle.map(|index| offset + index);
            mesh.projected(if top { [a, c, b] } else { [a, b, c] }, basis, tag)?;
        }
    } else if top {
        mesh.projected((offset..offset + count).rev(), basis, tag)?;
    } else {
        mesh.projected(offset..offset + count, basis, tag)?;
    }
    Ok(())
}

fn inset(
    source: &[Point],
    chamfer: &str,
    distance: f64,
    budget: &ModelBudget,
) -> Result<Vec<Point>, ModelError> {
    let collapse = || {
        ModelError::new(
            ModelErrorKind::InvalidBevel,
            format!(
                "{chamfer} inset of {distance} m is too large for the profile's local wall thickness \
                 or minimum radius. Use a smaller chamfer."
            ),
        )
    };
    let count = source.len();
    let edges: Vec<_> = (0..count)
        .map(|i| {
            let edge = sub(source[(i + 1) % count], source[i]);
            let length = edge[0].hypot(edge[1]);
            let [u, v] = edge.map(|coordinate| coordinate / length);
            ([u, v], [-v, u], length)
        })
        .collect();
    let mut points = Vec::with_capacity(count);
    for (index, &point) in source.iter().enumerate() {
        let normal_a = edges[(index + count - 1) % count].1;
        let normal_b = edges[index].1;
        let denominator = 1.0 + dot(normal_a, normal_b);
        if denominator <= 0.0 {
            return Err(invalid_bevel(
                "cap inset cannot miter an opposing pair of edges",
            ));
        }
        let du = (normal_a[0] + normal_b[0]) / denominator * distance;
        let dv = (normal_a[1] + normal_b[1]) / denominator * distance;
        points.push([point[0] + du, point[1] + dv]);
    }

    let inset = Profile2D {
        outer: points,
        holes: Vec::new(),
    };
    inset.validate(budget).map_err(|error| match error.kind {
        ModelErrorKind::InvalidProfile => {
            if inset.outer.iter().flatten().all(|point| point.is_finite()) {
                collapse()
            } else {
                invalid_bevel(&error.message)
            }
        }
        _ => error,
    })?;
    for (index, &(direction, normal, length)) in edges.iter().enumerate() {
        let next = (index + 1) % count;
        let projected_length = dot(sub(inset.outer[next], inset.outer[index]), direction);
        if projected_length <= length * BEVEL_MARGIN {
            return Err(collapse());
        }
        if inset.outer[index] == source[index] {
            return Err(invalid_bevel("cap inset collapses or reverses an edge"));
        }
        for (vertex, (&source_point, &inset_point)) in source.iter().zip(&inset.outer).enumerate() {
            if vertex == index || vertex == next {
                continue;
            }
            if swept_collision(
                sub(source_point, source[index]),
                sub(inset_point, inset.outer[index]),
                direction,
                normal,
                length,
                projected_length,
            ) {
                return Err(collapse());
            }
        }
    }
    Ok(inset.outer)
}

/// Detects vertex contact with an edge whose direction stays constant while
/// both endpoints and the vertex move linearly.
fn swept_collision(
    start: Point,
    end: Point,
    direction: Point,
    normal: Point,
    length: f64,
    end_length: f64,
) -> bool {
    let start_distance = dot(start, normal);
    let end_distance = dot(end, normal);
    let start_projection = dot(start, direction);
    let end_projection = dot(end, direction);

    if start_distance == 0.0 && end_distance == 0.0 {
        if start_projection < 0.0 {
            return end_projection >= 0.0;
        }
        if start_projection > length {
            return end_projection <= end_length;
        }
        return true;
    }
    if start_distance.is_sign_positive() == end_distance.is_sign_positive()
        && start_distance != 0.0
        && end_distance != 0.0
    {
        return false;
    }
    let crossing = start_distance / (start_distance - end_distance);
    let projected = start_projection * (1.0 - crossing) + end_projection * crossing;
    let edge_length = length * (1.0 - crossing) + end_length * crossing;
    projected >= 0.0 && projected <= edge_length
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
