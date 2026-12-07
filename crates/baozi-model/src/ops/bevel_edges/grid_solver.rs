use crate::error::ModelError;
use crate::math::{Vec3D, add, dot, is_finite, length, mul_scalar, sub};

use super::{Grid, Work};

pub(super) fn harmonic(
    grid: &Grid,
    boundary: &[Vec3D],
    base: Vec3D,
    centroid: Vec3D,
    work: &mut Work<'_>,
) -> Result<Option<Vec<Vec3D>>, ModelError> {
    let mut scale: f64 = 0.0;
    for &point in boundary {
        work.step(1)?;
        scale = scale.max(length(sub(sub(point, base), centroid)));
    }
    if !scale.is_finite() || scale <= 0.0 {
        return Ok(None);
    }
    let fixed = boundary.len();
    let count = grid.center.end - fixed;
    let mut rhs = zeros(count, work)?;
    let mut degree = work.vec(count)?;
    work.step(count)?;
    degree.resize(count, 0);
    let mut edges = Vec::new();
    for [a, b] in grid.edges() {
        work.step(1)?;
        // Each free edge occurs twice in opposite directions. Keep one entry
        // for its two symmetric coefficients and move fixed terms to the RHS.
        if a >= b || b < fixed {
            continue;
        }
        let j = b - fixed;
        degree[j] += 1;
        if a < fixed {
            let point = sub(sub(boundary[a], base), centroid).map(|v| v / scale);
            rhs[j] = add(rhs[j], point);
        } else {
            let i = a - fixed;
            degree[i] += 1;
            work.reserve_one(&mut edges)?;
            edges.push([i, j]);
        }
    }
    // Unit-weight Dirichlet Laplacian. Every unknown has a path to the
    // fixed perimeter, so the matrix is symmetric positive definite.
    let laplacian = Laplacian::new(degree, edges, work)?;
    let Some(mut solved) = conjugate_gradient(&laplacian, &rhs, work)? else {
        return Ok(None);
    };
    for point in &mut solved {
        work.step(1)?;
        *point = add(base, add(centroid, mul_scalar(*point, scale)));
        if !is_finite(*point) {
            return Ok(None);
        }
    }
    Ok(Some(solved))
}

struct Laplacian {
    degree: Vec<usize>,
    edges: Vec<[usize; 2]>,
    starts: Vec<usize>,
}

impl Laplacian {
    fn new(
        degree: Vec<usize>,
        mut edges: Vec<[usize; 2]>,
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        work.sort(edges.len())?;
        edges.sort_unstable();
        let mut starts = work.vec(degree.len() + 1)?;
        let mut end = 0;
        starts.push(end);
        for i in 0..degree.len() {
            work.step(1)?;
            while edges.get(end).is_some_and(|&[a, _]| a == i) {
                work.step(1)?;
                end += 1;
            }
            starts.push(end);
        }
        Ok(Self {
            degree,
            edges,
            starts,
        })
    }

    fn multiply(
        &self,
        input: &[Vec3D],
        out: &mut [Vec3D],
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        for ((out, &p), &valence) in out.iter_mut().zip(input).zip(&self.degree) {
            work.step(1)?;
            *out = mul_scalar(p, valence as f64);
        }
        for &[i, j] in &self.edges {
            work.step(2)?;
            out[i] = sub(out[i], input[j]);
            out[j] = sub(out[j], input[i]);
        }
        Ok(())
    }

    fn higher_neighbors(&self, row: usize) -> &[[usize; 2]] {
        &self.edges[self.starts[row]..self.starts[row + 1]]
    }

    // Apply the symmetric Gauss–Seidel preconditioner with a forward and
    // backward sweep. Only the stored unit-weight edges enter either sweep.
    fn precondition(
        &self,
        residual: &[Vec3D],
        out: &mut [Vec3D],
        work: &mut Work<'_>,
    ) -> Result<f64, ModelError> {
        work.step(residual.len())?;
        out.copy_from_slice(residual);
        for (i, &degree) in self.degree.iter().enumerate() {
            work.step(1)?;
            let y = mul_scalar(out[i], 1.0 / degree as f64);
            out[i] = y;
            for &[_, j] in self.higher_neighbors(i) {
                work.step(1)?;
                out[j] = add(out[j], y);
            }
        }
        let mut inner = 0.0;
        for (i, &degree) in self.degree.iter().enumerate().rev() {
            work.step(1)?;
            let mut sum = [0.0; 3];
            for &[_, j] in self.higher_neighbors(i) {
                work.step(1)?;
                sum = add(sum, out[j]);
            }
            out[i] = add(out[i], mul_scalar(sum, 1.0 / degree as f64));
            inner += dot(residual[i], out[i]);
        }
        Ok(inner)
    }
}

fn conjugate_gradient(
    laplacian: &Laplacian,
    rhs: &[Vec3D],
    work: &mut Work<'_>,
) -> Result<Option<Vec<Vec3D>>, ModelError> {
    let count = rhs.len();
    let mut residual = work.vec(count)?;
    let mut norm = 0.0;
    for &r in rhs {
        work.step(1)?;
        residual.push(r);
        norm += dot(r, r);
    }
    let mut solution = zeros(count, work)?;
    if norm == 0.0 {
        return Ok(Some(solution));
    }
    let goal = norm * 1e-24;
    let mut direction = zeros(count, work)?;
    let mut applied = zeros(count, work)?;
    let mut inner = laplacian.precondition(&residual, &mut direction, work)?;
    for _ in 0..count.saturating_mul(4).min(256) {
        work.step(1)?;
        if !inner.is_finite() || inner <= 0.0 {
            return Ok(None);
        }
        laplacian.multiply(&direction, &mut applied, work)?;

        let mut curvature = 0.0;
        for (&p, &ap) in direction.iter().zip(&applied) {
            work.step(1)?;
            curvature += dot(p, ap);
        }
        if !curvature.is_finite() || curvature <= 0.0 {
            return Ok(None);
        }
        let alpha = inner / curvature;
        let mut next_norm = 0.0;
        for (((x, r), &p), &ap) in solution
            .iter_mut()
            .zip(&mut residual)
            .zip(&direction)
            .zip(&applied)
        {
            work.step(1)?;
            *x = add(*x, mul_scalar(p, alpha));
            *r = sub(*r, mul_scalar(ap, alpha));
            next_norm += dot(*r, *r);
        }
        let restart = next_norm <= goal;
        if restart {
            // The recurrence can drift from the true residual after many steps.
            laplacian.multiply(&solution, &mut applied, work)?;
            let mut actual = 0.0;
            for ((r, &b), &ax) in residual.iter_mut().zip(rhs).zip(&applied) {
                work.step(1)?;
                *r = sub(b, ax);
                actual += dot(*r, *r);
            }
            if actual <= goal {
                return Ok(Some(solution));
            }
        }
        let next_inner = laplacian.precondition(&residual, &mut applied, work)?;
        let beta = if restart { 0.0 } else { next_inner / inner };
        for (p, &z) in direction.iter_mut().zip(&applied) {
            work.step(1)?;
            *p = add(z, mul_scalar(*p, beta));
        }
        inner = next_inner;
    }
    Ok(None)
}

fn zeros(count: usize, work: &mut Work<'_>) -> Result<Vec<Vec3D>, ModelError> {
    let mut buffer = work.vec(count)?;
    work.step(count)?;
    buffer.resize(count, [0.0; 3]);
    Ok(buffer)
}
