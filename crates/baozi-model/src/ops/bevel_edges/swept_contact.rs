use std::cmp::Ordering::{self, Equal, Greater, Less};

use crate::ModelError;
use crate::math::Vec3D;
use crate::mesh::{FaceId, PolyMesh};

use super::cells::Entry;
use super::{Group, Kind, Sample, Scene, SupportPoint, Work};

pub(super) fn separates_in_time(
    scene: &Scene<'_>,
    a: &Entry,
    b: &Entry,
    support: Option<FaceId>,
    work: &mut Work<'_>,
) -> Result<bool, ModelError> {
    let a = endpoints(scene, a, false);
    let b = endpoints(scene, b, support.is_some());
    let mut separation = TimeSeparation {
        a,
        b,
        support: support.map(|id| {
            [
                scene.support_track(id, false),
                scene.support_track(id, true),
            ]
        }),
        scene,
        work,
    };

    for i in 0..3 {
        if separation.axis(|p, q| p[i].partial_cmp(&q[i]).expect("finite coordinate"))? {
            return Ok(true);
        }
    }
    for [a, b, c] in a.into_iter().chain(b) {
        if separation.cross_axis([a, b], [a, c])? {
            return Ok(true);
        }
    }
    for (a, b) in a.into_iter().zip(b) {
        for [p, q] in triangle_edges(a) {
            for [r, s] in triangle_edges(b) {
                if separation.cross_axis([p, q], [r, s])? {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

fn endpoints(scene: &Scene<'_>, entry: &Entry, retained: bool) -> [[Vec3D; 3]; 2] {
    let [a, b, c, d, e, f] = entry.samples;
    let end = [d, e, f];
    let start = match entry.kind {
        Kind::OutputTriangle(face) if !retained => {
            let start = end.map(|sample| match sample {
                Sample::End(id) => scene.start(id),
                Sample::Start(_) => sample,
            });
            scene.patch_start(face, start).0
        }
        _ => [a, b, c],
    };
    [start, end].map(|samples| samples.map(|sample| scene.position(sample)))
}

fn triangle_edges([a, b, c]: [Vec3D; 3]) -> [[Vec3D; 2]; 3] {
    [[a, b], [b, c], [c, a]]
}

struct TimeSeparation<'a, 'b, 'c> {
    a: [[Vec3D; 3]; 2],
    b: [[Vec3D; 3]; 2],
    support: Option<[&'a [SupportPoint]; 2]>,
    scene: &'a Scene<'b>,
    work: &'a mut Work<'c>,
}

impl TimeSeparation<'_, '_, '_> {
    fn cross_axis(&mut self, [a, b]: [Vec3D; 2], [c, d]: [Vec3D; 2]) -> Result<bool, ModelError> {
        if a == b || c == d {
            return Ok(false);
        }
        self.axis(|p, q| PolyMesh::sweep_determinant([b, d, p], [a, c, q]))
    }

    fn axis(&mut self, compare: impl Fn(Vec3D, Vec3D) -> Ordering) -> Result<bool, ModelError> {
        // Along a fixed axis a linearly moving point's projection interpolates
        // its endpoint values. A strictly ordered pair of intervals at both
        // ends therefore leaves positive clearance at every common time.
        // Each retained support uses its entire old and new boundary, including
        // the anchors of new seam vertices, since its tessellation can change.
        let mut direction = Equal;
        for i in 0..2 {
            self.work.step(1)?;
            let [a_min, a_max] = span(self.a[i].into_iter(), &compare);
            let [b_min, b_max] = if let Some(support) = self.support {
                let Some(&(_, _, first)) = support[i].first() else {
                    return Ok(false);
                };
                let point = self.scene.position(first);
                let mut bounds = [point; 2];
                for &(_, _, sample) in &support[i][1..] {
                    self.work.step(1)?;
                    expand(&mut bounds, self.scene.position(sample), &compare);
                }
                bounds
            } else {
                span(self.b[i].into_iter(), &compare)
            };
            let order = if compare(a_max, b_min) == Less {
                Less
            } else if compare(a_min, b_max) == Greater {
                Greater
            } else {
                return Ok(false);
            };
            if direction != Equal && direction != order {
                return Ok(false);
            }
            direction = order;
        }
        Ok(true)
    }
}

fn span(
    mut points: impl Iterator<Item = Vec3D>,
    compare: &impl Fn(Vec3D, Vec3D) -> Ordering,
) -> [Vec3D; 2] {
    let mut span = [points.next().expect("nonempty trajectory"); 2];
    for point in points {
        expand(&mut span, point, compare);
    }
    span
}

fn expand([min, max]: &mut [Vec3D; 2], point: Vec3D, compare: &impl Fn(Vec3D, Vec3D) -> Ordering) {
    if compare(point, *min) == Less {
        *min = point;
    }
    if compare(point, *max) == Greater {
        *max = point;
    }
}

pub(super) fn separates(scene: &Scene<'_>, a: &Entry, b: &Entry, origin: Sample) -> bool {
    let Some(a) = Trajectories::new(scene, a, origin) else {
        return false;
    };
    let Some(b) = Trajectories::new(scene, b, origin) else {
        return false;
    };
    let shared = |a: &Trajectories, b: &Trajectories| {
        (0..3).fold(0, |mask, i| {
            let common = a.starts[i] == origin
                && !a.split
                && !b.split
                && (0..3).any(|j| b.starts[j] == origin && a.ends[i] == b.ends[j]);
            mask | (u8::from(common) << i)
        })
    };
    Separation {
        points: [a.points, b.points],
        rays: [a.ray, b.ray],
        allowed: [shared(&a, &b), shared(&b, &a)],
        candidates: [0b111; 2],
    }
    .certify()
}

struct Trajectories {
    starts: [Sample; 3],
    ends: [Sample; 3],
    points: [Vec3D; 3],
    ray: Option<[Vec3D; 2]>,
    split: bool,
}

impl Trajectories {
    fn new(scene: &Scene<'_>, entry: &Entry, origin: Sample) -> Option<Self> {
        let [a, b, c, d, e, f] = entry.samples;
        let source = scene
            .patch_source(Group::of(entry.kind, scene))?
            .map(Sample::Start);
        let ends = [d, e, f];
        let starts = if matches!(entry.kind, Kind::OutputTriangle(_)) {
            ends.map(|end| match end {
                Sample::End(id) => scene.start(id),
                Sample::Start(_) => end,
            })
        } else {
            [a, b, c]
        };
        let split = starts.iter().any(|s| !source.contains(s))
            || entry.kind.moves() && entry.stitched.as_slice().is_empty();
        let choices: &[Sample] = if split { &source } else { &starts };
        let other = choices.iter().find(|&&sample| sample != origin);
        Some(Self {
            starts,
            ends,
            points: ends.map(|v| scene.position(v)),
            ray: other.map(|&v| [scene.position(origin), scene.position(v)]),
            split,
        })
    }
}

struct Separation {
    points: [[Vec3D; 3]; 2],
    rays: [Option<[Vec3D; 2]>; 2],
    allowed: [u8; 2],
    candidates: [u8; 2],
}

impl Separation {
    fn certify(&mut self) -> bool {
        // Center the motion at the common source vertex and divide by t.
        // Each patch triangle is then contained in its final triangle plus
        // an optional ray parallel to its original edge. Separation of
        // these supersets certifies separation at every common t > 0.
        for i in 0..3 {
            if self.axis(|p, q| p[i].partial_cmp(&q[i]).expect("finite coordinate")) {
                return true;
            }
        }
        let [[a, b, c], [d, e, f]] = self.points;
        let a_edges = [[a, b], [b, c], [c, a]];
        let b_edges = [[d, e], [e, f], [f, d]];
        for [edge, other] in [[[a, b], [a, c]], [[d, e], [d, f]]] {
            if self.cross_axis(edge, other) {
                return true;
            }
        }
        for edge in a_edges.into_iter().chain(self.rays[0]) {
            for other in b_edges.into_iter().chain(self.rays[1]) {
                if self.cross_axis(edge, other) {
                    return true;
                }
            }
        }
        for (edges, ray) in [a_edges, b_edges].into_iter().zip(self.rays) {
            if let Some(ray) = ray {
                for edge in edges {
                    if self.cross_axis(edge, ray) {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn cross_axis(&mut self, [a, b]: [Vec3D; 2], [c, d]: [Vec3D; 2]) -> bool {
        self.axis(|p, q| PolyMesh::sweep_determinant([b, d, p], [a, c, q]))
    }

    fn axis(&mut self, compare: impl Fn(Vec3D, Vec3D) -> Ordering) -> bool {
        let bounds = self.points.map(|[a, b, c]| {
            let mut min = a;
            let mut max = a;
            for point in [b, c] {
                if compare(point, min) == Less {
                    min = point;
                }
                if compare(point, max) == Greater {
                    max = point;
                }
            }
            [min, max]
        });
        let signs = self
            .rays
            .map(|ray| ray.map_or(Equal, |[a, b]| compare(b, a)));
        for (a, b) in [(0, 1), (1, 0)] {
            if signs[a] == Greater || signs[b] == Less {
                continue;
            }
            let [low, high] = [bounds[a][1], bounds[b][0]];
            match compare(low, high) {
                Less => return true,
                Equal => {
                    for side in 0..2 {
                        for (i, p) in self.points[side].into_iter().enumerate() {
                            if compare(p, low) != Equal {
                                self.candidates[side] &= !(1 << i);
                            }
                        }
                        // Vertices shared at the apex have zero displacement
                        // in the rescaled frame, including along the ray.
                        if self.candidates[side] & !self.allowed[side] == 0 {
                            return true;
                        }
                    }
                }
                Greater => (),
            }
        }
        false
    }
}
