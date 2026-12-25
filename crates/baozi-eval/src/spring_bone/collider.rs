use baozi_core::{Mat4, NodeId, Scene, Vec3, vrm::VrmCollider};

use crate::{EvalError, constraints::rotation::SceneBasis};

/// Dimensionless tolerance for unit direction comparisons (independent of scene length units).
const DIR_EPS: f64 = 1e-6;

#[derive(Debug, Clone, Copy)]
pub(super) struct ColliderSpec {
    pub(super) node: NodeId,
    shape: ColliderShapeSpec,
}

#[derive(Debug, Clone, Copy)]
enum ColliderShapeSpec {
    Sphere {
        offset: Vec3,
        radius: f32,
        inside: bool,
    },
    Capsule {
        offset: Vec3,
        tail: Vec3,
        radius: f32,
        inside: bool,
    },
    Plane {
        offset: Vec3,
        normal: Vec3,
    },
}

#[derive(Debug, Clone, Copy)]
pub(super) enum WorldCollider {
    Sphere {
        center: [f64; 3],
        radius: f64,
        inside: bool,
    },
    Capsule {
        head: [f64; 3],
        tail: [f64; 3],
        radius: f64,
        inside: bool,
    },
    Plane {
        point: [f64; 3],
        normal: [f64; 3],
    },
    Degenerate,
}

pub(super) fn parse_collider(
    scene: &Scene,
    collider: &VrmCollider,
) -> Result<ColliderSpec, EvalError> {
    if scene.node(collider.node).is_none() {
        return Err(EvalError::InvalidData(
            "VRM collider node index is out of range",
        ));
    }
    let shape = match (
        &collider.shape.sphere,
        &collider.shape.capsule,
        &collider.shape.plane,
    ) {
        (Some(sphere), None, None) => {
            check_finite_vec(sphere.offset, "VRM collider offset")?;
            check_nonneg_finite(sphere.radius, "VRM collider radius")?;
            ColliderShapeSpec::Sphere {
                offset: Vec3::from(sphere.offset),
                radius: sphere.radius,
                inside: sphere.inside,
            }
        }
        (None, Some(capsule), None) => {
            check_finite_vec(capsule.offset, "VRM collider offset")?;
            check_finite_vec(capsule.tail, "VRM collider tail")?;
            check_nonneg_finite(capsule.radius, "VRM collider radius")?;
            ColliderShapeSpec::Capsule {
                offset: Vec3::from(capsule.offset),
                tail: Vec3::from(capsule.tail),
                radius: capsule.radius,
                inside: capsule.inside,
            }
        }
        (None, None, Some(plane)) => {
            check_finite_vec(plane.offset, "VRM collider offset")?;
            check_finite_vec(plane.normal, "VRM collider normal")?;
            let peak = plane
                .normal
                .into_iter()
                .map(|v| f64::from(v).abs())
                .fold(0.0_f64, f64::max);
            if peak == 0.0 || !peak.is_finite() {
                return Err(EvalError::InvalidData(
                    "VRM plane collider normal must be nonzero",
                ));
            }
            ColliderShapeSpec::Plane {
                offset: Vec3::from(plane.offset),
                normal: Vec3::from(plane.normal),
            }
        }
        _ => {
            return Err(EvalError::InvalidData(
                "VRM collider must have exactly one sphere, capsule, or plane shape",
            ));
        }
    };
    Ok(ColliderSpec {
        node: collider.node,
        shape,
    })
}

