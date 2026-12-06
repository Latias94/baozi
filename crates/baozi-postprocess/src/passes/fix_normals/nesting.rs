use std::collections::HashSet;

use super::super::normals::{PositionFrame, cross, dot, sub, unit};
use super::{
    PassContext, PostProcessError, Primitive, RowIndex, Shell, SkipReason, checkpoint, filled,
    reserved, triangle_parts,
};

type Point = [f64; 3];

const TOL: f64 = 128.0 * f64::EPSILON;
const LEAF_SIZE: usize = 8;

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub(super) min: Point,
    pub(super) max: Point,
}

impl Bounds {
    pub(super) fn empty() -> Self {
        Self {
            min: [f64::INFINITY; 3],
            max: [f64::NEG_INFINITY; 3],
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            min: std::array::from_fn(|i| self.min[i].min(other.min[i])),
            max: std::array::from_fn(|i| self.max[i].max(other.max[i])),
        }
    }

    fn center(self, axis: usize) -> f64 {
        self.min[axis].midpoint(self.max[axis])
    }

    fn overlaps(self, other: Self) -> bool {
        (0..3).all(|i| self.min[i] <= other.max[i] && other.min[i] <= self.max[i])
    }

    fn contains(self, other: Self) -> bool {
        (0..3).all(|i| self.min[i] < other.min[i] && self.max[i] > other.max[i])
    }
}

struct Triangle {
    points: [Point; 3],
    bounds: Bounds,
}

impl Triangle {
    fn new(points: [Point; 3]) -> Self {
        let [a, b, c] = points;
        let min = std::array::from_fn(|i| a[i].min(b[i]).min(c[i]));
        let max = std::array::from_fn(|i| a[i].max(b[i]).max(c[i]));
        Self {
            points,
            bounds: Bounds { min, max },
        }
    }
}

enum NestError {
    Pass(PostProcessError),
    BudgetExhausted,
}

impl From<PostProcessError> for NestError {
    fn from(error: PostProcessError) -> Self {
        Self::Pass(error)
    }
}

struct WorkCap<'a, 'ctx> {
    ctx: &'a PassContext<'ctx>,
    used: usize,
    limit: usize,
}

impl<'a, 'ctx> WorkCap<'a, 'ctx> {
    fn new(ctx: &'a PassContext<'ctx>, limit: usize) -> Self {
        Self {
            ctx,
            used: 0,
            limit,
        }
    }

    fn tick(&mut self, steps: usize) -> Result<(), NestError> {
        let old = self.used;
        self.require(steps)?;
        let next = old + steps;
        if old / 1024 != next / 1024 {
            self.ctx.check_cancelled()?;
        }
        self.used = next;
        Ok(())
    }

    fn require(&self, steps: usize) -> Result<(), NestError> {
        if steps > self.limit - self.used {
            return Err(NestError::BudgetExhausted);
        }
        Ok(())
    }
}

enum BvhKind {
    Leaf { start: usize, len: usize },
    Branch { left: usize, right: usize },
}

struct BvhNode {
    bounds: Bounds,
    kind: BvhKind,
}

struct Bvh {
    nodes: Vec<BvhNode>,
    indices: Vec<usize>,
}

impl Bvh {
    fn build(
        count: usize,
        bounds_of: impl Fn(usize) -> Bounds,
        work: &mut WorkCap<'_, '_>,
    ) -> Result<Self, NestError> {
        work.require(count)?;
        let mut indices = reserved(count)?;
        for i in 0..count {
            work.tick(1)?;
            indices.push(i);
        }
        let mut nodes = Vec::new();
        if count == 0 {
            return Ok(Self { nodes, indices });
        }
        let node_cap = (count.saturating_mul(2)).max(1);
        nodes
            .try_reserve(node_cap)
            .map_err(PostProcessError::from)?;
        let mut bvh = Self { nodes, indices };
        bvh.build_range(0, count, &bounds_of, work)?;
        Ok(bvh)
    }

