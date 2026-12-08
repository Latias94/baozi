use super::*;

impl<'ast> Analyzer<'ast, '_, '_, '_> {
    pub(super) fn assembly_placement_field(
        &mut self,
        name: &str,
        value: &'ast Value,
    ) -> Result<bool, TextError> {
        match name {
            "assembly" => {
                let Form::Call(head, args) = &value.kind else {
                    self.error(
                        "bzi.assembly_call",
                        value.span,
                        "expected a call to an assembly",
                    )?;
                    return Ok(true);
                };
                if let Some(id) = self.callable_id(*head)
                    && self.signatures[id].declaration.kind == CallableKind::Assembly
                {
                    self.check_call_arguments(*head, args, id)?;
                } else {
                    self.error("bzi.unknown_assembly", head.span, "unknown assembly")?;
                }
            }
            "prefix" => {
                let fact = self.expression(value)?;
                self.require(&Ty::String, &fact, value.span)?;
            }
            "attach" | "joint" | "transform" | "translate" | "rotate" | "rotate_deg" | "scale" => {
                return Ok(false);
            }
            _ => self.error(
                "bzi.assembly_field",
                value.span,
                "assembly placement accepts only a prefix, transform, attachment, and joint",
            )?,
        }
        Ok(true)
    }
}
