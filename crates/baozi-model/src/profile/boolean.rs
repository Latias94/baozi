//! Planar Boolean operations and offsets on Clipper's integer polygon grid.

use clipper2_rust::{
    ClipType, Clipper64, ClipperOffset, EndType, FillRule, JoinType, Path64, Paths64, Point64,
    PolyTree64,
};

use super::normalize::charge_validation;
use super::sketch::{charge_points, check_points};
use super::{Point, Profile2D, ProfileSet2D, invalid_profile};
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

const GRID_SCALE: f64 = 1_000_000.0;
// Clipper's intersection precision starts to degrade beyond 10^15 grid units.
const MAX_GRID_COORDINATE: f64 = 1_000_000_000_000_000.0;

/// Join style at corners opened up by a planar offset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum OffsetJoin {
    /// Extends the offset edges to their intersection, with a bounded miter length.
    #[default]
    Miter,
    /// Uses a circular arc between offset edges.
    Round,
    /// Connects the endpoints of adjacent offset edges with a straight chord.
    Chamfer,
}

impl ProfileSet2D {
    /// Unites two or more sketches on the 1 micrometer grid.
    pub fn union_2d(operands: &[Self], ledger: &mut ModelLedger) -> Result<Self, ModelError> {
        require_operands(operands)?;
        let subjects = grid_paths(operands.iter().flat_map(|set| &set.regions), ledger)?;
        clip_tree(ClipType::Union, &subjects, &Vec::new(), ledger)
    }

    /// Subtracts the filled regions of one or more cutters on the 1 micrometer grid.
    pub fn difference_2d(
        &self,
        cutters: &[Self],
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        if cutters.is_empty() {
            return Err(invalid_profile(
                "difference_2d requires at least one cutter",
            ));
        }
        let subjects = grid_paths(self.regions.iter(), ledger)?;
        let clips = grid_paths(cutters.iter().flat_map(|set| &set.regions), ledger)?;
        clip_tree(ClipType::Difference, &subjects, &clips, ledger)
    }

    /// Keeps the area common to every input sketch on the 1 micrometer grid.
    pub fn intersect_2d(operands: &[Self], ledger: &mut ModelLedger) -> Result<Self, ModelError> {
        let [first, middle @ .., last] = operands else {
            return Err(invalid_profile(
                "intersect_2d requires at least two sketches",
            ));
        };
        let mut subjects = grid_paths(first.regions.iter(), ledger)?;
        for operand in middle {
            if subjects.is_empty() {
                return Ok(Self::default());
            }
            let clips = grid_paths(operand.regions.iter(), ledger)?;
            subjects = clip_paths(ClipType::Intersection, &subjects, &clips, ledger)?;
        }
        let clips = grid_paths(last.regions.iter(), ledger)?;
        clip_tree(ClipType::Intersection, &subjects, &clips, ledger)
    }

    /// Offsets the filled sketch on the 1 micrometer grid. Positive distances
    /// grow material and close holes. Negative distances shrink material.
    pub fn offset_2d(
        &self,
        delta_m: f64,
        join: OffsetJoin,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        let delta = grid_coordinate(delta_m)? as f64;
        let input = grid_paths(self.regions.iter(), ledger)?;
        if delta == 0.0 || input.is_empty() {
            return clip_tree(ClipType::Union, &input, &Vec::new(), ledger);
        }
        if input.iter().flatten().any(|point| {
            point.x.abs().max(point.y.abs()) as f64 + 2.0 * delta.abs() > MAX_GRID_COORDINATE
        }) {
            return Err(invalid_profile(
                "offset exceeds the 1 micrometer grid coordinate range",
            ));
        }
        // Offset the filled union so an inset also works on overlapping pattern copies.
        let input = clip_paths(ClipType::Union, &input, &Vec::new(), ledger)?;
        let offset_points = offset_point_bound(&input, join, delta)?;
        charge_clipper(ledger, offset_points)?;
        ledger.charge_csg_ops(1)?;
        let join = match join {
            OffsetJoin::Miter => JoinType::Miter,
            OffsetJoin::Round => JoinType::Round,
            OffsetJoin::Chamfer => JoinType::Bevel,
        };
        let mut offset = ClipperOffset::new_default();
        offset.add_paths(&input, join, EndType::Polygon);
        let mut tree = PolyTree64::new();
        offset.execute_tree(delta, &mut tree);
        if offset.error_code() != 0 {
            return Err(clip_error("offset"));
        }
        sketch_from_tree(&tree, ledger)
    }
}

