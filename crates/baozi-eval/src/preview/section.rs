use std::{cmp::Ordering, ops::Range};

use baozi_core::CancellationToken;

use crate::{check_cancelled, checkpoint};

use super::budget::reserve;
use super::camera::{Basis, Camera, Projected, view_axes};
use super::clip::{ClipPlane, Cut};
use super::scene::Recenter;
use super::{PreviewError, PreviewView};

type Point = [f64; 3];
type Edge = [Point; 2];

struct Cap {
    segments: Range<usize>,
    color: [u8; 3],
}

pub(super) struct Sections {
    plane: ClipPlane,
    segments: Vec<Edge>,
    caps: Vec<Cap>,
    mesh_edges: Vec<Edge>,
    start: usize,
    inside: bool,
    outside: bool,
}

impl Sections {
    pub(super) const BYTES_PER_TRIANGLE: usize = 4 * size_of::<Edge>()
        + size_of::<[Projected; 2]>()
        + size_of::<usize>()
        + size_of::<[f64; 2]>();
    pub(super) const BYTES_PER_MESH: usize = size_of::<Cap>();

    pub(super) fn new(
        plane: ClipPlane,
        triangles: usize,
        placements: usize,
    ) -> Result<Self, PreviewError> {
        let mut result = Self {
            plane,
            segments: Vec::new(),
            caps: Vec::new(),
            mesh_edges: Vec::new(),
            start: 0,
            inside: false,
            outside: false,
        };
        reserve(&mut result.segments, triangles)?;
        reserve(&mut result.mesh_edges, 3 * triangles)?;
        reserve(&mut result.caps, placements.min(triangles))?;
        Ok(result)
    }

    pub(super) fn record(&mut self, points: [Point; 3], cut: Cut) {
        self.inside |= cut.inside;
        self.outside |= cut.outside;
        if let Some(segment) = cut.segment {
            self.segments.push(segment);
        }
        let [a, b, c] = points.map(|point| point.map(|value| value + 0.0));
        for mut edge in [[a, b], [b, c], [c, a]] {
            edge.sort_unstable_by(compare_points);
            self.mesh_edges.push(edge);
        }
    }

    pub(super) fn finish_mesh(
        &mut self,
        color: Option<[u8; 3]>,
        ghost: bool,
        cancellation: Option<&CancellationToken>,
    ) -> Result<(), PreviewError> {
        let mut closed = false;
        if self.inside && self.outside && self.segments.len() > self.start && !ghost {
            // Weld by evaluated positions so material seams and split normal/UV vertices
            // do not open a shell. Each undirected edge must have two incident faces.
            self.mesh_edges.sort_unstable_by(|[a, b], [c, d]| {
                compare_points(a, c).then_with(|| compare_points(b, d))
            });
            closed = true;
            for (index, edges) in self.mesh_edges.chunk_by(|a, b| a == b).enumerate() {
                checkpoint(cancellation, index)?;
                if edges.len() != 2 {
                    closed = false;
                    break;
                }
            }
        }
        if closed {
            self.caps.push(Cap {
                segments: self.start..self.segments.len(),
                color: color.unwrap_or([243, 213, 158]),
            });
            self.start = self.segments.len();
        } else {
            self.segments.truncate(self.start);
        }
        self.mesh_edges.clear();
        self.inside = false;
        self.outside = false;
        Ok(())
    }

    pub(super) fn finish(&mut self) {
        self.mesh_edges = Vec::new();
    }

    pub(super) fn is_empty(&self) -> bool {
        self.caps.is_empty()
    }

    pub(super) fn cutaway_view(&self, view: PreviewView, basis: &Basis) -> PreviewView {
        let normal = self.plane.normal();
        let (direction, _) = view_axes(view, basis);
        if view != PreviewView::Iso || direction.dot(normal) >= 0.0 || self.is_empty() {
            return view;
        }
        PreviewView::Orbit {
            azimuth_millideg: if basis.right().dot(normal) < 0.0 {
                -35_000
            } else if basis.front().dot(normal) < 0.0 {
                145_000
            } else {
                35_000
            },
            elevation_millideg: if basis.up().dot(normal) < 0.0 {
                -25_000
            } else {
                25_000
            },
        }
    }

