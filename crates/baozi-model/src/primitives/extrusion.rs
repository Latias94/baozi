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
/// A chamfer spends the specified distance vertically and on the inward miter
/// offset of the filled region. This shrinks the outer rim and widens the holes.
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
    if top_chamfer.or(bottom_chamfer).is_some()
        && (!top_chamfer
            .into_iter()
            .chain(bottom_chamfer)
            .all(positive_finite)
            || top + bottom >= height - BEVEL_MARGIN)
    {
        return Err(invalid_bevel(
            "cap chamfers must be positive and sum to less than height minus 1e-6",
        ));
    }

    let beveled = usize::from(top_chamfer.is_some()) + usize::from(bottom_chamfer.is_some());
    let count = profile.point_count()?;
    let holed = !profile.holes.is_empty();
    let cap_triangles = (count - 2)
        .checked_add(product(profile.holes.len(), 2)?)
        .ok_or_else(overflow)?;
    let wall_faces = product(count, beveled + 1)?;
    let triangles = product(cap_triangles, 2)?
        .checked_add(product(wall_faces, 2)?)
        .ok_or_else(overflow)?;
    let vertices = product(count, beveled + 2)?;
    ModelLedger::new(budget).charge_geometry(vertices, triangles)?;

    let low = -height / 2.0;
    let high = height / 2.0;
    if (bottom_chamfer.is_some() && low + bottom <= low)
        || (top_chamfer.is_some() && high - top >= high)
    {
        return Err(invalid_bevel(
            "cap chamfer height is not distinguishable from the cap",
        ));
    }
    let bottom_inset = bottom_chamfer
        .map(|distance| inset_profile(profile, "bottom_chamfer", distance, budget))
        .transpose()?;
    let top_inset = top_chamfer
        .map(|distance| inset_profile(profile, "top_chamfer", distance, budget))
        .transpose()?;
    let cap_faces = if holed { cap_triangles } else { 1 };
    let mut mesh = MeshBuilder::new(vertices, wall_faces + 2 * cap_faces);
    if let Some(inset) = &bottom_inset {
        push_layer(&mut mesh, inset, low);
    }
    push_layer(&mut mesh, profile, low + bottom);
    push_layer(&mut mesh, profile, high - top);
    if let Some(inset) = &top_inset {
        push_layer(&mut mesh, inset, high);
    }

    let original_cap = (holed && beveled < 2)
        .then(|| profile.triangulate())
        .transpose()?;
    for (inset, chamfer, distance, offset, height, top) in [
        (
            bottom_inset.as_ref(),
            "bottom_chamfer",
            bottom,
            0,
            low,
            false,
        ),
        (
            top_inset.as_ref(),
            "top_chamfer",
            top,
            vertices - count,
            high,
            true,
        ),
    ] {
        let inset_cap = inset
            .filter(|_| holed)
            .map(|cap| {
                cap.triangulate()
                    .map_err(|error| cap_error(error, chamfer, distance, holed))
            })
            .transpose()?;
        add_cap(
            &mut mesh,
            inset_cap.as_ref().or(original_cap.as_ref()),
            offset,
            count,
            height,
            top,
        )?;
    }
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

fn push_layer(mesh: &mut MeshBuilder, profile: &Profile2D, height: f64) {
    for ring in std::iter::once(&profile.outer).chain(&profile.holes) {
        mesh.positions
            .extend(ring.iter().map(|&[x, z]| [x, height, z]));
    }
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

fn inset_profile(
    profile: &Profile2D,
    chamfer: &str,
    distance: f64,
    budget: &ModelBudget,
) -> Result<Profile2D, ModelError> {
    let holed = !profile.holes.is_empty();
    let collapse = || cap_collapse(chamfer, distance, holed);
    let inset = Profile2D {
        outer: inset_ring(&profile.outer, distance, collapse)?,
        holes: profile
            .holes
            .iter()
            .map(|ring| inset_ring(ring, distance, collapse))
            .collect::<Result<_, _>>()?,
    };
    inset
        .validate(budget)
        .map_err(|error| cap_error(error, chamfer, distance, holed))?;
    Ok(inset)
}

fn cap_error(error: ModelError, chamfer: &str, distance: f64, holed: bool) -> ModelError {
    if error.kind == ModelErrorKind::InvalidProfile {
        cap_collapse(chamfer, distance, holed)
    } else {
        error
    }
}

fn cap_collapse(chamfer: &str, distance: f64, holed: bool) -> ModelError {
    if holed {
        invalid_bevel(&format!(
            "{chamfer} inset of {distance} m exceeds the available wall/web thickness around the profile holes or the minimum radius. Use a smaller chamfer."
        ))
    } else {
        invalid_bevel(&format!(
            "{chamfer} inset of {distance} m is too large for the profile's local wall thickness or minimum radius. Use a smaller chamfer."
        ))
    }
}

fn inset_ring(
    source: &[Point],
    distance: f64,
    collapse: impl Fn() -> ModelError,
) -> Result<Vec<Point>, ModelError> {
    let count = source.len();
    let edges: Vec<_> = (0..count)
        .map(|i| {
            let edge = sub(source[(i + 1) % count], source[i]);
            let length = edge[0].hypot(edge[1]);
            let [u, v] = edge.map(|coordinate| coordinate / length);
            // Both the CCW outer boundary and CW holes have material on their left.
            ([u, v], [-v, u], length)
        })
        .collect();
    let mut points = Vec::with_capacity(count);
    for (index, &point) in source.iter().enumerate() {
        let normal_a = edges[(index + count - 1) % count].1;
        let normal_b = edges[index].1;
        let denominator = 1.0 + dot(normal_a, normal_b);
        if denominator <= 0.0 {
            return Err(collapse());
        }
        let du = (normal_a[0] + normal_b[0]) / denominator * distance;
        let dv = (normal_a[1] + normal_b[1]) / denominator * distance;
        points.push([point[0] + du, point[1] + dv]);
    }

    for (index, &(direction, normal, length)) in edges.iter().enumerate() {
        let next = (index + 1) % count;
        let projected_length = dot(sub(points[next], points[index]), direction);
        if !projected_length.is_finite() || projected_length <= length * BEVEL_MARGIN {
            return Err(collapse());
        }
        if points[index] == source[index] {
            return Err(invalid_bevel("cap inset collapses or reverses an edge"));
        }
        for (vertex, (&source_point, &inset_point)) in source.iter().zip(&points).enumerate() {
            if vertex == index || vertex == next {
                continue;
            }
            if swept_collision(
                sub(source_point, source[index]),
                sub(inset_point, points[index]),
                direction,
                normal,
                length,
                projected_length,
            ) {
                return Err(collapse());
            }
        }
    }
    Ok(points)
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
