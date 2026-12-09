use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{Evaluated, PlacementPath, Shape, unknown};
use crate::budget::ModelLedger;
use crate::csg::{BooleanOp, CsgControl};
use crate::error::ModelError;
use crate::recipe::{InstanceNode, NodeDef, Recipe};

pub(crate) fn validate(
    recipe: &Recipe,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    control.check()?;
    let mut graph = Graph::new(recipe, ledger, control, None)?;
    for name in recipe.defs.keys() {
        graph.visit(name)?;
    }
    graph.placements(&recipe.roots, None, None)
}

pub(super) fn placed_uses<'recipe>(
    recipe: &'recipe Recipe,
    evaluated: &BTreeMap<Arc<str>, Arc<Evaluated>>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<BTreeSet<&'recipe str>, ModelError> {
    let mut graph = Graph::new(recipe, ledger, control, Some(evaluated))?;
    graph.placements(&recipe.roots, None, None)?;
    Ok(graph.visited)
}

struct Graph<'recipe, 'ledger, 'control> {
    recipe: &'recipe Recipe,
    ledger: &'ledger mut ModelLedger,
    control: CsgControl<'control>,
    visited: BTreeSet<&'recipe str>,
    evaluated: Option<&'ledger BTreeMap<Arc<str>, Arc<Evaluated>>>,
}

impl<'recipe, 'ledger, 'control> Graph<'recipe, 'ledger, 'control> {
    fn new(
        recipe: &'recipe Recipe,
        ledger: &'ledger mut ModelLedger,
        control: CsgControl<'control>,
        evaluated: Option<&'ledger BTreeMap<Arc<str>, Arc<Evaluated>>>,
    ) -> Result<Self, ModelError> {
        ledger.charge_buffer(recipe.defs.len(), 4 * size_of::<&str>())?;
        Ok(Self {
            recipe,
            ledger,
            control,
            visited: BTreeSet::new(),
            evaluated,
        })
    }

    fn visit(&mut self, name: &'recipe str) -> Result<(), ModelError> {
        self.control.check()?;
        if self.visited.contains(name) {
            return Ok(());
        }
        let node = self
            .recipe
            .defs
            .get(name)
            .ok_or_else(|| unknown("definition", name))?;
        self.ledger
            .enter_node(name)
            .map_err(|error| error.at_definition(name))?;
        let result = self.dependencies(name, node);
        self.ledger.exit_node();
        result.map_err(|error| error.at_definition(name))?;
        self.visited.insert(name);
        Ok(())
    }

    fn dependencies(
        &mut self,
        name: &'recipe str,
        node: &'recipe NodeDef,
    ) -> Result<(), ModelError> {
        match node {
            NodeDef::Transform { source, .. }
            | NodeDef::Mirror { source, .. }
            | NodeDef::Shell { source, .. }
            | NodeDef::InsetFaces { source, .. }
            | NodeDef::ExtrudeFaces { source, .. }
            | NodeDef::FaceFeature { source, .. }
            | NodeDef::Deform { source, .. }
            | NodeDef::LatticeDeform { source, .. }
            | NodeDef::BevelEdges { source, .. }
            | NodeDef::Subdivide { source, .. }
            | NodeDef::PaintMaterial { source, .. }
            | NodeDef::TagFaces { source, .. }
            | NodeDef::AsOrigin { source, .. }
            | NodeDef::AutoUv { source, .. }
            | NodeDef::BakeSurfaceMaps { source, .. }
            | NodeDef::ProjectDecal { source, .. }
            | NodeDef::ArrayLinear { source, .. }
            | NodeDef::ArrayRadial { source, .. }
            | NodeDef::ConditionExternal { source, .. }
            | NodeDef::FitBounds { source, .. }
            | NodeDef::DefineSockets { source, .. } => self.visit(source),
            NodeDef::TransferNormals { source, mode, .. } => {
                self.visit(source)?;
                if let crate::NormalTransferMode::FromSurface { proxy } = mode {
                    self.visit(proxy)?;
                }
                Ok(())
            }
            NodeDef::CollisionProxy { source, kind, .. } => {
                kind.validate()?;
                self.visit(source)
            }
            NodeDef::Boolean { .. }
                if self
                    .evaluated
                    .and_then(|memo| memo.get(name))
                    .is_some_and(|value| matches!(value.shape, Shape::Solid(_))) =>
            {
                Ok(())
            }
            // Group cuts retain the target's placement hierarchy.
            NodeDef::Boolean {
                op: BooleanOp::Difference | BooleanOp::Intersection,
                left,
                ..
            } if self.evaluated.is_some() => self.visit(left),
            NodeDef::Boolean { left, right, .. }
            | NodeDef::Align {
                source: left,
                target: right,
                ..
            }
            | NodeDef::PlaceOnTop {
                target: left,
                child: right,
                ..
            }
            | NodeDef::AttachSocket {
                target: left,
                child: right,
                ..
            } => {
                self.visit(left)?;
                self.visit(right)
            }
            NodeDef::Group { children } => self.placements(children, Some(name), None),
            NodeDef::Box { .. }
            | NodeDef::ChamferedBox { .. }
            | NodeDef::Cylinder { .. }
            | NodeDef::Cone { .. }
            | NodeDef::Sphere { .. }
            | NodeDef::Capsule { .. }
            | NodeDef::Torus { .. }
            | NodeDef::Sweep { .. }
            | NodeDef::Loft { .. }
            | NodeDef::SkeletonHull { .. }
            | NodeDef::Extrude { .. }
            | NodeDef::Revolve { .. }
            | NodeDef::ExternalPart { .. }
            | NodeDef::ExternalSolid { .. } => Ok(()),
        }
    }

    fn placements(
        &mut self,
        placements: &'recipe [InstanceNode],
        group: Option<&str>,
        parent: Option<&PlacementPath<'_>>,
    ) -> Result<(), ModelError> {
        for (index, placement) in placements.iter().enumerate() {
            self.control.check()?;
            let path = PlacementPath {
                group,
                parent,
                index,
                has_source: placement.source.is_some(),
            };
            placement
                .validate_fields()
                .map_err(|error| path.attribute(placement, error))?;
            if placement.attach.is_some()
                && (parent.is_none_or(|parent| !parent.has_source) || placement.ground)
            {
                let error = ModelError::new(
                    crate::ModelErrorKind::InvalidRecipe,
                    "`attach` requires a parent placement with a source and cannot be combined with `ground`",
                );
                return Err(path.attribute(placement, error));
            }
            if let Some(source) = &placement.source {
                self.visit(source)
                    .map_err(|error| path.attribute(placement, error))?;
            }
            if let Some(collision) = &placement.collision {
                self.visit(collision)
                    .map_err(|error| path.attribute(placement, error))?;
            }
            self.placements(&placement.children, group, Some(&path))?;
        }
        Ok(())
    }
}
