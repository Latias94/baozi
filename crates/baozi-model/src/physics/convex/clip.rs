use std::collections::{BTreeMap, btree_map::Entry};

use super::{Frame, Hull, NONE, TOLERANCE, encloses, sort_factor};
use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, add, canonical_float, cross, dot, length, mul_scalar, normalize, sub};
use crate::mesh::{PolyMesh, VolumeSum};

pub(super) fn outer_mesh(
    hull: &Hull,
    source: &[Vec3D],
    limit: usize,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<PolyMesh>, ModelError> {
    let frame = Frame::new(&hull.vertices, ledger, control)?;
    let mut points = buffer(hull.vertices.len(), ledger)?;
    ledger.charge_work(hull.vertices.len())?;
    for &point in &hull.vertices {
        control.check()?;
        points.push(frame.local(point));
    }
    let (mut planes, seed) = support_planes(&points, &hull.faces, frame, ledger, control)?;
    let Some(mut polytope) = enclosing_box(&points, seed, frame, ledger, control)? else {
        return Ok(None);
    };
    let mut volume = polytope.volume(ledger, control)?;
    loop {
        let mut best = None;
        let mut best_volume = volume * (1.0 - TOLERANCE);
        for (index, &plane) in planes.iter().enumerate() {
            control.check()?;
            let before = ledger.usage().memory_bytes;
            let clipped = polytope.clip(plane, limit, ledger, control)?;
            ledger.release_memory(ledger.usage().memory_bytes - before);
            if let Some(clipped) = clipped {
                let candidate_volume = clipped.volume(ledger, control)?;
                if candidate_volume > 0.0 && candidate_volume < best_volume {
                    if let Some((_, previous)) = best.take() {
                        ledger.release_memory(Polytope::bytes(&previous));
                    }
                    ledger.charge_memory(clipped.bytes())?;
                    best = Some((index, clipped));
                    best_volume = candidate_volume;
                }
            }
        }
        let Some((index, clipped)) = best else { break };
        ledger.release_memory(polytope.bytes());
        polytope = clipped;
        volume = best_volume;
        planes.swap_remove(index);
    }

    // Rebuild the convex boundary from the rounded intersections. Rounded
    // polygon faces can be slightly nonplanar, even when every cut was valid.
    let positions = polytope
        .vertices
        .iter()
        .map(|&point| frame.source(point).map(canonical_float));
    let hull = match Hull::build(positions.clone(), ledger, control) {
        Ok(hull) => hull,
        Err(error) if error.kind == ModelErrorKind::InvalidRecipe => return Ok(None),
        Err(error) => return Err(error),
    };
    if !encloses(&hull.vertices, &hull.faces, positions, ledger, control)?
        || !encloses(
            &hull.vertices,
            &hull.faces,
            source.iter().copied(),
            ledger,
            control,
        )?
    {
        return Ok(None);
    }
    match hull.into_mesh(ledger, control) {
        Ok(mesh) => Ok(Some(mesh)),
        Err(error) if error.kind == ModelErrorKind::InvalidRecipe => Ok(None),
        Err(error) => Err(error),
    }
}

#[derive(Clone, Copy)]
struct SupportPlane {
    normal: Vec3D,
    offset: f64,
}

fn support_planes(
    points: &[Vec3D],
    faces: &[[usize; 3]],
    frame: Frame,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(Vec<SupportPlane>, [Vec3D; 3]), ModelError> {
    let mut directions = BTreeMap::new();
    let mut seed = [[0.0; 3]; 3];
    let mut largest = 0.0;
    for face in faces {
        control.check()?;
        ledger.charge_work(sort_factor(directions.len()))?;
        let triangle @ [a, b, c] = face.map(|i| points[i]);
        let area = cross(sub(b, a), sub(c, a));
        let Some(normal) = normalize(area) else {
            continue;
        };
        let area = length(area);
        if area > largest {
            largest = area;
            seed = triangle;
        }
        // Merge the directions of coplanar facets while retaining a full-precision normal.
        let key = normal.map(|value| (value * 1e7).round() as i32);
        if let Entry::Vacant(entry) = directions.entry(key) {
            ledger.charge_memory(size_of::<[i32; 3]>() + size_of::<Vec3D>() + 32)?;
            entry.insert(normal);
        }
    }
    let mut planes = buffer(directions.len(), ledger)?;
    for normal in directions.into_values() {
        let (_, max) = projection(points, normal, ledger, control)?;
        planes.push(SupportPlane {
            normal,
            offset: max + padding(frame, normal),
        });
    }
    Ok((planes, seed))
}

fn projection(
    points: &[Vec3D],
    axis: Vec3D,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(f64, f64), ModelError> {
    ledger.charge_work(points.len())?;
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    for &point in points {
        control.check()?;
        let value = dot(point, axis);
        min = min.min(value);
        max = max.max(value);
    }
    Ok((min, max))
}

fn padding(frame: Frame, normal: Vec3D) -> f64 {
    let roundoff = frame
        .origin
        .map(|value| (value.abs() * f64::EPSILON) / frame.span);
    8.0 * TOLERANCE + 4.0 * dot(normal.map(f64::abs), roundoff)
}

fn enclosing_box(
    points: &[Vec3D],
    [a, b, c]: [Vec3D; 3],
    frame: Frame,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<Polytope>, ModelError> {
    let Some(normal) = normalize(cross(sub(b, a), sub(c, a))) else {
        return Ok(None);
    };
    let world = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let frames = [sub(b, a), sub(c, b), sub(a, c)]
        .into_iter()
        .filter_map(|edge| {
            let across = normalize(cross(normal, edge))?;
            Some([cross(across, normal), across, normal])
        })
        .chain([world]);
    let mut best = None;
    let mut smallest = f64::INFINITY;
    for axes in frames {
        let mut ranges = [[0.0; 2]; 3];
        for (range, axis) in ranges.iter_mut().zip(axes) {
            let (min, max) = projection(points, axis, ledger, control)?;
            let padding = padding(frame, axis);
            *range = [min - padding, max + padding];
        }
        let volume = ranges.map(|[min, max]| max - min).into_iter().product();
        if volume < smallest && volume > 0.0 {
            smallest = volume;
            best = Some((axes, ranges));
        }
    }
    let Some((axes, ranges)) = best else {
        return Ok(None);
    };
    let mut vertices = buffer(8, ledger)?;
    vertices.extend((0..8).map(|bits| {
        (0..3).fold([0.0; 3], |point, axis| {
            add(
                point,
                mul_scalar(axes[axis], ranges[axis][(bits >> axis) & 1]),
            )
        })
    }));
    let mut faces = buffer(6, ledger)?;
    ledger.charge_buffer(24, size_of::<usize>())?;
    faces.extend(
        [
            [0, 4, 6, 2],
            [1, 3, 7, 5],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 2, 3, 1],
            [4, 5, 7, 6],
        ]
        .map(Vec::from),
    );
    Ok(Some(Polytope { vertices, faces }))
}

struct Polytope {
    vertices: Vec<Vec3D>,
    faces: Vec<Vec<usize>>,
}

impl Polytope {
    fn bytes(&self) -> usize {
        self.vertices.capacity() * size_of::<Vec3D>()
            + self.faces.capacity() * size_of::<Vec<usize>>()
            + self
                .faces
                .iter()
                .map(|face| face.capacity() * size_of::<usize>())
                .sum::<usize>()
    }

    fn volume(&self, ledger: &mut ModelLedger, control: CsgControl<'_>) -> Result<f64, ModelError> {
        let origin = self.vertices[0];
        let mut volume = VolumeSum::default();
        for face in &self.faces {
            ledger.charge_work(face.len())?;
            let a = sub(self.vertices[face[0]], origin);
            for edge in face[1..].windows(2) {
                control.check()?;
                let b = sub(self.vertices[edge[0]], origin);
                let c = sub(self.vertices[edge[1]], origin);
                volume.add(dot(a, cross(b, c)));
            }
        }
        Ok(volume.total / 6.0)
    }

    fn clip(
        &self,
        plane: SupportPlane,
        limit: usize,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Option<Self>, ModelError> {
        let mut distances = buffer(self.vertices.len(), ledger)?;
        ledger.charge_work(self.vertices.len())?;
        for &point in &self.vertices {
            control.check()?;
            distances.push(dot(plane.normal, point) - plane.offset);
        }
        // Give every crossing edge distinct endpoints. Moving the plane outward
        // can avoid an incidental vertex hit without cutting into the source.
        let mut shift = None;
        for candidate in [0.0, 4.0 * TOLERANCE, 16.0 * TOLERANCE] {
            ledger.charge_work(distances.len())?;
            let mut separated = true;
            for &distance in &distances {
                control.check()?;
                if (distance - candidate).abs() <= TOLERANCE {
                    separated = false;
                    break;
                }
            }
            if separated {
                shift = Some(candidate);
                break;
            }
        }
        let Some(shift) = shift else { return Ok(None) };
        ledger.charge_work(distances.len())?;
        let mut outside = 0;
        for distance in &mut distances {
            control.check()?;
            *distance -= shift;
            outside += usize::from(*distance > 0.0);
        }
        if outside == 0 || outside == self.vertices.len() {
            return Ok(None);
        }

        let capacity = self
            .vertices
            .len()
            .checked_add(self.faces.len())
            .ok_or_else(overflow)?
            .min(limit);
        let mut vertices = buffer(capacity, ledger)?;
        let mut retained = buffer(self.vertices.len(), ledger)?;
        ledger.charge_work(self.vertices.len())?;
        for (&distance, &point) in distances.iter().zip(&self.vertices) {
            control.check()?;
            retained.push(if distance < 0.0 {
                let index = vertices.len();
                vertices.push(point);
                index
            } else {
                NONE
            });
        }
        let first_cut = vertices.len();
        let mut faces = buffer(
            self.faces.len().checked_add(1).ok_or_else(overflow)?,
            ledger,
        )?;
        let mut cut_edges = buffer(self.faces.len(), ledger)?;
        let mut intersections = BTreeMap::new();
        for face in &self.faces {
            ledger.charge_work(face.len())?;
            let mut kept = buffer(face.len().checked_add(1).ok_or_else(overflow)?, ledger)?;
            let (mut entry, mut exit) = (NONE, NONE);
            for (&a, &b) in face.iter().zip(face.iter().cycle().skip(1)) {
                control.check()?;
                if retained[a] != NONE {
                    kept.push(retained[a]);
                }
                if (retained[a] == NONE) == (retained[b] == NONE) {
                    continue;
                }
                let id = if retained[a] == NONE {
                    &mut entry
                } else {
                    &mut exit
                };
                if *id != NONE {
                    return Ok(None);
                }
                let (a, b) = (a.min(b), a.max(b));
                ledger.charge_work(sort_factor(intersections.len()))?;
                *id = match intersections.entry((a, b)) {
                    Entry::Occupied(edge) => *edge.get(),
                    Entry::Vacant(edge) => {
                        if vertices.len() == capacity {
                            return Ok(None);
                        }
                        ledger.charge_memory(3 * size_of::<usize>() + 32)?;
                        let t = distances[a] / (distances[a] - distances[b]);
                        let point = add(
                            self.vertices[a],
                            mul_scalar(sub(self.vertices[b], self.vertices[a]), t),
                        );
                        let index = vertices.len();
                        vertices.push(point);
                        *edge.insert(index)
                    }
                };
                kept.push(*id);
            }
            if entry != NONE && exit != NONE {
                // Reverse the new boundary edge of the clipped face.
                cut_edges.push((entry, exit));
            }
            if !kept.is_empty() {
                if kept.len() < 3 {
                    return Ok(None);
                }
                faces.push(kept);
            }
        }
        let count = vertices.len() - first_cut;
        if count < 3 || cut_edges.len() != count {
            return Ok(None);
        }
        let mut next = buffer(count, ledger)?;
        next.resize(count, NONE);
        ledger.charge_work(count)?;
        for (a, b) in cut_edges {
            control.check()?;
            if next[a - first_cut] != NONE {
                return Ok(None);
            }
            next[a - first_cut] = b;
        }
        let mut ring = buffer(count, ledger)?;
        ledger.charge_work(count)?;
        let mut index = first_cut;
        loop {
            control.check()?;
            ring.push(index);
            index = next[index - first_cut];
            if index == first_cut {
                break;
            }
            if index == NONE || ring.len() == count {
                return Ok(None);
            }
        }
        if ring.len() != count {
            return Ok(None);
        }
        faces.push(ring);
        Ok(Some(Self { vertices, faces }))
    }
}

fn buffer<T>(capacity: usize, ledger: &mut ModelLedger) -> Result<Vec<T>, ModelError> {
    ledger.charge_buffer(capacity, size_of::<T>())?;
    Ok(Vec::with_capacity(capacity))
}
