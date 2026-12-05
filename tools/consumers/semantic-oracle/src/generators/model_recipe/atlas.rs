use std::collections::BTreeMap;

use baozi_core::{AttributeDomain, MaterialId, Primitive, Scene, TexcoordValues, TopologyKind};

pub(super) const RESOLUTION: u32 = 1024;
pub(super) const PADDING: u32 = 3;
const UV_TOLERANCE: f64 = 5e-7;

type Point = [f64; 2];
type Triangle = [Point; 3];

pub(super) fn verify_packing(before: &Scene, after: &Scene) {
    let mut without_packed = after.clone();
    let mut atlases: BTreeMap<MaterialId, Vec<Bounds>> = BTreeMap::new();
    let mut witnesses = EdgeWitnesses::default();
    for (old_mesh, new_mesh) in before.meshes.iter().zip(&mut without_packed.meshes) {
        for (old, new) in old_mesh.primitives.iter().zip(&mut new_mesh.primitives) {
            assert_eq!(old.texcoords.len(), 1);
            assert_eq!(new.texcoords.len(), 2);
            let charts = atlases
                .entry(old.material.expect("chart material"))
                .or_default();
            verify_draw(old, new, &mut witnesses, charts);
            new.texcoords.pop();
        }
    }
    assert_eq!(&without_packed, before, "packing may only append UV1");
    assert!(witnesses.joined > 0, "fixture needs continuous chart edges");
    assert!(witnesses.split > 0, "fixture needs actual UV seams");
    let border = f64::from(PADDING) / f64::from(RESOLUTION);
    assert!(atlases.values().any(|charts| charts.len() > 1));
    for (material, charts) in atlases {
        for (index, chart) in charts.iter().enumerate() {
            assert!(
                chart.inset(border),
                "material {material} chart {index}: {chart:?}"
            );
            for other in &charts[index + 1..] {
                assert!(
                    chart.separated(*other, 2.0 * border),
                    "material {material} packed islands overlap or lose padding: {chart:?}, {other:?}"
                );
            }
        }
    }
}

#[derive(Default)]
struct EdgeWitnesses {
    joined: usize,
    split: usize,
}

#[derive(Clone, Copy)]
struct EdgeUse {
    face: usize,
    corners: [usize; 2],
}

fn verify_draw(
    source: &Primitive,
    packed: &Primitive,
    witnesses: &mut EdgeWitnesses,
    atlas: &mut Vec<Bounds>,
) {
    assert_eq!(source.topology, TopologyKind::Triangles);
    assert!(source.indices.is_some(), "expected indexed compiler output");
    let triangles: Vec<_> = (0..source.face_count())
        .map(|face| source.triangle_corners(face).expect("recipe triangle"))
        .collect();
    let authored = uv_corners(source, 0);
    let packed = uv_corners(packed, 1);
    let reversed = changed_uv_orientation(triangles.iter().copied(), &authored, &packed);
    assert_eq!(reversed, None, "UV1 collapsed or flipped a source triangle");
    let mut edges = BTreeMap::<[usize; 2], Vec<EdgeUse>>::new();
    for (face, corners) in triangles.iter().enumerate() {
        for offset in 0..3 {
            let mut pair = [corners[offset], corners[(offset + 1) % 3]];
            let mut vertices = pair.map(|corner| source.vertex_index(corner));
            if vertices[0] > vertices[1] {
                pair.swap(0, 1);
                vertices.swap(0, 1);
            }
            edges.entry(vertices).or_default().push(EdgeUse {
                face,
                corners: pair,
            });
        }
    }

    let mut neighbours = vec![Vec::new(); triangles.len()];
    let mut seams = Vec::new();
    for incident in edges.values() {
        if let [first, second] = incident.as_slice() {
            let first_source = first.corners.map(|corner| authored[corner]);
            let second_source = second.corners.map(|corner| authored[corner]);
            if first_source == second_source {
                assert_eq!(
                    first.corners.map(|corner| packed[corner]),
                    second.corners.map(|corner| packed[corner]),
                    "packing introduced a seam in a continuous source chart"
                );
                neighbours[first.face].push(second.face);
                neighbours[second.face].push(first.face);
                witnesses.joined += 1;
            } else {
                seams.push((first.face, second.face));
            }
        }
    }
    let mut chart_for_face = vec![None; triangles.len()];
    for start in 0..triangles.len() {
        if chart_for_face[start].is_some() {
            continue;
        }
        let chart_id = atlas.len();
        let mut stack = vec![start];
        let mut chart = Vec::new();
        chart_for_face[start] = Some(chart_id);
        while let Some(face) = stack.pop() {
            chart.push(triangles[face].map(|corner| packed[corner]));
            for &next in &neighbours[face] {
                if chart_for_face[next].is_none() {
                    chart_for_face[next] = Some(chart_id);
                    stack.push(next);
                }
            }
        }
        atlas.push(verify_chart(&chart));
    }
    witnesses.split += seams
        .into_iter()
        .filter(|&(left, right)| chart_for_face[left] != chart_for_face[right])
        .count();
}

