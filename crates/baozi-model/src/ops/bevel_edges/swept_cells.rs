use std::cmp::Ordering::Equal;

use crate::math::Vec3D;
use crate::mesh::PolyMesh;
use crate::socket::Aabb64;

use super::{Kind, Sample, Scene};

pub(super) struct Entry {
    pub(super) kind: Kind,
    pub(super) samples: [Sample; 6],
    pub(super) hull: Parts,
    pub(super) stitched: Parts,
    follows_source_edge: bool,
    pub(super) bounds: Aabb64,
    pub(super) end_bounds: Aabb64,
}

impl Entry {
    pub(super) fn new(kind: Kind, start: [Sample; 3], end: [Sample; 3], scene: &Scene<'_>) -> Self {
        let [a, b, c] = start;
        let [d, e, f] = end;
        let samples = [a, b, c, d, e, f];
        let points = samples.map(|v| scene.position(v));
        let mut hull = Parts::default();
        let mut stitched = Parts::default();
        if kind.moves() {
            hull.triangulate(0b111111, &points);
            // Pull the same diagonal on every shared moving edge. Adjacent
            // cells have identical triangle faces even if a ruled side is
            // slightly warped after its positions round to world coordinates.
            for mask in [0b100111, 0b110011, 0b111001] {
                stitched.triangulate(mask, &points);
            }
        } else {
            hull.push(0b000111);
        }
        Self {
            kind,
            samples,
            hull,
            stitched,
            follows_source_edge: false,
            bounds: bounds(&points),
            end_bounds: bounds(&points[3..]),
        }
    }

    pub(super) fn use_endpoint_tracks(&mut self, scene: &Scene<'_>) {
        // The two unchanged supports constrain this boundary to its source
        // edge line. At its own end contact test the endpoint paths, so a
        // rounding sliver along the surviving edge cannot hit its rail.
        self.follows_source_edge = true;
        self.stitched = Parts::default();
        let points = self.samples.map(|sample| scene.position(sample));
        for mask in [0b001001, 0b010010] {
            self.stitched.triangulate(mask, &points);
        }
    }

    pub(super) fn shared_end(&self, other: &Self) -> usize {
        self.samples[3..]
            .iter()
            .enumerate()
            .filter(|&(i, sample)| {
                !self.samples[3..3 + i].contains(sample) && other.samples[3..].contains(sample)
            })
            .count()
    }

    pub(super) fn parts(&self, stitched: bool, common_end: usize) -> &[u8] {
        if !self.stitched.as_slice().is_empty()
            && (stitched || self.follows_source_edge && common_end != 0)
        {
            self.stitched.as_slice()
        } else {
            self.hull.as_slice()
        }
    }
}

#[derive(Default)]
pub(super) struct Parts {
    // Six endpoints can span at most 20 distinct simplices of a given rank.
    masks: [u8; 20],
    pub(super) len: usize,
}

impl Parts {
    pub(super) fn as_slice(&self) -> &[u8] {
        &self.masks[..self.len]
    }

    pub(super) fn is_volume(&self) -> bool {
        self.masks[0].count_ones() == 4
    }

    fn push(&mut self, mask: u8) {
        if !self.as_slice().contains(&mask) {
            self.masks[self.len] = mask;
            self.len += 1;
        }
    }

    fn triangulate(&mut self, pool: u8, points: &[Vec3D; 6]) {
        let mut unique = 0;
        for i in indices(pool) {
            if !indices(unique).any(|j| points[i] == points[j]) {
                unique |= 1 << i;
            }
        }
        let Some((plane, axis)) = subsets(unique, 3).find_map(|mask| {
            let plane = triangle(mask, points);
            Some((plane, PolyMesh::sweep_projection(plane)?))
        }) else {
            self.segment(unique, points);
            return;
        };
        if indices(unique).all(|i| PolyMesh::sweep_orientation(plane, points[i]) == Equal) {
            self.planar_fan(unique, points, axis, 0);
        } else if unique.count_ones() == 4 {
            self.push(unique);
        } else {
            self.solid_fan(unique, points);
        }
    }

