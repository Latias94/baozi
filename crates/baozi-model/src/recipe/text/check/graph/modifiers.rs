use crate::budget::ModelBudget;
use crate::recipe::DecalPattern;

use super::*;

const EXTERNAL_SOLID_REQUIRED: &str = "Boolean and solid modifiers require a single closed solid; import the mesh with external_solid(...) instead of external_part(...)";
const GROUP_EXTERNAL_SOLID_REQUIRED: &str = "Boolean operand groups require closed solids in every member. Import the mesh with external_solid(...) instead of external_part(...)";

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
        && matches!(
            diagnostic.message.as_str(),
            EXTERNAL_SOLID_REQUIRED | GROUP_EXTERNAL_SOLID_REQUIRED
        )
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
        if let Some(shape) = shapes.iter().find(|shape| shape.contents.contains_external) {
            let message = if shape.kind == ShapeKind::External {
                EXTERNAL_SOLID_REQUIRED
            } else {
                GROUP_EXTERNAL_SOLID_REQUIRED
            };
            return Err(ModelError::new(ModelErrorKind::NonManifoldInput, message));
        }
        if shapes.iter().any(|shape| !shape.contents.may_have_bounds) {
            return Err(ModelError::new(
                ModelErrorKind::NonManifoldInput,
                "boolean operand group contains no solids",
            ));
        }
        Ok(Shape {
            kind: ShapeKind::Solid,
            ..Shape::POLYGON
        })
    }

    pub(super) fn pair(
        &mut self,
        owner: &'recipe str,
        target: &'recipe str,
        child: &'recipe str,
        names: [Option<&'recipe str>; 2],
        depth: usize,
    ) -> Result<Shape<'recipe>, ModelError> {
        let target_shape = self.definition(target, depth)?;
        let child_shape = self.definition(child, depth)?;
        for name in names.into_iter().flatten() {
            targets::validate_name(name)?;
        }
        Ok(Shape::assembly(
            Children::Pair {
                owner,
                target,
                child,
                names,
            },
            target_shape.contents.merge(child_shape.contents),
        ))
    }

    pub(super) fn mesh_modifier(
        &mut self,
        source: &'recipe str,
        depth: usize,
        kind: ShapeKind,
    ) -> Result<Shape<'recipe>, ModelError> {
        let shape = self.definition(source, depth)?;
        if shape.kind == ShapeKind::External {
            return Err(invalid(EXTERNAL_SOLID_REQUIRED));
        }
        if !shape.is_mesh() {
            return Err(invalid("modifier requires a closed polygon solid"));
        }
        Ok(Shape { kind, ..shape })
    }

    pub(super) fn face_group_modifier(
        &mut self,
        source: &'recipe str,
        depth: usize,
    ) -> Result<Shape<'recipe>, ModelError> {
        let shape = self.definition(source, depth)?;
        if shape.kind == ShapeKind::External {
            return Err(invalid(EXTERNAL_SOLID_REQUIRED));
        }
        if shape.is_mesh() {
            return Ok(Shape {
                kind: ShapeKind::Polygon,
                ..shape
            });
        }
        if shape.contents.contains_external {
            return Err(invalid(GROUP_EXTERNAL_SOLID_REQUIRED));
        }
        Ok(shape)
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