pub(super) fn eval_world_collider(
    spec: &ColliderSpec,
    world: Mat4,
) -> Result<WorldCollider, EvalError> {
    let collider = match spec.shape {
        ColliderShapeSpec::Sphere {
            offset,
            radius,
            inside,
        } => {
            let scale = conservative_radius_scale(world, inside)?;
            let center = world.transform_point3_f64(offset.to_array().map(f64::from));
            let scaled_radius = f64::from(radius) * scale;
            if !center.into_iter().all(f64::is_finite) || !scaled_radius.is_finite() {
                return Err(EvalError::NonFinite("VRM collider transform"));
            }
            WorldCollider::Sphere {
                center,
                radius: scaled_radius,
                inside,
            }
        }
        ColliderShapeSpec::Capsule {
            offset,
            tail,
            radius,
            inside,
        } => {
            let scale = conservative_radius_scale(world, inside)?;
            let head = world.transform_point3_f64(offset.to_array().map(f64::from));
            let end = world.transform_point3_f64(tail.to_array().map(f64::from));
            let scaled_radius = f64::from(radius) * scale;
            if !head.into_iter().chain(end).all(f64::is_finite) || !scaled_radius.is_finite() {
                return Err(EvalError::NonFinite("VRM collider transform"));
            }
            WorldCollider::Capsule {
                head,
                tail: end,
                radius: scaled_radius,
                inside,
            }
        }
        ColliderShapeSpec::Plane { offset, normal } => {
            let point = world.transform_point3_f64(offset.to_array().map(f64::from));
            if !point.into_iter().all(f64::is_finite) {
                return Err(EvalError::NonFinite("VRM plane collider transform"));
            }
            let Some(world_normal) = world.transform_normal_f64(normal.to_array().map(f64::from))
            else {
                return Ok(WorldCollider::Degenerate);
            };
            if !world_normal.into_iter().all(f64::is_finite) {
                return Err(EvalError::NonFinite("VRM plane collider normal"));
            }
            WorldCollider::Plane {
                point,
                normal: world_normal,
            }
        }
    };
    Ok(collider)
}

/// Resolves one collider against a spring tail constrained to lie on the bone-length sphere
/// `||p - head_pos|| = bone_len`.
///
/// All intermediate distances and projections run in `f64` to avoid `f32` square overflow,
/// and plane / inside-volume contacts solve the exact bone-sphere intersection so collinear
/// configurations never oscillate back into penetration.
#[allow(clippy::too_many_arguments)]
pub(super) fn push_out_of_collider(
    head_pos: Vec3,
    tail: Vec3,
    parent_world: Mat4,
    local_len: f32,
    bone_len: f32,
    hit_radius: f32,
    collider: WorldCollider,
    live_dir: Vec3,
    basis: SceneBasis,
    length_eps: f32,
) -> Option<Vec3> {
    let head = head_pos.to_array().map(f64::from);
    let pos = tail.to_array().map(f64::from);
    let len = f64::from(bone_len);
    let hit = f64::from(hit_radius);
    let eps = f64::from(length_eps);
    let live = live_dir.to_array().map(f64::from);
    let basis_axes = [
        basis.up.to_array().map(f64::from),
        basis.right.to_array().map(f64::from),
        basis.front.to_array().map(f64::from),
    ];

    let resolved = match collider {
        WorldCollider::Plane { point, normal } => {
            let signed_dist = dot3(sub3(pos, point), normal);
            if signed_dist >= hit {
                return None;
            }
            if let Some(ellipsoid_point) = resolve_plane_in_parent_space(
                head,
                pos,
                parent_world,
                f64::from(local_len),
                point,
                normal,
                hit,
                live,
                basis_axes,
                eps,
            ) {
                ellipsoid_point
            } else {
                let head_signed = dot3(sub3(head, point), normal);
                let min_delta = hit - head_signed;
                if min_delta >= len {
                    add3(head, scale3(normal, len))
                } else if min_delta <= -len {
                    return None;
                } else {
                    let r_tan = (len * len - min_delta * min_delta).max(0.0).sqrt();
                    let rel_dir = normalize_vec(sub3(pos, head), eps);
                    let tan_dir = tangent_direction(rel_dir, normal, live, basis_axes);
                    add3(
                        add3(head, scale3(normal, min_delta)),
                        scale3(tan_dir, r_tan),
                    )
                }
            }
        }
        WorldCollider::Sphere {
            center,
            radius,
            inside,
        } => resolve_point_collider(
            head, pos, len, hit, center, radius, inside, live, basis_axes, eps,
        )?,
        WorldCollider::Capsule {
            head: cap_a,
            tail: cap_b,
            radius,
            inside,
        } => {
            let ab = sub3(cap_b, cap_a);
            let ab_len = norm3(ab);
            let (t_proj, mut closest) = if ab_len > eps {
                let ab_unit = scale3(ab, 1.0 / ab_len);
                let t = (dot3(sub3(pos, cap_a), ab_unit) / ab_len).clamp(0.0, 1.0);
                (t, add3(cap_a, scale3(ab, t)))
            } else {
                (0.0, cap_a)
            };
            if inside {
                let max_dist = (radius - hit).max(0.0);
                if norm3(sub3(pos, closest)) <= max_dist {
                    return None;
                }
                if ab_len > eps {
                    let d = norm3(sub3(closest, head));
                    if d <= eps || (len - d).abs() >= max_dist {
                        closest = select_inside_capsule_axis_point(
                            head, pos, len, max_dist, cap_a, ab, t_proj, live, eps,
                        );
                    }
                }
            }
            resolve_point_collider(
                head, pos, len, hit, closest, radius, inside, live, basis_axes, eps,
            )?
        }
        WorldCollider::Degenerate => return None,
    };

    let out = Vec3::from_array(resolved.map(|v| v as f32));
    out.is_finite().then_some(out)
}

