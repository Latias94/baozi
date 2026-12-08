use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::sync::Arc;

use super::{
    Evaluated, Evaluator, Placement, Shape,
    evaluate::{group, polygon},
};
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{DiagnosticSeverity, ModelDiagnostic, ModelError, ModelErrorKind};
use crate::material::{MaterialSlotId, TagInterner};
use crate::math::{
    IDENTITY, Vec3D, add, cross, dot, is_finite, length, mul_scalar, normalize, position_key, sub,
};
use crate::mesh::{Face, PolyMesh};
use crate::physics::convex::{convex_decomposition, convex_hull};
use crate::recipe::CollisionProxyKind;
use crate::socket::Aabb64;

mod source;
mod surface_material;

use source::{ProxyLeaf, ProxySource, SourceMaterial, search_cost};

impl Evaluator<'_, '_> {
    pub(super) fn convex_proxy(
        &mut self,
        name: &str,
        source: &Evaluated,
        kind: CollisionProxyKind,
        margin: f64,
    ) -> Result<Evaluated, ModelError> {
        match kind {
            CollisionProxyKind::ConvexHull { max_vertices } => {
                let mut input = ProxySource::new(false, &mut self.ledger, self.control);
                input.value(source, &IDENTITY, None, 1)?;
                if input.heterogeneous_friction(&self.scene)? {
                    self.diagnostics.push(ModelDiagnostic {
                        code: "physics.heterogeneous_friction_hull".into(),
                        severity: DiagnosticSeverity::Warning,
                        message: "source friction differs by more than 0.15 across materials; use convex_decomposition to retain the contact materials".into(),
                        node: Some(name.into()),
                    });
                }
                let material = input.preferred_material(&mut self.scene)?;
                let mut hull =
                    proxy_hull(&input.positions, max_vertices, input.ledger, input.control)?;
                pad_hull(&mut hull, margin, input.ledger, input.control)?;
                if self.options.validate_f32_export_precision
                    && !stable_hull(&hull, input.ledger, input.control)?
                {
                    hull = round_hull(&hull, input.ledger, input.control)?;
                }
                Ok(polygon(deliver(
                    hull,
                    material,
                    0.0,
                    input.ledger,
                    input.control,
                )?))
            }
            CollisionProxyKind::ConvexDecomposition {
                max_hulls,
                max_concavity,
                resolution,
            } => {
                let leaves = ProxyLeaf::collect(source, max_hulls, &mut self.ledger, self.control)?;
                let caps = allocate_hulls(&leaves, max_hulls);
                let mut placements = Vec::new();
                for (leaf, cap) in leaves.into_iter().zip(caps) {
                    let mut input = ProxySource::new(true, &mut self.ledger, self.control);
                    input.value(leaf.value, &leaf.parent, leaf.material, leaf.depth)?;
                    decompose(
                        input,
                        &mut self.scene,
                        &mut placements,
                        [cap, resolution],
                        max_concavity,
                        margin,
                    )?;
                }
                Ok(group(placements))
            }
            _ => unreachable!("only convex proxy kinds reach this evaluator"),
        }
    }
}

fn allocate_hulls(leaves: &[ProxyLeaf<'_>], cap: u32) -> Vec<u32> {
    // Each child needs at least one hull. Divide the remainder by triangle count,
    // which approximates the amount of geometry each decomposition has to resolve.
    let extra = u128::from(cap) - leaves.len() as u128;
    let total: u128 = leaves.iter().map(|leaf| leaf.weight as u128).sum();
    let mut caps = Vec::with_capacity(leaves.len());
    let mut remainders = Vec::with_capacity(leaves.len());
    for (index, leaf) in leaves.iter().enumerate() {
        let weighted = extra * leaf.weight as u128;
        caps.push(1 + (weighted / total) as u32);
        remainders.push((std::cmp::Reverse(weighted % total), index));
    }
    let remaining = cap - caps.iter().sum::<u32>();
    remainders.sort_unstable();
    for (_, index) in remainders.into_iter().take(remaining as usize) {
        caps[index] += 1;
    }
    caps
}

fn decompose(
    mut input: ProxySource<'_, '_, '_>,
    scene: &mut baozi_core::Scene,
    placements: &mut Vec<Placement>,
    [cap, resolution]: [u32; 2],
    max_concavity: f64,
    margin: f64,
) -> Result<(), ModelError> {
    let source = PolyMesh::new_with_control(
        std::mem::take(&mut input.positions),
        std::mem::take(&mut input.faces),
        TagInterner::default(),
        input.control,
    )?;
    let hulls = convex_decomposition(
        &source,
        cap,
        max_concavity,
        resolution,
        input.ledger,
        input.control,
    )?;
    input.ledger.charge_instances(hulls.len())?;
    input
        .ledger
        .charge_buffer(hulls.len(), size_of::<Evaluated>())?;
    reserve(placements, hulls.len(), input.ledger)?;
    let mut slots = BTreeMap::new();
    for hull in hulls {
        let key = surface_material::dominant(
            &source,
            &input.face_materials,
            &hull,
            input.ledger,
            input.control,
        )?;
        let material = match slots.entry(key) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                input
                    .ledger
                    .charge_memory(size_of::<(Option<SourceMaterial>, MaterialSlotId)>() + 32)?;
                *entry.insert(match key {
                    Some(key) => input.resolve_material(scene, key)?,
                    None => input.preferred_material(scene)?,
                })
            }
        };
        let hull = deliver(hull, material, margin, input.ledger, input.control)?;
        placements.push(Placement::implicit(Arc::new(polygon(hull)), IDENTITY));
    }
    Ok(())
}

