//! Profile extrusion with mapped hole boundaries and checked miter insets.

use std::f64::consts::FRAC_PI_2;

use crate::budget::{ModelBudget, ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::mesh::PolyMesh;
use crate::profile::{OffsetJoin, Profile2D, ProfileSet2D, ProfileTriangulation};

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

impl PolyMesh {
    pub(crate) fn extrude_with_fillets(
        profile: &Profile2D,
        height: f64,
        chamfers: [Option<f64>; 2],
        fillets: [Option<f64>; 2],
        steps: u32,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        for (end, chamfer, fillet) in [
            ("bottom", chamfers[0], fillets[0]),
            ("top", chamfers[1], fillets[1]),
        ] {
            if chamfer.is_some() && fillet.is_some() {
                return Err(invalid_primitive(&format!(
                    "{end}_chamfer and {end}_fillet_m are mutually exclusive"
                )));
            }
        }
        let [bottom, top] = std::array::from_fn(|i| fillets[i].or(chamfers[i]).unwrap_or(0.0));
        if !positive_finite(height)
            || !fillets
                .into_iter()
                .chain(chamfers)
                .flatten()
                .all(positive_finite)
            || bottom + top >= height
        {
            return Err(invalid_primitive(
                "cap fillet and chamfer distances must be finite and positive and sum to less than the extrusion height",
            ));
        }
        ledger.check_segments(steps)?;
        let count = profile.point_count()?;
        ledger.charge_work(product(count, count)?)?;
        profile.validate_with_control(ledger.budget(), control)?;
        let ends = [-height / 2.0, height / 2.0];
        let middle = [ends[0] + bottom, ends[1] - top];
        if middle[0] >= middle[1] {
            return Err(invalid_primitive(
                "fillet leaves no representable straight wall",
            ));
        }
        let mut mesh = MeshBuilder::new(0, 0);
        for y in middle {
            charge_layer(ledger, count)?;
            push_layer(&mut mesh, profile, y);
        }
        ledger.charge_geometry(0, product(count, 2)?)?;
        ledger.charge_buffer(count, 384)?;
        let mut offset = 0;
        for ring in std::iter::once(&profile.outer).chain(&profile.holes) {
            for index in 0..ring.len() {
                control.check()?;
                let a = offset + index;
                let b = offset + (index + 1) % ring.len();
                mesh.planar(&[a, a + count, b + count, b], "side")?;
                mesh.faces.last_mut().unwrap().meta.smoothing_group = 1;
            }
            offset += ring.len();
        }
        let grid = FilletGrid::new(profile, count, ledger)?;
        for end in 0..2 {
            let top = end == 1;
            let mut layer = end * count;
            let mut cap = std::borrow::Cow::Borrowed(profile);
            if let Some(radius) = fillets[end] {
                let mut previous_y = middle[end];
                for step in 1..=steps {
                    control.check()?;
                    let (sin, cos) = (FRAC_PI_2 * f64::from(step) / f64::from(steps)).sin_cos();
                    let (inset, y) = if step == steps {
                        (radius, ends[end])
                    } else {
                        (
                            radius * (1.0 - cos),
                            middle[end] + radius.copysign(ends[end]) * sin,
                        )
                    };
                    if (top && y <= previous_y) || (!top && y >= previous_y) {
                        return Err(fillet_collapse());
                    }
                    let next = grid.inset(&cap, inset, ledger)?;
                    layer = add_transition(
                        &mut mesh,
                        layer,
                        &cap,
                        &next,
                        y,
                        top,
                        "bevel_face",
                        ledger,
                        control,
                    )?;
                    cap = std::borrow::Cow::Owned(next);
                    previous_y = y;
                }
            } else if let Some(distance) = chamfers[end] {
                control.check()?;
                if middle[end] == ends[end] {
                    return Err(invalid_bevel(
                        "cap chamfer height is not distinguishable from the cap",
                    ));
                }
                let name = if top { "top_chamfer" } else { "bottom_chamfer" };
                let next = inset_profile(profile, name, distance, ledger.budget())?;
                layer = add_transition(
                    &mut mesh, layer, &cap, &next, ends[end], top, "chamfer", ledger, control,
                )?;
                cap = std::borrow::Cow::Owned(next);
            }
            let count = cap.point_count()?;
            charge_triangulation(ledger, count, cap.holes.len())?;
            let triangulation = (!cap.holes.is_empty())
                .then(|| cap.triangulate_with_control(control))
                .transpose()?;
            add_cap(
                &mut mesh,
                triangulation.as_ref(),
                layer,
                count,
                ends[end],
                top,
            )?;
        }
        mesh.finish()
    }
}

struct FilletGrid {
    profile: ProfileSet2D,
    anchor: Point,
    scale: f64,
}

impl FilletGrid {
    fn new(
        profile: &Profile2D,
        count: usize,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        let anchor = profile.outer[0];
        let extent = profile.outer.iter().fold(0.0_f64, |max, &point| {
            let [x, z] = sub(point, anchor);
            max.max(x.abs()).max(z.abs())
        });
        // Use the integer grid at profile scale so sub-micron arc steps remain distinct.
        let scale = 100_000.0 / extent;
        if !positive_finite(scale) {
            return Err(fillet_collapse());
        }
        ledger.charge_buffer(count, size_of::<Point>())?;
        ledger.charge_buffer(profile.holes.len(), size_of::<Vec<Point>>())?;
        let ring = |points: &[Point]| {
            points
                .iter()
                .map(|&point| sub(point, anchor).map(|v| v * scale))
                .collect()
        };
        Ok(Self {
            profile: Profile2D {
                outer: ring(&profile.outer),
                holes: profile.holes.iter().map(|hole| ring(hole)).collect(),
            }
            .into(),
            anchor,
            scale,
        })
    }

    fn inset(
        &self,
        previous: &Profile2D,
        distance: f64,
        ledger: &mut ModelLedger,
    ) -> Result<Profile2D, ModelError> {
        let mut inset = self
            .profile
            .offset_2d(-distance * self.scale, OffsetJoin::Miter, ledger)
            .and_then(ProfileSet2D::into_profile)
            .map_err(fillet_error)?;
        if inset.holes.len() != previous.holes.len() {
            return Err(fillet_collapse());
        }
        for point in std::iter::once(&mut inset.outer)
            .chain(&mut inset.holes)
            .flatten()
        {
            for (value, anchor) in point.iter_mut().zip(self.anchor) {
                *value = *value / self.scale + anchor;
            }
        }
        ledger.charge_work(product(previous.holes.len(), inset.point_count()?)?)?;
        // Clipper may reorder holes. Each prior hole must nest in one distinct new hole.
        for (i, hole) in previous.holes.iter().enumerate() {
            let j = (i..inset.holes.len())
                .find(|&j| contains(&inset.holes[j], hole[0]))
                .ok_or_else(fillet_collapse)?;
            inset.holes.swap(i, j);
        }
        Ok(inset)
    }
}

fn contains(ring: &[Point], [x, z]: Point) -> bool {
    let mut inside = false;
    for (&[ax, az], &[bx, bz]) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        if (az > z) != (bz > z) && x < ax + (bx - ax) * ((z - az) / (bz - az)) {
            inside = !inside;
        }
    }
    inside
}