/// Solves a half-space plane constraint in parent local space whenever `parent_world` has
/// invertible non-uniform scale, where the bone tail moves on the exact sphere `||v|| = local_len`
/// and maps to an ellipsoid in world space.
#[allow(clippy::too_many_arguments)]
fn resolve_plane_in_parent_space(
    head: [f64; 3],
    pos: [f64; 3],
    parent_world: Mat4,
    local_len: f64,
    point: [f64; 3],
    normal: [f64; 3],
    hit: f64,
    live: [f64; 3],
    basis_axes: [[f64; 3]; 3],
    eps: f64,
) -> Option<[f64; 3]> {
    if !local_len.is_finite() || local_len <= eps {
        return None;
    }
    let cols = [0, 1, 2].map(|i| {
        let [x, y, z, _] = parent_world.columns[i];
        [f64::from(x), f64::from(y), f64::from(z)]
    });
    // Only engage the ellipsoid path when parent_world has non-uniform scale or shear.
    let lens = cols.map(norm3);
    let max_col = lens[0].max(lens[1]).max(lens[2]);
    let min_col = lens[0].min(lens[1]).min(lens[2]);
    let max_dot = dot3(cols[0], cols[1])
        .abs()
        .max(dot3(cols[0], cols[2]).abs())
        .max(dot3(cols[1], cols[2]).abs());
    let uniform_ortho = max_col > 0.0
        && (max_col - min_col) <= max_col * 1e-4
        && max_dot <= max_col * max_col * 1e-4;
    if uniform_ortho {
        return None;
    }
    let det = parent_world.determinant3x3_f64();
    if !det.is_finite() || det.abs() <= 1e-18 {
        return None;
    }
    let inv = parent_world.inverse()?;

    // World plane `dot(head + A * v - point, normal) >= hit` becomes
    // `dot(v, A^T * normal) >= hit - dot(head - point, normal)` in parent local space.
    let n_raw = [
        dot3(cols[0], normal),
        dot3(cols[1], normal),
        dot3(cols[2], normal),
    ];
    let n_len = norm3(n_raw);
    if !n_len.is_finite() || n_len <= 1e-18 {
        return None;
    }
    let n_local = scale3(n_raw, 1.0 / n_len);
    let head_signed = dot3(sub3(head, point), normal);
    let min_delta_local = (hit - head_signed) / n_len;

    let v_local = if min_delta_local >= local_len {
        scale3(n_local, local_len)
    } else if min_delta_local <= -local_len {
        return None;
    } else {
        let r_tan = (local_len * local_len - min_delta_local * min_delta_local)
            .max(0.0)
            .sqrt();
        let inv_vec = |w: [f64; 3]| {
            let v = inv.transform_vector3(Vec3::from_array(w.map(|c| c as f32)));
            normalize_vec(v.to_array().map(f64::from), DIR_EPS)
        };
        let rel_local = inv_vec(sub3(pos, head));
        let live_local = inv_vec(live).unwrap_or([0.0; 3]);
        let local_basis = basis_axes.map(|b| inv_vec(b).unwrap_or([0.0; 3]));
        let tan_local = tangent_direction(rel_local, n_local, live_local, local_basis);
        add3(scale3(n_local, min_delta_local), scale3(tan_local, r_tan))
    };
    let world_offset = [
        cols[0][0] * v_local[0] + cols[1][0] * v_local[1] + cols[2][0] * v_local[2],
        cols[0][1] * v_local[0] + cols[1][1] * v_local[1] + cols[2][1] * v_local[2],
        cols[0][2] * v_local[0] + cols[1][2] * v_local[1] + cols[2][2] * v_local[2],
    ];
    let world_pos = add3(head, world_offset);
    world_pos
        .into_iter()
        .all(f64::is_finite)
        .then_some(world_pos)
}

