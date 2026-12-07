use crate::recipe::metadata::{FieldShape, RecordKind, node_op};
use crate::recipe::text::sugar::positional::NamedCall;
use crate::recipe::text::sugar::{
    BooleanOperand, BooleanShortcut, Rule, TransformForm, TransformShortcut, align_arguments,
    boolean_shortcut, node_layouts, pipe_input, transform_shortcut,
};

use super::bindings::charge_type_storage;
use super::expressions::named_argument;
use super::*;

impl<'ast> Analyzer<'ast, '_, '_, '_> {
    pub(super) fn pipeline(
        &mut self,
        stages: &'ast [Value],
        span: TextSpan,
    ) -> Result<Fact, TextError> {
        let Some((first, rest)) = stages.split_first() else {
            return Ok(None);
        };
        let mut fact = self.expression(first)?;
        self.require(&Ty::Shape, &fact, first.span)?;
        for stage in rest {
            self.tick(stage.span)?;
            fact = match &stage.kind {
                Form::Call(token, args) => self.call(*token, args, true)?,
                Form::Tagged(token, fields) => self.tagged(*token, fields, true, stage.span)?,
                _ => {
                    self.error(
                        "bzi.pipe_stage",
                        stage.span,
                        "expected an operation after `|`",
                    )?;
                    self.expression(stage)?
                }
            };
            self.require(&Ty::Shape, &fact, stage.span)?;
        }
        if self.in_fn() {
            self.error(
                "bzi.impure_fn",
                span,
                "pure functions cannot use geometry pipelines",
            )?;
        }
        Ok(fact)
    }

    pub(super) fn call(
        &mut self,
        token: Token,
        args: &'ast [Value],
        piped: bool,
    ) -> Result<Fact, TextError> {
        let name = self.text(token);
        if let Some(&id) = self.callable_ids.get(name) {
            return self.callable(token, args, id, piped);
        }
        if is_builtin(name) {
            if piped {
                self.error(
                    "bzi.pipe_stage",
                    token.span,
                    "this built-in cannot receive a piped shape",
                )?;
            }
            return self.natural(|analysis| analysis.builtin(token, args));
        }
        if let Some(shortcut) = boolean_shortcut(name) {
            self.boolean_call(token, args, piped, shortcut)?;
        } else if let Some(shortcut) = transform_shortcut(name) {
            self.transform_call(token, args, piped, shortcut)?;
        } else if let Some(layout) = node_layouts(name) {
            let pipe = if piped {
                if let Some(field) = pipe_input(name) {
                    Some(field.name)
                } else {
                    self.error(
                        "bzi.pipe_source",
                        token.span,
                        "this operation cannot receive a piped shape",
                    )?;
                    None
                }
            } else {
                None
            };
            if layout.variant == "align" {
                self.align_call(token, args, layout, pipe)?;
            } else {
                self.positional(token, args, layout, pipe)?;
            }
        } else {
            let message = if node_op(name).is_some() {
                "this operation requires a record"
            } else {
                "unknown callable or geometry operation"
            };
            self.error("bzi.unknown_call", token.span, message)?;
            for arg in args {
                self.expression(named_argument(arg).1)?;
            }
            return Ok(None);
        }
        Ok(Symbol::of(Ty::Shape))
    }

    fn callable(
        &mut self,
        token: Token,
        args: &'ast [Value],
        id: usize,
        piped: bool,
    ) -> Result<Fact, TextError> {
        self.edge(id, token.span)?;
        if piped {
            self.error(
                "bzi.pipe_stage",
                token.span,
                "calls to a function or part use explicit arguments",
            )?;
        }
        if self.in_fn() && self.signatures[id].is_part {
            self.error(
                "bzi.impure_fn",
                token.span,
                "a pure function cannot instantiate a part",
            )?;
        }
        let declaration = self.signatures[id].declaration;
        let length = declaration.parameters.len();
        if args.len() != length {
            self.error(
                "bzi.call_arity",
                token.span,
                "argument count does not match the callable signature",
            )?;
        }
        for (index, argument) in args.iter().enumerate() {
            let (name, value) = named_argument(argument);
            if let Some(name) = name {
                self.error(
                    "bzi.named_argument",
                    name.span,
                    "calls to a function or part use positional arguments",
                )?;
            }
            let actual = self.natural(|analysis| analysis.expression(value))?;
            if let Some(Some(expected)) = self.signatures[id].arguments.get(index) {
                charge_type_storage(self.ledger, expected)?;
                let expected = expected.clone();
                self.require(&expected, &actual, value.span)?;
            }
        }
        if let Some(expected) = &self.signatures[id].result {
            charge_type_storage(self.ledger, expected)?;
            return Ok(Symbol::of(expected.clone()));
        }
        Ok(None)
    }

    pub(super) fn tagged(
        &mut self,
        token: Token,
        fields: &'ast [Field],
        piped: bool,
        span: TextSpan,
    ) -> Result<Fact, TextError> {
        let name = self.text(token);
        let (kind, ty) = match name {
            "profile" => (RecordKind::Profile, Ty::Profile),
            "path" => (RecordKind::Path, Ty::Path),
            _ => (RecordKind::Node, Ty::Shape),
        };
        let injected = if piped {
            if let Some(field) = pipe_input(name) {
                Some(field.name)
            } else {
                self.error(
                    "bzi.pipe_source",
                    token.span,
                    "this operation cannot receive a piped shape",
                )?;
                None
            }
        } else {
            None
        };
        self.record_fields(fields, kind, Some(token), injected, span)?;
        Ok(Symbol::of(ty))
    }

    fn align_call(
        &mut self,
        token: Token,
        args: &'ast [Value],
        layout: NamedCall,
        pipe: Option<&str>,
    ) -> Result<(), TextError> {
        let arguments = align_arguments(token, args, pipe.is_some(), self.source, |name| {
            self.decoded_name(name)
        });
        let arguments = match arguments {
            Ok(arguments) => arguments,
            Err(error) if error.error.kind == crate::error::ModelErrorKind::InvalidRecipe => {
                return self.out.error(error, self.ledger);
            }
            Err(error) => return Err(error),
        };
        self.positional(token, arguments.operands, layout, pipe)?;
        for axis in arguments.axes.into_iter().flatten() {
            let rule = Rule::Record(layout.record).field_with_sibling(
                axis.axis,
                Some(layout.variant),
                |_| None,
            );
            self.apply_rule(axis.value, rule)?;
        }
        Ok(())
    }

    pub(super) fn positional(
        &mut self,
        token: Token,
        args: &'ast [Value],
        layout: NamedCall,
        piped: Option<&str>,
    ) -> Result<(), TextError> {
        let Some((_, arguments)) = layout.layout(args.len(), piped) else {
            self.error(
                "bzi.call_arity",
                token.span,
                "argument count does not match an operation shortcut",
            )?;
            for arg in args {
                self.expression(named_argument(arg).1)?;
            }
            return Ok(());
        };
        for (arg, slot) in args.iter().zip(arguments) {
            let (name, arg) = named_argument(arg);
            if name.is_some() {
                self.error(
                    "bzi.named_argument",
                    arg.span,
                    "this shortcut uses positional arguments",
                )?;
            }
            let rule = if matches!(arg.kind, Form::Scalar(_) | Form::Param(_)) {
                slot.implicit_named_rule(layout.record, Some(layout.variant))
            } else {
                None
            };
            self.apply_rule(
                arg,
                rule.unwrap_or_else(|| slot.rule(layout.record, Some(layout.variant))),
            )?;
        }
        Ok(())
    }

    fn transform_call(
        &mut self,
        token: Token,
        args: &'ast [Value],
        piped: bool,
        shortcut: TransformShortcut,
    ) -> Result<(), TextError> {
        let args = if piped {
            args
        } else if let Some((source, args)) = args.split_first() {
            let (name, source) = named_argument(source);
            if let Some(name) = name
                && self.name(name) != "source"
            {
                self.error(
                    "bzi.named_argument",
                    name.span,
                    "transform source must be its first argument",
                )?;
            }
            let source_type = self.expression(source)?;
            self.require(&Ty::Shape, &source_type, source.span)?;
            args
        } else {
            return self.error(
                "bzi.pipe_source",
                token.span,
                "transform shortcut requires a pipe or explicit source",
            );
        };
        let form = shortcut.form(args.len());
        if form.is_none() {
            self.error(
                "bzi.call_arity",
                token.span,
                "invalid number of transform arguments",
            )?;
        }
        for argument in args {
            let (name, value) = named_argument(argument);
            if let Some(name) = name {
                self.error(
                    "bzi.named_argument",
                    name.span,
                    "transform components use positional arguments",
                )?;
            }
            match form {
                Some(TransformForm::Vector) => self.apply_rule(value, shortcut.vector_rule())?,
                Some(TransformForm::Components | TransformForm::Axis(_)) => {
                    self.apply_rule(value, shortcut.component_rule())?
                }
                Some(TransformForm::VectorOrUniform) => {
                    let fact = self.expression(value)?;
                    if let Some(fact) = fact
                        && let Some(vector) = shortcut.vector_rule().slot()
                        && let FieldShape::FixedArray { length, .. } = vector.shape
                    {
                        let expected = match fact.ty {
                            Ty::Array(..) | Ty::EmptyArray => {
                                self.ledger.charge_memory(size_of::<Ty>())?;
                                Ty::Array(Box::new(Ty::Number(Dim::FLOAT)), Some(length))
                            }
                            _ => Ty::Number(Dim::FLOAT),
                        };
                        self.require(&expected, &Some(fact), value.span)?;
                    }
                }
                None => {
                    self.expression(value)?;
                }
            }
        }
        Ok(())
    }

    fn boolean_call(
        &mut self,
        token: Token,
        args: &'ast [Value],
        piped: bool,
        shortcut: BooleanShortcut,
    ) -> Result<(), TextError> {
        let mut positional = 0;
        let requires_base = shortcut.operand(0, piped) == BooleanOperand::SingleShape;
        let mut engine = false;
        for (index, arg) in args.iter().enumerate() {
            let (name, value) = named_argument(arg);
            if let Some(name) = name {
                if index == 0 && requires_base {
                    self.error(
                        "bzi.difference_base",
                        arg.span,
                        "difference requires a shape in argument 0",
                    )?;
                }
                if self.name(name) != "engine" || engine {
                    self.error(
                        "bzi.named_argument",
                        name.span,
                        "boolean accepts one optional `engine:` argument",
                    )?;
                    self.expression(value)?;
                } else {
                    engine = true;
                    self.apply_rule(value, shortcut.engine_rule())?;
                }
                continue;
            }
            match shortcut.operand(index, piped) {
                BooleanOperand::SingleShape => {
                    let fact = self.expression(value)?;
                    if fact.as_ref().is_some_and(|fact| fact.ty != Ty::Shape) {
                        self.error(
                            "bzi.difference_base",
                            value.span,
                            "difference base must be one shape, not an array or splice",
                        )?;
                    }
                }
                BooleanOperand::SpliceOrShape => {
                    let fact = self.expression(value)?;
                    if let Some(fact) = fact
                        && !matches!(&fact.ty, Ty::Shape | Ty::EmptyArray)
                        && !matches!(&fact.ty, Ty::Array(element, _) if **element == Ty::Shape)
                    {
                        self.error(
                            "bzi.boolean_operand",
                            value.span,
                            "expected a shape or a single-level array of shapes",
                        )?;
                    }
                }
            }
            positional += 1;
        }
        if positional == 0 && !piped {
            self.error(
                "bzi.call_arity",
                token.span,
                "boolean requires at least one operand",
            )?;
        }
        Ok(())
    }
}
