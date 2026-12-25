use baozi_core::{Mat4, NodeId, Scene, Vec3, vrm::VrmCollider};

use crate::EvalError;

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
    bone_len: f32,
    hit_radius: f32,
    collider: WorldCollider,
    live_dir: Vec3,
    fallback_up: Vec3,
    length_eps: f32,
) -> Option<Vec3> {
    let head = head_pos.to_array().map(f64::from);
    let pos = tail.to_array().map(f64::from);
    let len = f64::from(bone_len);
    let hit = f64::from(hit_radius);
    let eps = f64::from(length_eps);
    let live = live_dir.to_array().map(f64::from);
    let up = fallback_up.to_array().map(f64::from);

    let resolved = match collider {
        WorldCollider::Plane { point, normal } => {
            let signed_dist = dot3(sub3(pos, point), normal);
            if signed_dist >= hit {
                return None;
            }
            let head_signed = dot3(sub3(head, point), normal);
            let min_delta = hit - head_signed;
            if min_delta >= len {
                add3(head, scale3(normal, len))
            } else if min_delta <= -len {
                return None;
            } else {
                let r_tan = (len * len - min_delta * min_delta).max(0.0).sqrt();
                let tan_dir = tangent_direction(sub3(pos, head), normal, live, up, eps);
                add3(
                    add3(head, scale3(normal, min_delta)),
                    scale3(tan_dir, r_tan),
                )
            }
        }
        WorldCollider::Sphere {
            center,
            radius,
            inside,
        } => resolve_point_collider(head, pos, len, hit, center, radius, inside, live, up, eps)?,
        WorldCollider::Capsule {
            head: cap_a,
            tail: cap_b,
            radius,
            inside,
        } => {
            let ab = sub3(cap_b, cap_a);
            let ab_len = norm3(ab);
            let mut closest = if ab_len > eps {
                let ab_unit = scale3(ab, 1.0 / ab_len);
                let t = (dot3(sub3(pos, cap_a), ab_unit) / ab_len).clamp(0.0, 1.0);
                add3(cap_a, scale3(ab, t))
            } else {
                cap_a
            };
            if inside {
                let max_dist = (radius - hit).max(0.0);
                if norm3(sub3(pos, closest)) <= max_dist {
                    return None;
                }
                if norm3(sub3(closest, head)) <= eps && ab_len > eps {
                    let da = norm3(sub3(cap_a, head));
                    let db = norm3(sub3(cap_b, head));
                    closest = if db >= da { cap_b } else { cap_a };
                }
            }
            resolve_point_collider(head, pos, len, hit, closest, radius, inside, live, up, eps)?
        }
        WorldCollider::Degenerate => return None,
    };

    let out = Vec3::from_array(resolved.map(|v| v as f32));
    out.is_finite().then_some(out)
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
    fallback_up: [f64; 3],
    eps: f64,
) -> Option<[f64; 3]> {
    let delta = sub3(pos, closest);
    let dist = norm3(delta);
    if inside {
        let max_dist = (radius - hit_radius).max(0.0);
        if dist <= max_dist {
            return None;
        }
        let to_center = sub3(closest, head);
        let d = norm3(to_center);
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
        let tan_dir = tangent_direction(sub3(pos, head), axis, live_dir, fallback_up, eps);
        return Some(add3(
            add3(head, scale3(axis, along)),
            scale3(tan_dir, r_tan),
        ));
    }

    let min_dist = hit_radius + radius;
    if dist >= min_dist {
        return None;
    }
    let normal = if dist > eps {
        scale3(delta, 1.0 / dist)
    } else {
        fallback_up
    };
    Some(add3(closest, scale3(normal, min_dist)))
}

fn tangent_direction(
    rel: [f64; 3],
    axis: [f64; 3],
    live_dir: [f64; 3],
    fallback_up: [f64; 3],
    eps: f64,
) -> [f64; 3] {
    for candidate in [rel, live_dir, fallback_up] {
        let proj = sub3(candidate, scale3(axis, dot3(candidate, axis)));
        let len = norm3(proj);
        if len > eps && len.is_finite() {
            return scale3(proj, 1.0 / len);
        }
    }
    let abs = axis.map(f64::abs);
    let basis = if abs[0] <= abs[1] && abs[0] <= abs[2] {
        [1.0, 0.0, 0.0]
    } else if abs[1] <= abs[2] {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let ortho = cross3(axis, basis);
    let len = norm3(ortho);
    if len > 0.0 && len.is_finite() {
        scale3(ortho, 1.0 / len)
    } else {
        [1.0, 0.0, 0.0]
    }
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

fn cross3([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> [f64; 3] {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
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