/// Finds a point `q(t) = cap_a + t * ab` (`t in [0, 1]`) on an inside capsule's axis that admits
/// a feasible intersection with the bone sphere `||p - head|| = bone_len`, preferring `t` closest
/// to `t_proj`. If no feasible point exists anywhere on the segment, picks the closest reachable
/// axis point toward the bone sphere.
#[allow(clippy::too_many_arguments)]
fn select_inside_capsule_axis_point(
    head: [f64; 3],
    pos: [f64; 3],
    bone_len: f64,
    max_dist: f64,
    cap_a: [f64; 3],
    ab: [f64; 3],
    t_proj: f64,
    live_dir: [f64; 3],
    eps: f64,
) -> [f64; 3] {
    let w = sub3(cap_a, head);
    let a = dot3(ab, ab);
    let b = 2.0 * dot3(w, ab);
    let c = dot3(w, w);
    let r_min = (bone_len - max_dist).max(0.0);
    let r_max = bone_len + max_dist;

    // Solve a*t^2 + b*t + c <= r_max^2 intersected with [0, 1].
    let upper_disc = b * b - 4.0 * a * (c - r_max * r_max);
    let mut intervals = [(0.0_f64, 0.0_f64); 2];
    let mut count = 0usize;
    if upper_disc >= 0.0 {
        let sqrt_u = upper_disc.sqrt();
        let lo = ((-b - sqrt_u) / (2.0 * a)).max(0.0);
        let hi = ((-b + sqrt_u) / (2.0 * a)).min(1.0);
        if lo <= hi {
            // Exclude a*t^2 + b*t + c < r_min^2 when r_min > 0.
            let lower_disc = if r_min > 0.0 {
                b * b - 4.0 * a * (c - r_min * r_min)
            } else {
                -1.0
            };
            if lower_disc > 0.0 {
                let sqrt_l = lower_disc.sqrt();
                let ex_lo = (-b - sqrt_l) / (2.0 * a);
                let ex_hi = (-b + sqrt_l) / (2.0 * a);
                let left_hi = hi.min(ex_lo);
                if lo <= left_hi {
                    intervals[count] = (lo, left_hi);
                    count += 1;
                }
                let right_lo = lo.max(ex_hi);
                if right_lo <= hi {
                    intervals[count] = (right_lo, hi);
                    count += 1;
                }
            } else {
                intervals[count] = (lo, hi);
                count += 1;
            }
        }
    }

    if count > 0 {
        let mut best_t = None::<f64>;
        let mut best_key = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for &(lo, hi) in &intervals[..count] {
            let cand_t = t_proj.clamp(lo, hi);
            let q = add3(cap_a, scale3(ab, cand_t));
            if norm3(sub3(q, head)) <= eps {
                continue;
            }
            let dt = (cand_t - t_proj).abs();
            let dp = norm3(sub3(q, pos));
            let align = dot3(sub3(q, head), live_dir);
            let better = dt + 1e-12 < best_key.0
                || ((dt - best_key.0).abs() <= 1e-12
                    && (dp + 1e-12 < best_key.1
                        || ((dp - best_key.1).abs() <= 1e-12 && align > best_key.2)));
            if better {
                best_key = (dt, dp, align);
                best_t = Some(cand_t);
            }
        }
        if let Some(t) = best_t {
            return add3(cap_a, scale3(ab, t));
        }
    }

    // No feasible intersection along the segment: pick the axis point closest in radial distance
    // to the bone sphere (preferring nonzero distance from head).
    let t_min_dist = (-b / (2.0 * a)).clamp(0.0, 1.0);
    let mut best_q = cap_a;
    let mut best_err = f64::INFINITY;
    for t in [0.0, 1.0, t_min_dist] {
        let q = add3(cap_a, scale3(ab, t));
        let d = norm3(sub3(q, head));
        if d <= eps {
            continue;
        }
        let err = (d - bone_len).abs();
        if err < best_err {
            best_err = err;
            best_q = q;
        }
    }
    best_q
}

