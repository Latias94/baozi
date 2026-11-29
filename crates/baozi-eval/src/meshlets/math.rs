pub(super) type Vector = [f64; 3];

#[derive(Clone, Copy)]
pub(super) struct Normal {
    pub(super) direction: Vector,
    pub(super) error: f64,
}

pub(super) fn add(a: Vector, b: Vector) -> Vector {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(super) fn sub(a: Vector, b: Vector) -> Vector {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(super) fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn max_abs(vector: Vector) -> f64 {
    let [x, y, z] = vector.map(f64::abs);
    x.max(y).max(z)
}

pub(super) fn length(vector: Vector) -> f64 {
    let squared = dot(vector, vector);
    if squared >= f64::MIN_POSITIVE {
        return squared.sqrt();
    }
    let scale = max_abs(vector);
    if scale == 0.0 {
        return 0.0;
    }
    // Scale before squaring when the squared length might underflow.
    let scaled = vector.map(|component| component / scale);
    scale * dot(scaled, scaled).sqrt()
}

pub(super) fn unit(vector: Vector) -> Option<Vector> {
    let magnitude = length(vector);
    (magnitude > 0.0).then(|| vector.map(|component| component / magnitude))
}

pub(super) fn triangle_normal(edge_a: Vector, edge_b: Vector) -> Option<Normal> {
    let scale_a = max_abs(edge_a);
    let scale_b = max_abs(edge_b);
    if scale_a == 0.0 || scale_b == 0.0 {
        return None;
    }
    let normal = cross(
        edge_a.map(|component| component / scale_a),
        edge_b.map(|component| component / scale_b),
    );
    let magnitude = length(normal);
    // A nearly cancelled cross product cannot supply a reliable culling plane.
    (magnitude > 1e-8).then(|| Normal {
        direction: normal.map(|component| component / magnitude),
        // Each scaled edge component has magnitude at most one. The absolute error of
        // the cross product is O(epsilon), amplified by its reciprocal length here.
        error: 128.0 * f64::EPSILON / magnitude,
    })
}
