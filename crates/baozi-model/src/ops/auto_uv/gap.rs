use crate::ModelError;

use super::charts::Projection;
use super::predicates::{Expansion, delta};
use super::{Atlas, Work};

// For disjoint triangles, a closest pair consists of two vertices or a vertex
// and an edge. Try their separating axes before using exact squared distances.
pub(super) fn separated_by_gap(
    a: Projection,
    b: Projection,
    atlas: Atlas,
    work: &mut Work<'_>,
) -> Result<bool, ModelError> {
    let gap = f64::from(atlas.spacing) / f64::from(atlas.resolution);
    let edges = [a, b].into_iter().flat_map(|points| {
        (0..3).map(move |i| {
            let [x, y] = delta(points[i], points[(i + 1) % 3]);
            [-y, x]
        })
    });
    let vertices = a.into_iter().flat_map(|p| b.map(|q| delta(p, q)));
    let mut uncertain = false;
    for axis in edges.chain(vertices) {
        work.step(1)?;
        let size = axis[0].abs().max(axis[1].abs());
        if size == 0.0 {
            continue;
        }
        let [x, y] = axis.map(|v| v / size);
        let interval = |triangle: Projection| {
            let [p, q, r] = triangle.map(|p| x * p[0] + y * p[1]);
            [p.min(q).min(r), p.max(q).max(r)]
        };
        let ([a_min, a_max], [b_min, b_max]) = (interval(a), interval(b));
        let separation = (a_min - b_max).max(b_min - a_max);
        let required = gap * (x * x + y * y).sqrt();
        // The normalized axis and UVs have magnitude at most one. This guard
        // covers rounding of the axis, dot products, and radius term.
        let guard = 32.0 * f64::EPSILON;
        if separation > required + guard {
            return Ok(true);
        }
        uncertain |= separation >= required - guard;
    }
    if !uncertain {
        return Ok(false);
    }
    for (a, b) in [(a, b), (b, a)] {
        for point in a {
            for i in 0..3 {
                work.step(1)?;
                if !point_edge_gap(point, b[i], b[(i + 1) % 3], atlas) {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

// These coordinates are promoted f32 UVs, so products of two coordinates are
// exact in f64. Keep the subtraction and pixel scaling in expansions as well.
fn dot_from(origin: [f64; 2], a: [f64; 2], b: [f64; 2]) -> Expansion<8> {
    let mut dot = Expansion::new();
    for i in 0..2 {
        dot.add(a[i] * b[i]);
        dot.add(-origin[i] * a[i]);
        dot.add(-origin[i] * b[i]);
        dot.add(origin[i] * origin[i]);
    }
    dot
}

fn point_edge_gap(p: [f64; 2], a: [f64; 2], b: [f64; 2], atlas: Atlas) -> bool {
    if dot_from(a, b, p).sign() <= 0.0 {
        return point_gap(p, a, atlas);
    }
    if dot_from(b, a, p).sign() <= 0.0 {
        return point_gap(p, b, atlas);
    }

    // The perpendicular foot is inside the segment. Compare
    // (cross(b-a,p-a) * resolution)^2 >= |b-a|^2 * spacing^2.
    let [ax, ay] = a;
    let [bx, by] = b;
    let [px, py] = p;
    let mut cross = Expansion::<12>::new();
    for term in [ax * by, bx * py, px * ay, -ay * bx, -by * px, -py * ax] {
        cross.add_product(term, f64::from(atlas.resolution));
    }
    // Each exact product contributes at most two components, including the
    // 8-component squared edge length scaled by the two-component gap square.
    let mut difference = Expansion::<320>::new();
    for &x in cross.components() {
        for &y in cross.components() {
            difference.add_product(x, y);
        }
    }
    add_scaled_square(&mut difference, &dot_from(a, b, b), atlas.spacing, -1.0);
    difference.sign() >= 0.0
}

fn point_gap(p: [f64; 2], q: [f64; 2], atlas: Atlas) -> bool {
    let mut difference = Expansion::<34>::new();
    add_scaled_square(&mut difference, &dot_from(p, q, q), atlas.resolution, 1.0);
    let gap = f64::from(atlas.spacing);
    difference.add_product(-gap, gap);
    difference.sign() >= 0.0
}

fn add_scaled_square<const N: usize>(
    result: &mut Expansion<N>,
    terms: &Expansion<8>,
    scale: u32,
    sign: f64,
) {
    let scale = f64::from(scale);
    let square = scale * scale;
    let tail = scale.mul_add(scale, -square);
    for &term in terms.components() {
        result.add_product(sign * term, square);
        result.add_product(sign * term, tail);
    }
}

// A gap can be exactly an integer number of pixels. Compare the products
// exactly near the boundary so rounding cannot silently lose padding.
pub(super) fn pixel_gap(low: f64, high: f64, resolution: u32, pixels: u32) -> bool {
    if pixels == 0 || high <= low {
        return pixels == 0 && high >= low;
    }
    let resolution = f64::from(resolution);
    let pixels = f64::from(pixels);
    let difference = (high - low) * resolution - pixels;
    if difference.abs() > 8.0 * f64::EPSILON * resolution {
        return difference > 0.0;
    }
    let mut exact = Expansion::<5>::new();
    exact.add_product(high, resolution);
    exact.add_product(-low, resolution);
    exact.add(-pixels);
    exact.sign() >= 0.0
}