#[allow(clippy::too_many_arguments)]
fn resolve_point_collider(
    head: [f64; 3],
    pos: [f64; 3],
    bone_len: f64,
    hit_radius: f64,
    closest: [f64; 3],
    radius: f64,
    inside: bool,
    live_dir: [f64; 3],
    basis_axes: [[f64; 3]; 3],
    eps: f64,
) -> Option<[f64; 3]> {
    let delta = sub3(pos, closest);
    let dist = norm3(delta);
    let to_center = sub3(closest, head);
    let d = norm3(to_center);

    if inside {
        let max_dist = (radius - hit_radius).max(0.0);
        if dist <= max_dist {
            return None;
        }
        if d <= eps {
            // Head coincides with collider center; every point on the bone sphere has equal
            // distance `bone_len` from `closest`.
            return None;
        }
        let axis = scale3(to_center, 1.0 / d);
        if (bone_len - d).abs() >= max_dist {
            return Some(add3(head, scale3(axis, bone_len)));
        }
        if bone_len + d <= max_dist {
            return None;
        }
        // Exact intersection circle of ||p - head|| = bone_len and ||p - closest|| = max_dist.
        let along = ((bone_len * bone_len + d * d - max_dist * max_dist) / (2.0 * d))
            .clamp(-bone_len, bone_len);
        let r_tan = (bone_len * bone_len - along * along).max(0.0).sqrt();
        let rel_dir = normalize_vec(sub3(pos, head), eps);
        let tan_dir = tangent_direction(rel_dir, axis, live_dir, basis_axes);
        return Some(add3(
            add3(head, scale3(axis, along)),
            scale3(tan_dir, r_tan),
        ));
    }

    let min_dist = hit_radius + radius;
    if dist >= min_dist {
        return None;
    }
    // Solve the exact bone-sphere / repulsion-sphere intersection when `closest != head`
    // so collinear configurations cannot bounce back into penetration after length projection.
    if d > eps {
        let axis = scale3(to_center, 1.0 / d);
        if bone_len + d <= min_dist {
            // Entire bone sphere lies inside the repulsion sphere: point directly away.
            return Some(add3(head, scale3(axis, -bone_len)));
        }
        if (bone_len - d).abs() < min_dist {
            let along = ((bone_len * bone_len + d * d - min_dist * min_dist) / (2.0 * d))
                .clamp(-bone_len, bone_len);
            let r_tan = (bone_len * bone_len - along * along).max(0.0).sqrt();
            let rel_dir = normalize_vec(sub3(pos, head), eps);
            let tan_dir = tangent_direction(rel_dir, axis, live_dir, basis_axes);
            return Some(add3(
                add3(head, scale3(axis, along)),
                scale3(tan_dir, r_tan),
            ));
        }
    }
    let normal = if dist > eps {
        scale3(delta, 1.0 / dist)
    } else {
        basis_axes[0]
    };
    Some(add3(closest, scale3(normal, min_dist)))
}

