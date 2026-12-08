use super::*;
use crate::recipe::text::sugar::signed_axis;

impl Lowerer<'_, '_> {
    pub(super) fn lower_up_axis(
        &mut self,
        statements: &[Item<Statement>],
        default: UpAxis,
        document: &mut Map<String, Json>,
    ) -> Result<(), TextError> {
        let entry = self.modules.entry_statements(statements);
        let (axis, span) = self
            .authored_up_axis(entry, false)?
            .unwrap_or((default, TextSpan::new(0, 0)));
        for (file, statements) in self.modules.units(statements) {
            if file != 0
                && let Some((module_axis, span)) = self.authored_up_axis(statements, true)?
                && module_axis != axis
            {
                return Err(TextError::coded(
                    "bzi.module_up_axis_mismatch",
                    span,
                    format!(
                        "module up_axis {} does not match the entry up_axis {}",
                        axis_label(module_axis),
                        axis_label(axis),
                    ),
                ));
            }
        }
        let spelling = match axis {
            UpAxis::PosY => "pos_y",
            UpAxis::PosZ => "pos_z",
        };
        Ok(self.generated_field(document, 0, "up_axis", spelling, span)?)
    }

    fn authored_up_axis(
        &self,
        statements: &[Item<Statement>],
        imported: bool,
    ) -> Result<Option<(UpAxis, TextSpan)>, TextError> {
        let mut seen = false;
        let mut authored = None;
        for statement in statements {
            self.control.check()?;
            let Item::Entry(Statement::UpAxis(value)) = statement else {
                continue;
            };
            if seen {
                return Err(TextError::coded(
                    "bzi.duplicate_option",
                    value.span,
                    "duplicate `up_axis` option",
                ));
            }
            seen = true;
            if matches!(value.kind, Form::Scalar(token) if token.kind == Kind::Ident && token.text(self.source) == "agnostic")
            {
                if imported {
                    continue;
                }
                return Err(TextError::coded(
                    "bzi.invalid_option",
                    value.span,
                    "option up_axis = agnostic is only valid in imported modules, not entry files (entry files must use +Z or +Y)",
                ));
            }
            let axis = signed_axis(value, self.source);
            let axis = if axis == Some(UpAxis::PosY.direction()) {
                UpAxis::PosY
            } else if axis == Some(UpAxis::PosZ.direction()) {
                UpAxis::PosZ
            } else {
                return Err(TextError::coded(
                    "bzi.invalid_option",
                    value.span,
                    if imported {
                        "module up_axis must be +Y, +Z, or agnostic"
                    } else {
                        "up_axis must be +Y or +Z"
                    },
                ));
            };
            authored = Some((axis, value.span));
        }
        Ok(authored)
    }
}

fn axis_label(axis: UpAxis) -> &'static str {
    match axis {
        UpAxis::PosY => "+Y",
        UpAxis::PosZ => "+Z",
    }
}
