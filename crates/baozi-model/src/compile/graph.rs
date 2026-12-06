use std::collections::BTreeSet;

use super::unknown;
use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::recipe::{InstanceNode, NodeDef, Recipe};

pub(super) fn validate(
    recipe: &Recipe,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    ledger.charge_buffer(recipe.defs.len(), 4 * size_of::<&str>())?;
    let mut graph = Graph {
        recipe,
        ledger,
        control,
        visited: BTreeSet::new(),
    };
    for name in recipe.defs.keys() {
        graph.visit(name)?;
    }
    graph.placements(&recipe.roots, false)
}

struct Graph<'recipe, 'ledger, 'control> {
    recipe: &'recipe Recipe,
    ledger: &'ledger mut ModelLedger,
    control: CsgControl<'control>,
    visited: BTreeSet<&'recipe str>,
}

impl<'recipe> Graph<'recipe, '_, '_> {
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
        self.ledger.enter_node(name)?;
        let result = self.dependencies(node);
        self.ledger.exit_node();
        result.map_err(|error| error.at_node(name))?;
        self.visited.insert(name);
        Ok(())
    }

    fn dependencies(&mut self, node: &'recipe NodeDef) -> Result<(), ModelError> {
        match node {
            NodeDef::Transform { source, .. }
            | NodeDef::Mirror { source, .. }
            | NodeDef::Shell { source, .. }
            | NodeDef::Deform { source, .. }
            | NodeDef::BevelEdges { source, .. }
            | NodeDef::Subdivide { source, .. }
            | NodeDef::PaintMaterial { source, .. }
            | NodeDef::TagFaces { source, .. }
            | NodeDef::ArrayLinear { source, .. }
            | NodeDef::ArrayRadial { source, .. }
            | NodeDef::ConditionExternal { source, .. }
            | NodeDef::FitBounds { source, .. }
            | NodeDef::CollisionProxy { source, .. }
            | NodeDef::DefineSockets { source, .. } => self.visit(source),
            NodeDef::Boolean { left, right, .. }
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
            NodeDef::Group { children } => self.placements(children, false),
            NodeDef::Box { .. }
            | NodeDef::ChamferedBox { .. }
            | NodeDef::Cylinder { .. }
            | NodeDef::Cone { .. }
            | NodeDef::Sphere { .. }
            | NodeDef::Capsule { .. }
            | NodeDef::Torus { .. }
            | NodeDef::Sweep { .. }
            | NodeDef::Loft { .. }
            | NodeDef::Extrude { .. }
            | NodeDef::Revolve { .. }
            | NodeDef::ExternalPart { .. }
            | NodeDef::ExternalSolid { .. } => Ok(()),
        }
    }

    fn placements(
        &mut self,
        placements: &'recipe [InstanceNode],
        has_parent: bool,
    ) -> Result<(), ModelError> {
        for placement in placements {
            if placement.attach.is_some() && (!has_parent || placement.ground) {
                return Err(ModelError::new(
                    crate::ModelErrorKind::InvalidRecipe,
                    "`attach` requires a parent placement and cannot be combined with `ground`",
                )
                .at_node(placement.name.as_deref().unwrap_or(&placement.source)));
            }
            self.visit(&placement.source).map_err(|error| {
                error.at_node(placement.name.as_deref().unwrap_or(&placement.source))
            })?;
            self.placements(&placement.children, true)?;
        }
        Ok(())
    }
}
