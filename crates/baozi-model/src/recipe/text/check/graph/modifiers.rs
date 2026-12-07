use crate::budget::ModelBudget;
use crate::recipe::DecalPattern;

use super::*;

const EXTERNAL_SOLID_REQUIRED: &str = "Boolean and solid modifiers require a single closed solid; import the mesh with external_solid(...) instead of external_part(...)";

pub(in crate::recipe::text) fn refine_mesh_error(
    recipe: &Recipe,
    error: ModelError,
    budget: &ModelBudget,
    control: CsgControl<'_>,
) -> ModelError {
    if matches!(
        error.kind,
        ModelErrorKind::NonManifoldInput | ModelErrorKind::InvalidRecipe
    ) && let Some(name) = error.node.as_deref()
        && let Err(diagnostic) =
            Graph::new(recipe, &mut ModelLedger::new(budget), control).definition(name, 1)
        && diagnostic.message == EXTERNAL_SOLID_REQUIRED
    {
        diagnostic
    } else {
        error
    }
}

impl<'recipe> Graph<'recipe, '_, '_> {
    pub(super) fn boolean(
        &mut self,
        left: &'recipe str,
        right: &'recipe str,
        depth: usize,
    ) -> Result<Shape<'recipe>, ModelError> {
        let shapes = [
            self.definition(left, depth)?,
            self.definition(right, depth)?,
        ];
        if shapes.iter().any(|shape| shape.kind == ShapeKind::External) {
            return Err(ModelError::new(
                ModelErrorKind::NonManifoldInput,
                EXTERNAL_SOLID_REQUIRED,
            ));
        }
        if shapes.iter().any(|shape| !shape.is_mesh()) {
            return Err(ModelError::new(
                ModelErrorKind::NonManifoldInput,
                "boolean operands require single compiled solids",
            ));
        }
        Ok(Shape {
            kind: ShapeKind::Solid,
            ..Shape::POLYGON
        })
    }

    pub(super) fn polygon_modifier(
        &mut self,
        source: &'recipe str,
        depth: usize,
    ) -> Result<Shape<'recipe>, ModelError> {
        let shape = self.definition(source, depth)?;
        if shape.kind == ShapeKind::External {
            return Err(invalid(EXTERNAL_SOLID_REQUIRED));
        }
        if !shape.is_mesh() {
            return Err(invalid("modifier requires a closed polygon solid"));
        }
        Ok(Shape {
            kind: ShapeKind::Polygon,
            ..shape
        })
    }

    pub(super) fn validate_decal_text(&mut self, pattern: &DecalPattern) -> Result<(), ModelError> {
        let (DecalPattern::Text { text, .. } | DecalPattern::Badge { text, .. }) = pattern else {
            return Ok(());
        };
        for scalar in text.chars() {
            self.step()?;
            if !crate::ops::decal::supports_char(scalar) {
                return Err(invalid(format!(
                    "unsupported decal text character {scalar:?} (U+{:04X}). Supported characters are printable ASCII (U+0020–U+007E), Ω, μ, ±, °, ⌀, and ×",
                    u32::from(scalar),
                )));
            }
        }
        Ok(())
    }
}