#[allow(
    clippy::too_many_arguments,
    reason = "joins two placed profiles into one surface band"
)]
fn add_transition(
    mesh: &mut MeshBuilder,
    from_offset: usize,
    from: &Profile2D,
    to: &Profile2D,
    y: f64,
    top: bool,
    tag: &str,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<usize, ModelError> {
    let to_offset = mesh.positions.len();
    charge_layer(ledger, to.point_count()?)?;
    push_layer(mesh, to, y);
    let from_rings = std::iter::once(&from.outer).chain(&from.holes);
    let to_rings = std::iter::once(&to.outer).chain(&to.holes);
    let mut offsets = [from_offset, to_offset];
    for (i, (a, b)) in from_rings.zip(to_rings).enumerate() {
        control.check()?;
        let count = a.len().checked_add(b.len()).ok_or_else(overflow)?;
        charge_triangulation(ledger, count, 1)?;
        let (band, index, reversed) = if i == 0 {
            (
                Profile2D {
                    outer: a.clone(),
                    holes: vec![b.iter().rev().copied().collect()],
                },
                offsets,
                [false, true],
            )
        } else {
            (
                Profile2D {
                    outer: b.iter().rev().copied().collect(),
                    holes: vec![a.clone()],
                },
                [offsets[1], offsets[0]],
                [true, false],
            )
        };
        // Triangulate the annular footprint instead of requiring the same corner
        // count or order at both offsets. The original ring edges stay welded.
        let split = band.outer.len();
        let lengths = [split, count - split];
        let vertex = |v: usize| {
            let (ring, v) = if v < split { (0, v) } else { (1, v - split) };
            index[ring]
                + if reversed[ring] {
                    lengths[ring] - 1 - v
                } else {
                    v
                }
        };
        for triangle in band
            .triangulate_with_control(control)
            .map_err(fillet_error)?
            .triangles
        {
            control.check()?;
            let [a, b, c] = triangle.map(vertex);
            mesh.planar(&if top { [a, c, b] } else { [a, b, c] }, tag)?;
            if tag == "bevel_face" {
                mesh.faces.last_mut().unwrap().meta.smoothing_group = 1;
            }
        }
        offsets[0] += a.len();
        offsets[1] += b.len();
    }
    Ok(to_offset)
}

fn charge_layer(ledger: &mut ModelLedger, vertices: usize) -> Result<(), ModelError> {
    ledger.charge_geometry(vertices, 0)?;
    ledger.charge_work(vertices)?;
    ledger.charge_buffer(vertices, 48)
}

fn charge_triangulation(
    ledger: &mut ModelLedger,
    points: usize,
    holes: usize,
) -> Result<(), ModelError> {
    let triangles = (points - 2)
        .checked_add(product(holes, 2)?)
        .ok_or_else(overflow)?;
    ledger.charge_work(product(points, points)?)?;
    ledger.charge_geometry(0, triangles)?;
    ledger.charge_buffer(triangles, 384)
}

fn fillet_error(error: ModelError) -> ModelError {
    if error.kind == ModelErrorKind::InvalidProfile {
        fillet_collapse()
    } else {
        error
    }
}

fn fillet_collapse() -> ModelError {
    invalid_primitive("fillet radius collapses profile feature")
}