fn normalize_vec(v: [f64; 3], eps: f64) -> Option<[f64; 3]> {
    let len = norm3(v);
    (len > eps && len.is_finite()).then(|| scale3(v, 1.0 / len))
}

fn tangent_direction(
    rel_dir: Option<[f64; 3]>,
    axis: [f64; 3],
    live_dir: [f64; 3],
    basis_axes: [[f64; 3]; 3],
) -> [f64; 3] {
    let candidates = [
        rel_dir,
        normalize_vec(live_dir, DIR_EPS),
        normalize_vec(basis_axes[0], DIR_EPS),
        normalize_vec(basis_axes[1], DIR_EPS),
        normalize_vec(basis_axes[2], DIR_EPS),
    ];
    for candidate in candidates.into_iter().flatten() {
        let proj = sub3(candidate, scale3(axis, dot3(candidate, axis)));
        let len = norm3(proj);
        if len > DIR_EPS && len.is_finite() {
            return scale3(proj, 1.0 / len);
        }
    }
    [1.0, 0.0, 0.0]
}

/// Gershgorin singular-value bounds on `A^T A` in `f64`.
/// Containment (`inside == true`) uses the conservative lower bound on `sigma_min(A)`;
/// repulsion (`inside == false`) uses the conservative upper bound on `sigma_max(A)`.
fn conservative_radius_scale(matrix: Mat4, inside: bool) -> Result<f64, EvalError> {
    let cols = [0, 1, 2].map(|i| {
        let [x, y, z, _] = matrix.columns[i];
        [f64::from(x), f64::from(y), f64::from(z)]
    });
    let [x, y, z] = cols;
    let xx = dot3(x, x);
    let yy = dot3(y, y);
    let zz = dot3(z, z);
    let xy = dot3(x, y).abs();
    let xz = dot3(x, z).abs();
    let yz = dot3(y, z).abs();
    let k = if inside {
        (xx - xy - xz).min(yy - xy - yz).min(zz - xz - yz).max(0.0)
    } else {
        (xx + xy + xz).max(yy + xy + yz).max(zz + xz + yz)
    };
    let scale = k.sqrt();
    if !scale.is_finite() {
        return Err(EvalError::NonFinite("VRM collider scale"));
    }
    Ok(scale)
}

fn dot3([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> f64 {
    ax * bx + ay * by + az * bz
}

fn add3([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> [f64; 3] {
    [ax + bx, ay + by, az + bz]
}

fn sub3([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> [f64; 3] {
    [ax - bx, ay - by, az - bz]
}

fn scale3([x, y, z]: [f64; 3], factor: f64) -> [f64; 3] {
    [x * factor, y * factor, z * factor]
}

fn norm3(v: [f64; 3]) -> f64 {
    let peak = v.into_iter().map(f64::abs).fold(0.0_f64, f64::max);
    if peak == 0.0 || !peak.is_finite() {
        return peak;
    }
    let scaled = v.map(|c| c / peak);
    peak * dot3(scaled, scaled).sqrt()
}

fn check_finite_vec(vec: [f32; 3], label: &'static str) -> Result<(), EvalError> {
    if vec.into_iter().all(f32::is_finite) {
        Ok(())
    } else {
        Err(EvalError::NonFinite(label))
    }
}

fn check_nonneg_finite(value: f32, label: &'static str) -> Result<(), EvalError> {
    if !value.is_finite() {
        return Err(EvalError::NonFinite(label));
    }
    if value < 0.0 {
        return Err(EvalError::InvalidData(label));
    }
    Ok(())
}