fn reserve<T>(
    buffer: &mut Vec<T>,
    additional: usize,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    let needed = buffer.len().checked_add(additional).ok_or_else(overflow)?;
    if needed > buffer.capacity() {
        let capacity = needed.max(buffer.capacity().saturating_mul(2)).max(4);
        ledger.charge_buffer(capacity - buffer.capacity(), size_of::<T>())?;
        ledger.charge_work(buffer.len())?;
        buffer
            .try_reserve_exact(capacity - buffer.len())
            .map_err(|_| overflow())?;
    }
    Ok(())
}

fn proxy_hull(
    points: &[Vec3D],
    cap: Option<u32>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    let original = match convex_hull(points, cap, ledger, control) {
        Err(error) if error.kind == ModelErrorKind::InvalidRecipe => error,
        result => return result,
    };
    let Some(span) = source_span(points, ledger, control)? else {
        return Err(original);
    };
    // Subtracting the hull frame's center can merge near-coincident points
    // in its floating-point ranking frame. Snap the input for a second build,
    // then enclose the original points with a verified outward offset.
    let step = lattice_step(span);
    if step == 0.0 {
        return Err(original);
    }
    ledger.charge_buffer(points.len(), size_of::<Vec3D>())?;
    ledger.charge_work(points.len())?;
    let mut snapped = Vec::with_capacity(points.len());
    let mut error: f64 = 0.0;
    for &point in points {
        control.check()?;
        let rounded = snap(point, step);
        error = error.max(length(sub(rounded, point)));
        snapped.push(rounded);
    }
    let mut hull = match convex_hull(&snapped, cap, ledger, control) {
        Ok(hull) => hull,
        Err(error) if error.kind != ModelErrorKind::InvalidRecipe => return Err(error),
        Err(_) => return Err(original),
    };
    pad_hull(&mut hull, error + step, ledger, control)?;
    if !encloses(&hull, points, ledger, control)? {
        return Err(original);
    }
    Ok(hull)
}