fn require_operands(operands: &[ProfileSet2D]) -> Result<(), ModelError> {
    if operands.len() < 2 {
        return Err(invalid_profile("union_2d requires at least two sketches"));
    }
    Ok(())
}

fn grid_paths<'a>(
    profiles: impl Iterator<Item = &'a Profile2D>,
    ledger: &mut ModelLedger,
) -> Result<Paths64, ModelError> {
    let mut paths = Vec::new();
    for profile in profiles {
        let count = profile.point_count()?;
        check_points(ledger, count)?;
        charge_validation(ledger, count)?;
        profile.validate(ledger.budget())?;
        for (index, ring) in std::iter::once(&profile.outer)
            .chain(&profile.holes)
            .enumerate()
        {
            ledger.charge_buffer(ring.len(), size_of::<Point64>())?;
            ledger.charge_buffer(1, 2 * size_of::<Path64>())?;
            let mut path = Vec::with_capacity(ring.len());
            for &[x, y] in ring {
                let point = Point64::new(grid_coordinate(x)?, grid_coordinate(y)?);
                if path.last() != Some(&point) {
                    path.push(point);
                }
            }
            if path.first() == path.last() {
                path.pop();
            }
            let area = grid_area(&path);
            if path.len() < 3 || (index == 0 && area <= 0) || (index > 0 && area >= 0) {
                return Err(invalid_profile(
                    "profile loop collapses on the 1 micrometer grid",
                ));
            }
            paths.push(path);
        }
    }
    Ok(paths)
}

fn grid_coordinate(value: f64) -> Result<i64, ModelError> {
    let rounded = (value * GRID_SCALE).round();
    if !rounded.is_finite() || rounded.abs() > MAX_GRID_COORDINATE {
        return Err(invalid_profile(
            "coordinate is outside the 1 micrometer grid range",
        ));
    }
    Ok(rounded as i64)
}

fn grid_area(points: &[Point64]) -> i128 {
    let Some(first) = points.first() else {
        return 0;
    };
    points[1..]
        .windows(2)
        .map(|edge| {
            let a = edge[0] - *first;
            let b = edge[1] - *first;
            i128::from(a.x) * i128::from(b.y) - i128::from(a.y) * i128::from(b.x)
        })
        .sum()
}

fn clipper(
    subjects: &Paths64,
    clips: &Paths64,
    ledger: &mut ModelLedger,
) -> Result<Clipper64, ModelError> {
    let paths = subjects.iter().chain(clips);
    let points = paths.clone().try_fold(0usize, |sum, path| {
        sum.checked_add(path.len()).ok_or_else(overflow)
    })?;
    ledger.charge_csg_ops(1)?;
    charge_clipper(ledger, points)?;
    charge_intersections(ledger, paths, points)?;
    let mut clipper = Clipper64::new();
    clipper.set_preserve_collinear(false);
    clipper.add_subject(subjects);
    clipper.add_clip(clips);
    Ok(clipper)
}

fn charge_clipper(ledger: &mut ModelLedger, points: usize) -> Result<(), ModelError> {
    ledger.charge_work(product(points, points / 2 + 1)?)?;
    // Account for the input, active edges, output contours and per-vertex scratch.
    ledger.charge_buffer(points, 512)
}

fn charge_intersections<'a>(
    ledger: &mut ModelLedger,
    paths: impl Iterator<Item = &'a Path64>,
    points: usize,
) -> Result<(), ModelError> {
    ledger.charge_buffer(points, size_of::<[Point64; 2]>())?;
    let mut bounds = Vec::with_capacity(points);
    for path in paths {
        for (&a, &b) in path.iter().zip(path.iter().cycle().skip(1)) {
            bounds.push([
                Point64::new(a.x.min(b.x), a.y.min(b.y)),
                Point64::new(a.x.max(b.x), a.y.max(b.y)),
            ]);
        }
    }
    bounds.sort_unstable_by_key(|[lo, _]| lo.x);
    for (index, &[lo, hi]) in bounds.iter().enumerate() {
        let overlaps = bounds[index + 1..]
            .iter()
            .take_while(|[other, _]| other.x <= hi.x)
            .filter(|[other_lo, other_hi]| other_lo.y <= hi.y && other_hi.y >= lo.y)
            .count();
        ledger.charge_buffer(overlaps, 192)?;
    }
    Ok(())
}