    fn build_range(
        &mut self,
        start: usize,
        end: usize,
        bounds_of: &impl Fn(usize) -> Bounds,
        work: &mut WorkCap<'_, '_>,
    ) -> Result<usize, NestError> {
        let len = end - start;
        let mut bounds = Bounds::empty();
        let mut cmin = [f64::INFINITY; 3];
        let mut cmax = [f64::NEG_INFINITY; 3];
        for &idx in &self.indices[start..end] {
            work.tick(1)?;
            let b = bounds_of(idx);
            bounds = bounds.union(b);
            for axis in 0..3 {
                let c = b.center(axis);
                cmin[axis] = cmin[axis].min(c);
                cmax[axis] = cmax[axis].max(c);
            }
        }
        let node_id = self.nodes.len();
        self.nodes.try_reserve(1).map_err(PostProcessError::from)?;
        self.nodes.push(BvhNode {
            bounds,
            kind: BvhKind::Leaf { start, len },
        });
        if len <= LEAF_SIZE {
            return Ok(node_id);
        }
        let mut best_axis = 0;
        let mut best_spread = cmax[0] - cmin[0];
        for axis in 1..3 {
            let spread = cmax[axis] - cmin[axis];
            if spread > best_spread {
                best_spread = spread;
                best_axis = axis;
            }
        }
        let mid = if best_spread > 0.0 {
            let pivot = cmin[best_axis].midpoint(cmax[best_axis]);
            let mut left = start;
            let mut right = end;
            while left < right {
                work.tick(1)?;
                if bounds_of(self.indices[left]).center(best_axis) <= pivot {
                    left += 1;
                } else {
                    right -= 1;
                    self.indices.swap(left, right);
                }
            }
            if left == start || left == end {
                start + len / 2
            } else {
                left
            }
        } else {
            start + len / 2
        };
        let left_node = self.build_range(start, mid, bounds_of, work)?;
        let right_node = self.build_range(mid, end, bounds_of, work)?;
        self.nodes[node_id].kind = BvhKind::Branch {
            left: left_node,
            right: right_node,
        };
        Ok(node_id)
    }