    fn solid_fan(&mut self, pool: u8, points: &[Vec3D; 6]) {
        // The endpoint hull encloses every point of the linear motion.
        // Cone its exposed facets to one endpoint, omitting zero-volume cells.
        let apex = pool.trailing_zeros() as usize;
        let base = pool ^ (1 << apex);
        let mut seen = 0u64;
        for candidate in subsets(base, 3) {
            let plane = triangle(candidate, points);
            let side = PolyMesh::sweep_orientation(plane, points[apex]);
            if side == Equal {
                continue;
            }
            let mut facet = candidate;
            let exposed = indices(base ^ candidate).all(|i| {
                let sign = PolyMesh::sweep_orientation(plane, points[i]);
                if sign == Equal {
                    facet |= 1 << i;
                }
                sign == Equal || sign == side
            });
            if exposed && seen & (1 << facet) == 0 {
                seen |= 1 << facet;
                if facet == candidate {
                    self.push(facet | (1 << apex));
                } else if let Some(axis) = PolyMesh::sweep_projection(plane) {
                    self.planar_fan(facet, points, axis, 1 << apex);
                }
            }
        }
    }

    fn planar_fan(&mut self, pool: u8, points: &[Vec3D; 6], axis: usize, cone: u8) {
        let apex = pool.trailing_zeros() as usize;
        let base = pool ^ (1 << apex);
        for edge in subsets(base, 2) {
            let mut endpoints = indices(edge);
            let a = points[endpoints.next().expect("first endpoint")];
            let b = points[endpoints.next().expect("second endpoint")];
            let sign = |p| PolyMesh::projected_orientation([a, b, p], axis);
            let side = sign(points[apex]);
            if side == Equal {
                continue;
            }
            let between =
                |p: Vec3D| (0..3).all(|i| (a[i].min(b[i])..=a[i].max(b[i])).contains(&p[i]));
            if indices(base ^ edge).all(|i| {
                let next = sign(points[i]);
                next == side || next == Equal && between(points[i])
            }) {
                self.push(cone | (1 << apex) | edge);
            }
        }
    }

    fn segment(&mut self, pool: u8, points: &[Vec3D; 6]) {
        if let Some((axis, first)) = (0..3).find_map(|axis| {
            let first = pool.trailing_zeros() as usize;
            indices(pool)
                .any(|i| points[i][axis] != points[first][axis])
                .then_some((axis, first))
        }) {
            let (mut min, mut max) = (first, first);
            for i in indices(pool) {
                if points[i][axis] < points[min][axis] {
                    min = i;
                }
                if points[i][axis] > points[max][axis] {
                    max = i;
                }
            }
            self.push((1 << min) | (1 << max));
        }
    }
}

fn indices(mask: u8) -> impl Iterator<Item = usize> {
    (0..6).filter(move |&i| mask & (1 << i) != 0)
}

fn subsets(pool: u8, rank: u32) -> impl Iterator<Item = u8> {
    (1..=pool).filter(move |&mask| mask & pool == mask && mask.count_ones() == rank)
}

fn triangle(mask: u8, points: &[Vec3D; 6]) -> [Vec3D; 3] {
    let mut corners = indices(mask);
    std::array::from_fn(|_| points[corners.next().expect("triangle mask")])
}

pub(super) struct Simplex {
    samples: [Sample; 4],
    points: [Vec3D; 4],
    pub(super) bounds: Aabb64,
    pub(super) len: usize,
}

impl Simplex {
    pub(super) fn new(entry: &Entry, points: &[Vec3D; 6], mask: u8) -> Self {
        let mut vertices = [[0.; 3]; 4];
        let mut samples = [entry.samples[0]; 4];
        let len = mask.count_ones() as usize;
        for (i, j) in indices(mask).enumerate() {
            vertices[i] = points[j];
            samples[i] = entry.samples[j];
        }
        Self {
            samples,
            points: vertices,
            bounds: bounds(&vertices[..len]),
            len,
        }
    }

    pub(super) fn points(&self) -> &[Vec3D] {
        &self.points[..self.len]
    }

    pub(super) fn mask(&self, allowed: impl Fn(Sample) -> bool) -> u8 {
        self.samples[..self.len]
            .iter()
            .enumerate()
            .fold(0, |mask, (i, &sample)| {
                mask | (u8::from(allowed(sample)) << i)
            })
    }
}

fn bounds(points: &[Vec3D]) -> Aabb64 {
    let mut bounds = Aabb64::from_point(points[0]);
    for &point in &points[1..] {
        bounds.expand(point);
    }
    bounds
}

pub(super) fn overlaps(a: Aabb64, b: Aabb64) -> bool {
    (0..3).all(|i| a.min[i] <= b.max[i] && b.min[i] <= a.max[i])
}