/// Finds the first triangle whose packed UVs lose the area or orientation of UV0.
pub fn collapsed_or_flipped_uv_triangle(
    source: &Primitive,
    packed: &Primitive,
    set: usize,
) -> Option<usize> {
    assert_eq!(source.topology, TopologyKind::Triangles);
    assert_eq!(source.topology, packed.topology);
    assert_eq!(source.indices, packed.indices);
    assert_eq!(source.corner_count(), packed.corner_count());
    changed_uv_orientation(
        (0..source.face_count())
            .map(|face| source.triangle_corners(face).expect("recipe triangle")),
        &uv_corners(source, 0),
        &uv_corners(packed, set),
    )
}

fn changed_uv_orientation(
    mut triangles: impl Iterator<Item = [usize; 3]>,
    authored: &[Point],
    packed: &[Point],
) -> Option<usize> {
    triangles.position(|corners| {
        orient(corners.map(|corner| authored[corner]))
            * orient(corners.map(|corner| packed[corner]))
            <= 0.0
    })
}

fn uv_corners(draw: &Primitive, set: usize) -> Vec<Point> {
    let channel = &draw.texcoords[set];
    let TexcoordValues::Vec2(values) = &channel.values else {
        panic!("recipe needs two-component UVs");
    };
    (0..draw.corner_count())
        .map(|corner| {
            let row = match channel.domain {
                AttributeDomain::Vertex => draw.vertex_index(corner),
                AttributeDomain::Corner => corner,
                _ => panic!("recipe UVs must resolve per corner"),
            };
            values[row].map(f64::from)
        })
        .collect()
}

fn verify_chart(triangles: &[Triangle]) -> Bounds {
    for (index, &first) in triangles.iter().enumerate() {
        for &second in &triangles[index + 1..] {
            assert!(
                has_separating_edge(first, second) || has_separating_edge(second, first),
                "packed UV triangles overlap inside one chart: {first:?}, {second:?}"
            );
        }
    }
    Bounds::from_points(triangles.iter().flatten().copied())
}

fn orient([start, end, point]: Triangle) -> f64 {
    (end[0] - start[0]) * (point[1] - start[1]) - (end[1] - start[1]) * (point[0] - start[0])
}

fn has_separating_edge(triangle: Triangle, other: Triangle) -> bool {
    let side = orient(triangle).signum();
    (0..3).any(|edge| {
        let start = triangle[edge];
        let end = triangle[(edge + 1) % 3];
        let length = (end[0] - start[0]).hypot(end[1] - start[1]);
        other
            .into_iter()
            .all(|point| orient([start, end, point]) * side <= UV_TOLERANCE * length)
    })
}

#[derive(Clone, Copy, Debug)]
struct Bounds {
    min: Point,
    max: Point,
}

impl Bounds {
    fn from_points(points: impl Iterator<Item = Point>) -> Self {
        let mut bounds = Self {
            min: [f64::INFINITY; 2],
            max: [f64::NEG_INFINITY; 2],
        };
        for point in points {
            for (axis, value) in point.into_iter().enumerate() {
                assert!((0.0..=1.0).contains(&value), "UV1 outside atlas: {point:?}");
                bounds.min[axis] = bounds.min[axis].min(value);
                bounds.max[axis] = bounds.max[axis].max(value);
            }
        }
        bounds
    }

    fn inset(self, border: f64) -> bool {
        self.min.into_iter().zip(self.max).all(|(min, max)| {
            min - UV_TOLERANCE >= 0.0
                && max + UV_TOLERANCE <= 1.0
                && min + UV_TOLERANCE >= border
                && max - UV_TOLERANCE <= 1.0 - border
        })
    }

    fn separated(self, other: Self, separation: f64) -> bool {
        (0..2).any(|axis| {
            let gap = (other.min[axis] - self.max[axis]).max(self.min[axis] - other.max[axis]);
            gap + UV_TOLERANCE >= separation
        })
    }
}