fn clip_tree(
    operation: ClipType,
    subjects: &Paths64,
    clips: &Paths64,
    ledger: &mut ModelLedger,
) -> Result<ProfileSet2D, ModelError> {
    let mut clipper = clipper(subjects, clips, ledger)?;
    let mut tree = PolyTree64::new();
    if !clipper.execute_tree(operation, FillRule::NonZero, &mut tree, &mut Vec::new()) {
        return Err(clip_error("boolean"));
    }
    sketch_from_tree(&tree, ledger)
}

fn clip_paths(
    operation: ClipType,
    subjects: &Paths64,
    clips: &Paths64,
    ledger: &mut ModelLedger,
) -> Result<Paths64, ModelError> {
    let mut clipper = clipper(subjects, clips, ledger)?;
    let mut paths = Vec::new();
    if !clipper.execute(operation, FillRule::NonZero, &mut paths, None) {
        return Err(clip_error("boolean"));
    }
    check_points(ledger, paths.iter().map(Vec::len).sum())?;
    Ok(paths)
}

fn clip_error(operation: &str) -> ModelError {
    ModelError::new(
        ModelErrorKind::CsgError,
        format!("2D {operation} failed on the 1 micrometer grid"),
    )
}

fn offset_point_bound(paths: &Paths64, join: OffsetJoin, delta: f64) -> Result<usize, ModelError> {
    let mut bound = 0usize;
    // Clipper defaults to a round-join tolerance of 0.002 times the offset radius.
    let steps_per_rad = (0.998_f64.acos().recip() / 2.0).min(delta.abs() / 2.0);
    for path in paths {
        for index in 0..path.len() {
            let extra = if join == OffsetJoin::Round {
                let before = path[index] - path[(index + path.len() - 1) % path.len()];
                let after = path[(index + 1) % path.len()] - path[index];
                let [a, b] = [before, after].map(|point| [point.x as f64, point.y as f64]);
                let angle = super::cross2(a, b).atan2(super::dot2(a, b));
                (steps_per_rad * angle.abs()).ceil() as usize
            } else {
                0
            };
            bound = bound.checked_add(3 + extra).ok_or_else(overflow)?;
        }
    }
    Ok(bound)
}

fn sketch_from_tree(
    tree: &PolyTree64,
    ledger: &mut ModelLedger,
) -> Result<ProfileSet2D, ModelError> {
    let nodes = tree.nodes.len() - 1;
    let points = tree.nodes.iter().map(|node| node.polygon().len()).sum();
    check_points(ledger, points)?;
    ledger.charge_buffer(nodes, size_of::<usize>() + size_of::<Profile2D>())?;
    let mut pending = tree.root().children().to_vec();
    let mut regions = Vec::new();
    while let Some(index) = pending.pop() {
        let outer = &tree.nodes[index];
        let holes = outer.children();
        let count = outer.polygon().len()
            + holes
                .iter()
                .map(|&i| tree.nodes[i].polygon().len())
                .sum::<usize>();
        charge_points(ledger, count, holes.len())?;
        let mut profile = Profile2D {
            outer: metric_ring(outer.polygon()),
            holes: Vec::with_capacity(holes.len()),
        };
        for &hole in holes {
            let node = &tree.nodes[hole];
            profile.holes.push(metric_ring(node.polygon()));
            pending.extend_from_slice(node.children());
        }
        let mut profile = profile.normalize_with_ledger(ledger, CsgControl::default())?;
        for ring in std::iter::once(&mut profile.outer).chain(&mut profile.holes) {
            let (first, _) = ring
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| compare_points(a, b))
                .expect("valid profile ring");
            ring.rotate_left(first);
        }
        profile
            .holes
            .sort_unstable_by(|a, b| compare_points(&a[0], &b[0]));
        regions.push(profile);
    }
    regions.sort_by(|a, b| compare_points(&a.outer[0], &b.outer[0]));
    Ok(ProfileSet2D { regions })
}

fn metric_ring(path: &Path64) -> Vec<Point> {
    path.iter()
        .map(|point| [point.x as f64 / GRID_SCALE, point.y as f64 / GRID_SCALE])
        .collect()
}

fn compare_points(a: &Point, b: &Point) -> std::cmp::Ordering {
    a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1]))
}
