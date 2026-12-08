use super::*;

impl Callable {
    pub(in crate::recipe::text) fn arguments<'a>(
        &self,
        source: &str,
        args: &'a [Value],
        call: TextSpan,
        ledger: &mut ModelLedger,
    ) -> Result<Vec<Option<&'a Value>>, TextError> {
        ledger.charge_buffer(self.parameters.len(), size_of::<Option<&Value>>())?;
        let mut bound = vec![None; self.parameters.len()];
        for (index, arg) in args.iter().enumerate() {
            ledger.charge_work(1)?;
            let (index, arg) = match &arg.kind {
                Form::NamedArg(name, arg) => {
                    if self.kind == CallableKind::Function {
                        return Err(TextError::coded(
                            "bzi.named_argument",
                            name.span,
                            "functions use positional arguments",
                        ));
                    }
                    ledger.charge_work(self.parameters.len())?;
                    let name_text = name.text(source);
                    let index = self
                        .parameters
                        .iter()
                        .position(|param| param.name.text(source) == name_text)
                        .ok_or_else(|| {
                            TextError::coded(
                                "bzi.named_argument",
                                name.span,
                                format!("unknown argument `{name_text}`"),
                            )
                        })?;
                    (index, arg.as_ref())
                }
                _ => (index, arg),
            };
            let slot = bound.get_mut(index).ok_or_else(|| {
                TextError::coded(
                    "bzi.call_arity",
                    call,
                    format!("call expects at most {} arguments", self.parameters.len()),
                )
            })?;
            if slot.replace(arg).is_some() {
                return Err(TextError::coded(
                    "bzi.named_argument",
                    arg.span,
                    "argument is supplied twice",
                ));
            }
        }
        for (param, arg) in self.parameters.iter().zip(&bound) {
            if arg.is_none() && param.default.is_none() {
                return Err(TextError::coded(
                    "bzi.call_arity",
                    call,
                    format!("missing argument `{}`", param.name.text(source)),
                ));
            }
        }
        Ok(bound)
    }
}