// Use a well-separated line and its farthest noncollinear point. The final
// sidedness test uses original coordinates so an actually planar source
// cannot acquire volume from the recovery grid.
fn source_span(
    points: &[Vec3D],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<f64>, ModelError> {
    let Some(&first) = points.first() else {
        return Ok(None);
    };
    let mut low = [first; 3];
    let mut high = [first; 3];
    ledger.charge_work(product(3, points.len())?)?;
    for &point in points {
        control.check()?;
        if !is_finite(point) {
            return Ok(None);
        }
        for axis in 0..3 {
            if point[axis] < low[axis][axis] {
                low[axis] = point;
            }
            if point[axis] > high[axis][axis] {
                high[axis] = point;
            }
        }
    }
    let spans = std::array::from_fn::<_, 3, _>(|i| high[i][i] - low[i][i]);
    let axis = (0..3)
        .max_by(|&a, &b| spans[a].total_cmp(&spans[b]))
        .expect("three axes");
    let span = spans[axis];
    if !(span.is_finite() && span > 0.0) {
        return Ok(None);
    }
    let [a, b] = [low[axis], high[axis]];
    let line = sub(b, a).map(|x| x / span);
    let mut best = None;
    for &c in points {
        control.check()?;
        let score = length(cross(line, sub(c, a).map(|x| x / span)));
        if best.is_none_or(|(prior, _)| score > prior)
            && PolyMesh::sweep_projection([a, b, c]).is_some()
        {
            best = Some((score, [a, b, c]));
        }
    }
    if let Some((_, plane)) = best {
        for &d in points {
            control.check()?;
            if !PolyMesh::sweep_orientation(plane, d).is_eq() {
                return Ok(Some(span));
            }
        }
    }
    Ok(None)
}

fn lattice_step(scale: f64) -> f64 {
    2.0_f64.powi(scale.log2().floor() as i32 - 21)
}

fn snap(point: Vec3D, step: f64) -> Vec3D {
    point.map(|v| (v / step).round() * step)
}

fn triangle(hull: &PolyMesh, face: &Face) -> [Vec3D; 3] {
    std::array::from_fn(|i| hull.positions[face.corners[i].vertex.0 as usize])
}

fn encloses(
    hull: &PolyMesh,
    points: &[Vec3D],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    ledger.charge_work(product(hull.faces.len(), points.len())?)?;
    for face in &hull.faces {
        let plane = triangle(hull, face);
        for &point in points {
            control.check()?;
            if PolyMesh::sweep_orientation(plane, point).is_gt() {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn stable_hull(
    hull: &PolyMesh,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    let rounded = |point: Vec3D| point.map(|v| f64::from(v as f32));
    let count = hull.positions.len();
    ledger.charge_buffer(count, size_of::<[u64; 3]>() + 32)?;
    ledger.charge_work(product(count, search_cost(count))? + hull.faces.len())?;
    let mut vertices = BTreeSet::new();
    for &point in &hull.positions {
        control.check()?;
        let point = rounded(point);
        if !(is_finite(point) && vertices.insert(position_key(point))) {
            return Ok(false);
        }
    }
    let normal = |[a, b, c]: [Vec3D; 3]| normalize(cross(sub(b, a), sub(c, a)));
    for face in &hull.faces {
        control.check()?;
        let points = triangle(hull, face);
        if normal(points)
            .zip(normal(points.map(rounded)))
            .is_none_or(|(a, b)| dot(a, b) <= 0.0)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn round_hull(
    hull: &PolyMesh,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    ledger.charge_work(hull.positions.len())?;
    let mut bounds = Aabb64::from_point(hull.positions[0]);
    for &point in &hull.positions {
        control.check()?;
        bounds.expand(point);
    }
    let scale = bounds
        .min
        .into_iter()
        .chain(bounds.max)
        .map(f64::abs)
        .fold(0.0, f64::max);
    let step = lattice_step(scale).max(f64::from(f32::from_bits(1)));
    // A snapped vertex moves by at most half a grid cell per axis. Give every
    // support plane more clearance than that before rebuilding the hull. The
    // rebuild uses at most one point per old vertex, so the cap still holds.
    let (origin, center, factor) = padding(hull, 2.0 * step, ledger, control)?;
    ledger.charge_buffer(hull.positions.len(), size_of::<Vec3D>())?;
    let mut points = Vec::with_capacity(hull.positions.len());
    for &point in &hull.positions {
        control.check()?;
        let point = add(point, mul_scalar(sub(sub(point, origin), center), factor));
        points.push(snap(point, step).map(|v| f64::from(v as f32)));
    }
    let rounded = convex_hull(&points, None, ledger, control)?;
    if !encloses(&rounded, &hull.positions, ledger, control)? {
        return Err(ModelError::new(
            ModelErrorKind::PrecisionCollapse,
            "f32 convex proxy would cut into its source hull",
        ));
    }
    Ok(rounded)
}

fn deliver(
    mut hull: PolyMesh,
    material: MaterialSlotId,
    margin: f64,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    ledger.charge_work(hull.faces.len())?;
    for face in &mut hull.faces {
        control.check()?;
        face.meta.material = material;
    }
    pad_hull(&mut hull, margin, ledger, control)?;
    Ok(hull)
}

fn pad_hull(
    hull: &mut PolyMesh,
    margin: f64,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    if margin == 0.0 {
        return Ok(());
    }
    let (origin, center, factor) = padding(hull, margin, ledger, control)?;
    for point in &mut hull.positions {
        control.check()?;
        *point = add(*point, mul_scalar(sub(sub(*point, origin), center), factor));
        if !is_finite(*point) {
            return Err(invalid("convex proxy padding produced a non-finite vertex"));
        }
    }
    hull.validate_surface_mesh_with_control(ledger, control)?;
    Ok(())
}

fn padding(
    hull: &PolyMesh,
    margin: f64,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(Vec3D, Vec3D, f64), ModelError> {
    ledger.charge_work(
        hull.positions
            .len()
            .saturating_mul(2)
            .saturating_add(hull.faces.len()),
    )?;
    let origin = hull.positions[0];
    let mut center = [0.0; 3];
    for &point in &hull.positions {
        control.check()?;
        center = add(
            center,
            mul_scalar(sub(point, origin), 1.0 / hull.positions.len() as f64),
        );
    }
    // Moving all support planes out by scaling about an interior point gives
    // every plane at least the requested margin while preserving the vertex cap.
    let mut radius = f64::INFINITY;
    for face in &hull.faces {
        control.check()?;
        let [a, b, c] = triangle(hull, face).map(|p| sub(p, origin));
        let normal = normalize(cross(sub(b, a), sub(c, a)))
            .ok_or_else(|| invalid("cannot pad a degenerate convex hull"))?;
        radius = radius.min(dot(normal, sub(a, center)));
    }
    let factor = margin / radius;
    if !factor.is_finite() || radius <= 0.0 {
        return Err(invalid(
            "convex proxy padding exceeds the available precision",
        ));
    }
    Ok((origin, center, factor))
}

fn invalid(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