    fn query_overlaps(
        &self,
        query: Bounds,
        work: &mut WorkCap<'_, '_>,
        mut visit: impl FnMut(usize, &mut WorkCap<'_, '_>) -> Result<bool, NestError>,
    ) -> Result<bool, NestError> {
        if self.nodes.is_empty() {
            return Ok(false);
        }
        let mut stack = Vec::new();
        stack.try_reserve(64).map_err(PostProcessError::from)?;
        stack.push(0usize);
        while let Some(node_id) = stack.pop() {
            work.tick(1)?;
            let node = &self.nodes[node_id];
            if !node.bounds.overlaps(query) {
                continue;
            }
            match node.kind {
                BvhKind::Leaf { start, len } => {
                    for &idx in &self.indices[start..start + len] {
                        work.tick(1)?;
                        if visit(idx, work)? {
                            return Ok(true);
                        }
                    }
                }
                BvhKind::Branch { left, right } => {
                    stack.try_reserve(2).map_err(PostProcessError::from)?;
                    stack.push(right);
                    stack.push(left);
                }
            }
        }
        Ok(false)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Decision {
    // False still allows winding and normal repairs in the current global orientation.
    Orient(bool),
    Skip(SkipReason),
}

impl Decision {
    fn skip(&mut self, reason: SkipReason) {
        if matches!(self, Self::Orient(_)) {
            *self = Self::Skip(reason);
        }
    }
}

pub(super) fn decisions<Id: RowIndex>(
    shells: &[Shell],
    primitives: &[Primitive],
    face_shells: &[Id],
    ctx: &PassContext<'_>,
) -> Result<(Vec<Decision>, usize), PostProcessError> {
    let mut decisions = reserved(shells.len())?;
    for (i, shell) in shells.iter().enumerate() {
        checkpoint(Some(ctx), i)?;
        decisions.push(
            shell
                .volume
                .negative()
                .map_or(Decision::Skip(SkipReason::ZeroVolume), Decision::Orient),
        );
    }
    if shells.len() < 2
        || decisions
            .iter()
            .all(|decision| matches!(decision, Decision::Skip(_)))
    {
        return Ok((decisions, 0));
    }
    let mut work = WorkCap::new(ctx, ctx.budget().max_nesting_work);
    let mut candidate = filled(shells.len(), false)?;
    let mut pairs = Vec::new();
    let collect_result = (|| -> Result<(), NestError> {
        let shell_bvh = Bvh::build(shells.len(), |i| shells[i].bounds, &mut work)?;
        for (a, shell_a) in shells.iter().enumerate() {
            shell_bvh.query_overlaps(shell_a.bounds, &mut work, |b, _| {
                if a < b && shell_a.bounds.overlaps(shells[b].bounds) {
                    candidate[a] = true;
                    candidate[b] = true;
                    pairs.try_reserve(1).map_err(PostProcessError::from)?;
                    pairs.push((a, b));
                }
                Ok(false)
            })?;
        }
        Ok(())
    })();
    match collect_result {
        Ok(()) => {}
        Err(NestError::Pass(error)) => return Err(error),
        Err(NestError::BudgetExhausted) => {
            // Overlap discovery did not finish, so any shell could have an unresolved neighbor.
            for decision in &mut decisions {
                decision.skip(SkipReason::BudgetExhausted);
            }
            return Ok((decisions, work.used));
        }
    }
    if pairs.is_empty() {
        return Ok((decisions, work.used));
    }
    let analyze_result = (|| -> Result<(), NestError> {
        let mut triangles = reserved(shells.len())?;
        triangles.resize_with(shells.len(), Vec::new);
        for (primitive, range) in triangle_parts(primitives) {
            for (face, global) in range.enumerate() {
                work.tick(1)?;
                let shell = face_shells[global].index();
                if candidate.get(shell) == Some(&true) {
                    let points = std::array::from_fn(|i| {
                        primitive
                            .positions
                            .get_f64(primitive.vertex_index(3 * face + i))
                    });
                    triangles[shell]
                        .try_reserve(1)
                        .map_err(PostProcessError::from)?;
                    triangles[shell].push(Triangle::new(points));
                }
            }
        }
        let mut tri_bvhs = reserved(shells.len())?;
        tri_bvhs.resize_with(shells.len(), || None);
        let mut touch_set = HashSet::<(usize, usize)>::new();
        let mut containers: Vec<Vec<usize>> = reserved(shells.len())?;
        containers.resize_with(shells.len(), Vec::new);

        for (shell, tris) in triangles.iter().enumerate() {
            if candidate[shell] {
                tri_bvhs[shell] = Some(Bvh::build(tris.len(), |i| tris[i].bounds, &mut work)?);
            }
        }
        for &(a, b) in &pairs {
            work.tick(1)?;
            let (outer, inner) = if shells[b].bounds.contains(shells[a].bounds) {
                (b, a)
            } else {
                (a, b)
            };
            let frame = if shells[a].frame.scale >= shells[b].frame.scale {
                &shells[a].frame
            } else {
                &shells[b].frame
            };
            let bvh_a = tri_bvhs[a].as_ref().expect("candidate shell has BVH");
            let bvh_b = tri_bvhs[b].as_ref().expect("candidate shell has BVH");
            if surfaces_touch(bvh_a, &triangles[a], bvh_b, &triangles[b], frame, &mut work)? {
                decisions[a].skip(SkipReason::AmbiguousNesting);
                decisions[b].skip(SkipReason::AmbiguousNesting);
                touch_set.try_reserve(1).map_err(PostProcessError::from)?;
                touch_set.insert((a.min(b), a.max(b)));
            } else if shells[outer].bounds.contains(shells[inner].bounds) {
                // Disjoint connected surfaces have constant containment. A point on
                // the inner surface also works for a nonconvex shell or a torus.
                let sample = triangles[inner][0].points[0];
                let bvh_outer = tri_bvhs[outer].as_ref().expect("candidate shell has BVH");
                match ray_parity(
                    sample,
                    bvh_outer,
                    &triangles[outer],
                    &shells[outer].frame,
                    &mut work,
                )? {
                    Some(true) => {
                        containers[inner]
                            .try_reserve(1)
                            .map_err(PostProcessError::from)?;
                        containers[inner].push(outer);
                    }
                    Some(false) => {}
                    None => decisions[inner].skip(SkipReason::AmbiguousNesting),
                }
            }
        }
        for (shell, decision) in decisions.iter_mut().enumerate() {
            work.tick(1)?;
            if !matches!(decision, Decision::Orient(_)) {
                continue;
            }
            let enclosing = &containers[shell];
            let mut containers_intersect = false;
            'pairs: for (i, &c1) in enclosing.iter().enumerate() {
                for &c2 in &enclosing[i + 1..] {
                    work.tick(1)?;
                    if touch_set.contains(&(c1.min(c2), c1.max(c2))) {
                        containers_intersect = true;
                        break 'pairs;
                    }
                }
            }
            if containers_intersect {
                decision.skip(SkipReason::AmbiguousNesting);
            } else if enclosing.len() % 2 == 1 {
                let keep = shells[shell].keep_area;
                let flip = shells[shell].flip_area;
                let tol = 64.0 * f64::EPSILON * (keep + flip);
                *decision = Decision::Orient(keep + tol < flip);
            }
        }
        Ok(())
    })();

    match analyze_result {
        Ok(()) => {}
        Err(NestError::Pass(error)) => return Err(error),
        Err(NestError::BudgetExhausted) => {
            // Preserve isolated orientations and any skip reasons already established.
            for (decision, is_candidate) in decisions.iter_mut().zip(candidate) {
                if is_candidate {
                    decision.skip(SkipReason::BudgetExhausted);
                }
            }
        }
    }
    Ok((decisions, work.used))
}

fn surfaces_touch(
    bvh_a: &Bvh,
    tris_a: &[Triangle],
    bvh_b: &Bvh,
    tris_b: &[Triangle],
    frame: &PositionFrame,
    work: &mut WorkCap<'_, '_>,
) -> Result<bool, NestError> {
    if bvh_a.nodes.is_empty() || bvh_b.nodes.is_empty() {
        return Ok(false);
    }
    let mut stack = Vec::new();
    stack.try_reserve(64).map_err(PostProcessError::from)?;
    stack.push((0usize, 0usize));
    while let Some((na, nb)) = stack.pop() {
        work.tick(1)?;
        let node_a = &bvh_a.nodes[na];
        let node_b = &bvh_b.nodes[nb];
        if !node_a.bounds.overlaps(node_b.bounds) {
            continue;
        }
        match (&node_a.kind, &node_b.kind) {
            (BvhKind::Leaf { start: sa, len: la }, BvhKind::Leaf { start: sb, len: lb }) => {
                for &ia in &bvh_a.indices[*sa..*sa + *la] {
                    let ta = &tris_a[ia];
                    for &ib in &bvh_b.indices[*sb..*sb + *lb] {
                        work.tick(1)?;
                        let tb = &tris_b[ib];
                        if ta.bounds.overlaps(tb.bounds) && !separated(ta, tb, frame) {
                            return Ok(true);
                        }
                    }
                }
            }
            (BvhKind::Branch { left, right }, BvhKind::Leaf { .. }) => {
                stack.try_reserve(2).map_err(PostProcessError::from)?;
                stack.push((*right, nb));
                stack.push((*left, nb));
            }
            (BvhKind::Leaf { .. }, BvhKind::Branch { left, right }) => {
                stack.try_reserve(2).map_err(PostProcessError::from)?;
                stack.push((na, *right));
                stack.push((na, *left));
            }
            (
                BvhKind::Branch {
                    left: la,
                    right: ra,
                },
                BvhKind::Branch {
                    left: lb,
                    right: rb,
                },
            ) => {
                stack.try_reserve(4).map_err(PostProcessError::from)?;
                stack.push((*ra, *rb));
                stack.push((*ra, *lb));
                stack.push((*la, *rb));
                stack.push((*la, *lb));
            }
        }
    }
    Ok(false)
}

// Separating-axis test, including in-plane edge normals for coplanar triangles.
// Near contact in the conditioned frame is deliberately treated as ambiguous.
fn separated(a: &Triangle, b: &Triangle, frame: &PositionFrame) -> bool {
    let a = a.points.map(|p| frame.point(p));
    let b = b.points.map(|p| frame.point(p));
    let edges = |[p, q, r]: [Point; 3]| [sub(q, p), sub(r, q), sub(p, r)];
    let ea = edges(a);
    let eb = edges(b);
    let na = cross(ea[0], ea[1]);
    let nb = cross(eb[0], eb[1]);
    let separates = |axis| {
        let Some(axis) = unit(axis) else {
            return false;
        };
        let interval = |tri: [Point; 3]| {
            let [p, q, r] = tri.map(|v| dot(v, axis));
            (p.min(q).min(r), p.max(q).max(r))
        };
        let (lo, hi) = interval(a);
        let (low, high) = interval(b);
        hi + TOL < low || high + TOL < lo
    };
    separates(na)
        || separates(nb)
        || ea
            .iter()
            .any(|&e| eb.iter().any(|&f| separates(cross(e, f))))
        || ea.iter().any(|&e| separates(cross(na, e)))
        || eb.iter().any(|&e| separates(cross(nb, e)))
}

fn ray_parity(
    sample: Point,
    bvh: &Bvh,
    shell: &[Triangle],
    frame: &PositionFrame,
    work: &mut WorkCap<'_, '_>,
) -> Result<Option<bool>, NestError> {
    let origin = frame.point(sample);
    // Shear the ray (1,dy,dz) onto +X. The three projected edge determinants
    // are barycentric weights; retry another direction for edge/vertex hits.
    'ray: for (dy, dz) in [(0.0, 0.0), (0.375, 0.625), (-0.75, 0.25), (0.125, -0.875)] {
        let mut inside = false;
        let mut stack = Vec::new();
        if !bvh.nodes.is_empty() {
            stack.try_reserve(64).map_err(PostProcessError::from)?;
            stack.push(0usize);
        }
        while let Some(node_id) = stack.pop() {
            work.tick(1)?;
            let node = &bvh.nodes[node_id];
            if node.bounds.max[0] < sample[0] {
                continue;
            }
            if !ray_hits_bounds(sample, dy, dz, node.bounds) {
                continue;
            }
            match node.kind {
                BvhKind::Branch { left, right } => {
                    stack.try_reserve(2).map_err(PostProcessError::from)?;
                    stack.push(right);
                    stack.push(left);
                }
                BvhKind::Leaf { start, len } => {
                    for &tri_idx in &bvh.indices[start..start + len] {
                        work.tick(1)?;
                        let tri = &shell[tri_idx];
                        if tri.bounds.max[0] < sample[0] {
                            continue;
                        }
                        let points = tri.points.map(|p| {
                            let [x, y, z] = sub(frame.point(p), origin);
                            [x, y - dy * x, z - dz * x]
                        });
                        if [1, 2].into_iter().any(|axis| {
                            points.iter().all(|p| p[axis] > TOL)
                                || points.iter().all(|p| p[axis] < -TOL)
                        }) {
                            continue;
                        }
                        let sides = [(1, 2), (2, 0), (0, 1)].map(|(j, k)| {
                            let a = points[j];
                            let b = points[k];
                            a[1] * b[2] - a[2] * b[1]
                        });
                        if sides.iter().any(|&s| s > TOL) && sides.iter().any(|&s| s < -TOL) {
                            continue;
                        }
                        if sides.iter().any(|s| s.abs() <= TOL) {
                            continue 'ray;
                        }
                        let weights = sides.map(f64::abs);
                        let x =
                            dot(weights, points.map(|p| p[0])) / weights.into_iter().sum::<f64>();
                        if x.abs() <= TOL {
                            continue 'ray;
                        }
                        inside ^= x > 0.0;
                    }
                }
            }
        }
        return Ok(Some(inside));
    }
    Ok(None)
}

fn ray_hits_bounds(sample: Point, dy: f64, dz: f64, bounds: Bounds) -> bool {
    let t_min = (bounds.min[0] - sample[0]).max(0.0);
    let t_max = bounds.max[0] - sample[0];
    if t_max < 0.0 {
        return false;
    }
    let check_axis = |axis: usize, slope: f64| {
        let a = sample[axis] + slope * t_min;
        let b = sample[axis] + slope * t_max;
        if !a.is_finite() || !b.is_finite() {
            return true;
        }
        let lo = a.min(b);
        let hi = a.max(b);
        let span = (bounds.max[axis] - bounds.min[axis]).abs();
        let pad = if span.is_finite() {
            span * 1e-9 + 1e-12
        } else {
            return true;
        };
        hi + pad >= bounds.min[axis] && lo - pad <= bounds.max[axis]
    };
    check_axis(1, dy) && check_axis(2, dz)
}