    pub(super) fn rasterize(
        &self,
        camera: &Camera,
        center: &Recenter,
        cancellation: Option<&CancellationToken>,
        mut pixel: impl FnMut(usize, usize, f32, [u8; 3]),
    ) -> Result<(), PreviewError> {
        if camera.toward().dot(self.plane.normal()).abs() < 1e-6 || self.is_empty() {
            return Ok(());
        }
        let maximum = self
            .caps
            .iter()
            .map(|cap| cap.segments.len())
            .max()
            .unwrap_or(0);
        let mut edges = Vec::new();
        let mut active = Vec::new();
        let mut crossings = Vec::new();
        reserve(&mut edges, maximum)?;
        reserve(&mut active, maximum)?;
        reserve(&mut crossings, maximum)?;
        let rect = camera.viewport();
        for cap in &self.caps {
            check_cancelled(cancellation)?;
            edges.clear();
            active.clear();
            for (index, &segment) in self.segments[cap.segments.clone()].iter().enumerate() {
                checkpoint(cancellation, index)?;
                let mut segment =
                    segment.map(|point| camera.project_f64(center.position_f64(point)));
                if segment
                    .iter()
                    .all(|p| p.x().is_finite() && p.y().is_finite() && p.depth().is_finite())
                    && segment[0].y() != segment[1].y()
                {
                    segment.sort_unstable_by(|a, b| a.y().total_cmp(&b.y()));
                    edges.push(segment);
                }
            }
            edges.sort_unstable_by(|a, b| a[0].y().total_cmp(&b[0].y()));
            let dark = cap
                .color
                .map(|value| (f32::from(value) * 0.48).round() as u8);
            let mut next = 0;
            for y in rect.y()..rect.bottom() {
                check_cancelled(cancellation)?;
                let row = y as f64 + 0.5;
                // Half-open edge intervals count shared vertices once. Even-odd spans
                // preserve interior holes and disjoint contours within the same mesh.
                while next < edges.len() && edges[next][0].y() <= row {
                    checkpoint(cancellation, next)?;
                    active.push(next);
                    next += 1;
                }
                active.retain(|&index| row < edges[index][1].y());
                if active.is_empty() && next == edges.len() {
                    break;
                }
                crossings.clear();
                for (index, &edge) in active.iter().enumerate() {
                    checkpoint(cancellation, index)?;
                    let [a, b] = edges[edge];
                    let t = (row - a.y()) / (b.y() - a.y());
                    crossings.push([
                        (b.x() - a.x()).mul_add(t, a.x()),
                        (b.depth() - a.depth()).mul_add(t, a.depth()),
                    ]);
                }
                if !crossings.len().is_multiple_of(2) {
                    continue;
                }
                crossings.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
                for &[[left, near], [right, far]] in crossings.as_chunks::<2>().0 {
                    let first = ((left - 0.5).ceil() as usize).max(rect.x());
                    let end = ((right - 0.5).ceil() as usize).min(rect.right());
                    for x in first..end {
                        checkpoint(cancellation, x - first)?;
                        let t = (x as f64 + 0.5 - left) / (right - left);
                        let depth = (far - near).mul_add(t, near) as f32;
                        let color = if (x + y) % 8 < 2 { dark } else { cap.color };
                        pixel(x, y, depth, color);
                    }
                }
            }
        }
        Ok(())
    }
}

fn compare_points(a: &Point, b: &Point) -> Ordering {
    a[0].total_cmp(&b[0])
        .then_with(|| a[1].total_cmp(&b[1]))
        .then_with(|| a[2].total_cmp(&b[2]))
}
