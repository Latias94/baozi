use super::*;
use crate::recipe::UpAxis;
use crate::recipe::text::sugar::signed_axis;

impl Lowerer<'_, '_> {
    pub(super) fn lower_up_axis(
        &mut self,
        statements: &[Item<Statement>],
        document: &mut Map<String, Json>,
    ) -> Result<(), TextError> {
        for statement in statements {
            self.control.check()?;
            let Item::Entry(Statement::UpAxis(value)) = statement else {
                continue;
            };
            if document.contains_key("up_axis") {
                return Err(TextError::coded(
                    "bzi.duplicate_option",
                    value.span,
                    "duplicate `up_axis` option",
                ));
            }
            let axis = signed_axis(value, self.source);
            let spelling = if axis == Some(UpAxis::PosY.direction()) {
                "pos_y"
            } else if axis == Some(UpAxis::PosZ.direction()) {
                "pos_z"
            } else {
                return Err(TextError::coded(
                    "bzi.invalid_option",
                    value.span,
                    "up_axis must be +Y or +Z",
                ));
            };
            self.generated_field(document, 0, "up_axis", spelling, value.span)?;
        }
        Ok(())
    }
}
