use super::{Evaluated, Evaluator, Placement, Shape};
use crate::budget::product;
use crate::error::ModelError;
use crate::external::transformed_external_scene_bounds;
use crate::math::{Mat4D, is_finite, mul, transform_point};
use crate::socket::Aabb64;

impl Evaluator<'_, '_> {
    pub(super) fn placed_bounds(
        &mut self,
        value: &Evaluated,
        children: &[Placement],
        placement: &Mat4D,
        depth: usize,
    ) -> Result<Option<Aabb64>, ModelError> {
        let mut bounds = self.geometry_bounds(value, placement, depth)?;
        self.extend_with_children(&mut bounds, children, placement, depth + 1)?;
        Ok(bounds)
    }

    fn geometry_bounds(
        &mut self,
        value: &Evaluated,
        parent: &Mat4D,
        depth: usize,
    ) -> Result<Option<Aabb64>, ModelError> {
        self.control.check()?;
        self.ledger.check_depth(depth)?;
        let mat = mul(parent, &value.mat);
        match &value.shape {
            Shape::Polygon(mesh, _) => {
                self.ledger.charge_geometry(mesh.positions.len(), 0)?;
                self.ledger.charge_work(mesh.half_edges().len())?;
                let mut bounds = None;
                for (index, edge) in mesh.half_edges().iter().enumerate() {
                    if index.is_multiple_of(1024) {
                        self.control.check()?;
                    }
                    let point = transform_point(&mat, mesh.positions[edge.origin.0 as usize]);
                    if !is_finite(point) {
                        return Err(ModelError::singular_transform(
                            "placed geometry bounds exceed finite coordinates",
                        ));
                    }
                    bounds
                        .get_or_insert_with(|| Aabb64::from_point(point))
                        .expand(point);
                }
                Ok(bounds)
            }
            Shape::Solid(solid) => {
                let (vertices, triangles) = solid.geometry_counts();
                self.ledger.charge_geometry(vertices, 0)?;
                self.ledger.charge_work(product(triangles, 3)?)?;
                solid.transformed_bounds(&mat, self.control)
            }
            Shape::External(external) => transformed_external_scene_bounds(
                &external.scene,
                &mul(&mat, &self.external_basis()),
                &mut self.ledger,
                self.control,
            ),
            Shape::Group(children) => {
                let mut bounds = None;
                self.extend_with_children(&mut bounds, children, &mat, depth + 1)?;
                Ok(bounds)
            }
        }
    }

    fn extend_with_children(
        &mut self,
        bounds: &mut Option<Aabb64>,
        children: &[Placement],
        parent: &Mat4D,
        depth: usize,
    ) -> Result<(), ModelError> {
        self.ledger.charge_instances(children.len())?;
        for child in children {
            let mat = mul(parent, &child.mat);
            if let Some(child_bounds) =
                self.placed_bounds(&child.value, &child.children, &mat, depth)?
            {
                *bounds = Some(bounds.map_or(child_bounds, |bounds| bounds.union(&child_bounds)));
            }
        }
        Ok(())
    }
}
