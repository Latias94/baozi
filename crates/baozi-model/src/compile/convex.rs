use std::sync::Arc;

use super::{
    Evaluated, Evaluator, Placement, Shape,
    evaluate::{group, polygon},
};
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::{extract_closed_solid_with_control, visit_external_positions};
use crate::material::{FaceMeta, TagInterner};
use crate::math::{
    IDENTITY, Mat4D, Vec3D, add, cross, det3, dot, is_finite, mul, mul_scalar, normalize, sub,
    transform_point,
};
use crate::mesh::{Corner, Face, FaceId, PolyMesh, VertId};
use crate::physics::convex::{convex_decomposition, convex_hull};
use crate::recipe::CollisionProxyKind;

impl Evaluator<'_, '_> {
    pub(super) fn convex_proxy(
        &mut self,
        source: &Evaluated,
        kind: CollisionProxyKind,
        margin: f64,
    ) -> Result<Evaluated, ModelError> {
        let mut input = ProxySource {
            positions: Vec::new(),
            faces: Vec::new(),
            needs_surface: matches!(kind, CollisionProxyKind::ConvexDecomposition { .. }),
            ledger: &mut self.ledger,
            control: self.control,
        };
        input.value(source, &IDENTITY, 1)?;
        match kind {
            CollisionProxyKind::ConvexHull { max_vertices } => {
                let hull =
                    convex_hull(&input.positions, max_vertices, input.ledger, input.control)?;
                Ok(polygon(pad(hull, margin, input.ledger, input.control)?))
            }
            CollisionProxyKind::ConvexDecomposition {
                max_hulls,
                max_concavity,
                resolution,
            } => {
                let source = PolyMesh::new_with_control(
                    input.positions,
                    input.faces,
                    TagInterner::default(),
                    input.control,
                )?;
                let hulls = convex_decomposition(
                    &source,
                    max_hulls,
                    max_concavity,
                    resolution,
                    input.ledger,
                    input.control,
                )?;
                input.ledger.charge_instances(hulls.len())?;
                input
                    .ledger
                    .charge_buffer(hulls.len(), size_of::<Placement>() + size_of::<Evaluated>())?;
                let placements = hulls
                    .into_iter()
                    .map(|hull| {
                        let hull = pad(hull, margin, input.ledger, input.control)?;
                        Ok(Placement::implicit(Arc::new(polygon(hull)), IDENTITY))
                    })
                    .collect::<Result<Vec<_>, ModelError>>()?;
                Ok(group(placements))
            }
            _ => unreachable!("only convex proxy kinds reach this evaluator"),
        }
    }
}

struct ProxySource<'ledger, 'control> {
    positions: Vec<Vec3D>,
    faces: Vec<Face>,
    needs_surface: bool,
    ledger: &'ledger mut ModelLedger,
    control: CsgControl<'control>,
}

impl ProxySource<'_, '_> {
    fn value(&mut self, value: &Evaluated, parent: &Mat4D, depth: usize) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.check_depth(depth)?;
        let matrix = mul(parent, &value.mat);
        match &value.shape {
            Shape::Polygon(mesh, (_, triangles)) => self.polygon(mesh, *triangles, &matrix),
            Shape::Group(children) => self.placements(children, &matrix, depth + 1),
            Shape::Solid(solid) if self.needs_surface => {
                let mesh = solid.to_poly_mesh(&IDENTITY, self.ledger, self.control)?;
                self.polygon(
                    &mesh,
                    mesh.half_edges().len() - 2 * mesh.faces.len(),
                    &matrix,
                )
            }
            Shape::Solid(solid) => {
                let count = product(solid.geometry_counts().1, 3)?;
                self.ledger.charge_geometry(count, 0)?;
                reserve(&mut self.positions, count, self.ledger)?;
                solid.visit_raw_triangles(&matrix, self.ledger, self.control, |points| {
                    self.positions.extend(points);
                })
            }
            Shape::External(external) if self.needs_surface => {
                let mesh = extract_closed_solid_with_control(
                    &external.scene,
                    None,
                    None,
                    self.ledger,
                    self.control,
                )?;
                self.polygon(
                    &mesh,
                    mesh.half_edges().len() - 2 * mesh.faces.len(),
                    &matrix,
                )
            }
            Shape::External(external) => visit_external_positions(
                &external.scene,
                &matrix,
                self.ledger,
                self.control,
                |point, ledger| {
                    if self.positions.len() == self.positions.capacity() {
                        reserve(&mut self.positions, 1, ledger)?;
                    }
                    self.positions.push(point);
                    Ok(())
                },
            ),
        }
    }

    fn placements(
        &mut self,
        children: &[Placement],
        parent: &Mat4D,
        depth: usize,
    ) -> Result<(), ModelError> {
        self.ledger.charge_instances(children.len())?;
        for child in children {
            let matrix = mul(parent, &child.mat);
            self.value(&child.value, &matrix, depth)?;
            self.placements(&child.children, &matrix, depth + 1)?;
        }
        Ok(())
    }

    fn polygon(
        &mut self,
        mesh: &PolyMesh,
        triangles: usize,
        matrix: &Mat4D,
    ) -> Result<(), ModelError> {
        let count = mesh.positions.len();
        self.ledger
            .charge_geometry(count, if self.needs_surface { triangles } else { 0 })?;
        self.ledger.charge_work(count)?;
        reserve(&mut self.positions, count, self.ledger)?;
        let base = self.positions.len();
        for &point in &mesh.positions {
            self.control.check()?;
            let point = transform_point(matrix, point);
            if !is_finite(point) {
                return Err(invalid(
                    "collision proxy source produced a non-finite vertex",
                ));
            }
            self.positions.push(point);
        }
        if !self.needs_surface {
            return Ok(());
        }
        reserve(&mut self.faces, triangles, self.ledger)?;
        self.ledger
            .charge_buffer(triangles, 3 * size_of::<Corner>() + 256)?;
        let reflected = det3(matrix) < 0.0;
        let base = u32::try_from(base).map_err(|_| overflow())?;
        u32::try_from(self.positions.len()).map_err(|_| overflow())?;
        for (index, face) in mesh.faces.iter().enumerate() {
            self.control.check()?;
            let corners = face.corners.len();
            let id = FaceId(u32::try_from(index).map_err(|_| overflow())?);
            self.ledger.charge_work(if mesh.has_tessellation(id) {
                corners
            } else {
                product(corners, corners)?
            })?;
            self.ledger.charge_buffer(corners, 256)?;
            for triangle in mesh.triangulate_face_with_control(id, self.control)? {
                self.control.check()?;
                let mut corners = triangle.map(|local| Corner {
                    vertex: VertId(base + face.corners[local].vertex.0),
                    uv0: [0.0; 2],
                });
                if reflected {
                    corners.swap(1, 2);
                }
                self.faces.push(Face {
                    corners: corners.to_vec(),
                    meta: FaceMeta::default(),
                });
            }
        }
        Ok(())
    }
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

fn pad(
    mut hull: PolyMesh,
    margin: f64,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    if margin == 0.0 {
        return Ok(hull);
    }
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
        let [a, b, c] =
            std::array::from_fn(|i| sub(hull.positions[face.corners[i].vertex.0 as usize], origin));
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
    for point in &mut hull.positions {
        control.check()?;
        *point = add(*point, mul_scalar(sub(sub(*point, origin), center), factor));
        if !is_finite(*point) {
            return Err(invalid("convex proxy padding produced a non-finite vertex"));
        }
    }
    hull.validate_surface_mesh_with_control(ledger, control)?;
    Ok(hull)
}

fn invalid(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
