use crate::recipe::metadata::{FieldShape, RecordKind, node_op};
use crate::recipe::text::sugar::positional::{
    NamedCall, positional_group, profile_pipe_field, unsupported_profile_pipe,
};
use crate::recipe::text::sugar::{
    BooleanOperand, BooleanShortcut, TransformForm, TransformShortcut, boolean_shortcut,
    conditional_stage, deform_anchor_variant, frame_kind, invalid_deform_anchor, node_layouts,
    path_constructor, pipe_input, transform_shortcut,
};
use crate::recipe::text::types::{is_profile_operation, profile_record_arguments};

use super::bindings::charge_type_storage;
use super::expressions::named_argument;
use super::*;

impl<'ast> Analyzer<'ast, '_, '_, '_> {
    pub(super) fn check_node_axis(&mut self, op: &str, span: TextSpan) -> Result<(), TextError> {
        if self.agnostic_axis && op == "place_on_top" {
            self.error(
                "bzi.agnostic_world_axis_op",
                span,
                "place_on_top depends on the host's world up_axis. Use attach_socket or explicit local transforms, or declare option up_axis = +Z or +Y.",
            )?;
        }
        Ok(())
    }

    pub(super) fn definition_pipeline(
        &mut self,
        name: Token,
        stages: &'ast [Value],
    ) -> Result<(), TextError> {
        if let Some(value) = self.pipe_expression(stages)?
            && value.ty != Ty::Shape
        {
            let error = TextError::non_shape_definition(
                stages.last().map_or(name.span, |stage| stage.span),
                self.text(name),
                &value.ty,
            );
            self.out.error(error, self.ledger)?;
        }
        Ok(())
    }

    pub(super) fn pipe_expression(&mut self, stages: &'ast [Value]) -> Result<Fact, TextError> {
        let Some((first, rest)) = stages.split_first() else {
            return Ok(None);
        };
        let mut fact = self.expression(first)?;
        let mut input_span = first.span;
        for stage in rest {
            let Some(input) = fact else {
                return Ok(None);
            };
            self.tick(stage.span)?;
            if !matches!(input.ty, Ty::Shape | Ty::Profile | Ty::Frame) {
                self.error(
                    "bzi.type_mismatch",
                    input_span,
                    format!(
                        "left side of `|` must be a shape, profile, or frame, found {}",
                        input.ty
                    ),
                )?;
                return Ok(None);
            }
            fact = self.pipe_stage(stage, &input.ty)?;
            input_span = stage.span;
        }
        Ok(fact)
    }

    fn pipe_stage(&mut self, stage: &'ast Value, input: &Ty) -> Result<Fact, TextError> {
        match conditional_stage(stage, self.source) {
            Ok(Some((condition, operation))) => {
                let active = self.condition(condition)?;
                let result = self.nested(operation.span, |analysis| {
                    analysis.pipe_stage(operation, input)
                })?;
                return match active {
                    Some(true) => Ok(result),
                    Some(false) => Ok(Symbol::of(input.clone())),
                    None => {
                        self.require(input, &result, operation.span)?;
                        Ok(result)
                    }
                };
            }
            Ok(None) => {}
            Err(error) => {
                self.out.error(error, self.ledger)?;
                return Ok(None);
            }
        }
        if *input == Ty::Profile {
            return self.profile_stage(stage);
        }
        if *input == Ty::Frame {
            if let Form::Call(token, args) = &stage.kind
                && frame_kind(self.text(*token)) == Some("transform")
            {
                return self.frame_call(*token, args, Some("base"));
            }
            self.error(
                "bzi.pipe_stage",
                stage.span,
                "a frame pipe requires translate_frame or rotate_frame",
            )?;
            return Ok(None);
        }
        match &stage.kind {
            Form::Call(token, args) => self.call(*token, args, true),
            Form::Tagged(token, fields) => self.tagged(*token, fields, true, stage.span),
            _ => {
                self.error(
                    "bzi.pipe_stage",
                    stage.span,
                    "expected an operation after `|`",
                )?;
                Ok(None)
            }
        }
    }

    fn profile_stage(&mut self, stage: &'ast Value) -> Result<Fact, TextError> {
        let token = match &stage.kind {
            Form::Call(token, _) | Form::Tagged(token, _) => *token,
            _ => {
                self.error(
                    "bzi.pipe_stage",
                    stage.span,
                    "expected an operation after `|`",
                )?;
                return Ok(None);
            }
        };
        let name = self.text(token);
        if is_profile_operation(name) {
            return match &stage.kind {
                Form::Call(_, args) => self.natural(|analysis| analysis.builtin(token, args, true)),
                Form::Tagged(_, fields) => {
                    match profile_record_arguments(name, fields, self.source, token.span) {
                        Ok(bound) => {
                            self.natural(|analysis| analysis.builtin_types(token, bound, true))
                        }
                        Err(error) => {
                            self.out.error(error, self.ledger)?;
                            Ok(None)
                        }
                    }
                }
                _ => unreachable!("validated pipe stage"),
            };
        }
        if let Some(key) = profile_pipe_field(name) {
            match &stage.kind {
                Form::Call(_, args) => {
                    let layout = node_layouts(name).expect("profile transition layout");
                    self.call_fields(token, args, layout, Some(key))?;
                }
                Form::Tagged(_, fields) => {
                    self.record_fields(
                        fields,
                        RecordKind::Node,
                        Some(token),
                        Some(key),
                        stage.span,
                    )?;
                }
                _ => unreachable!("validated pipe stage"),
            }
            return Ok(Symbol::of(Ty::Shape));
        }
        self.error("bzi.pipe_stage", token.span, unsupported_profile_pipe(name))?;
        Ok(None)
    }

    pub(super) fn call(
        &mut self,
        token: Token,
        args: &'ast [Value],
        piped: bool,
    ) -> Result<Fact, TextError> {
        let name = self.text(token);
        if let Some(id) = self.callable_id(token) {
            return self.callable(token, args, id, piped);
        }
        if let Some((file, member)) = self.modules.qualified(token.span, name) {
            self.out.error(
                self.modules.missing_export(file, member, token.span),
                self.ledger,
            )?;
            return Ok(None);
        }
        if frame_kind(name).is_some() {
            if piped {
                self.error(
                    "bzi.pipe_stage",
                    token.span,
                    "frame constructors require explicit arguments",
                )?;
                return Ok(None);
            }
            return self.frame_call(token, args, None);
        }
        if !piped && let Some(layout) = path_constructor(name) {
            self.call_fields(token, args, layout, None)?;
            return Ok(Symbol::of(Ty::Path));
        }
        if is_builtin(name) {
            if piped {
                let message = if is_profile_operation(name) {
                    "this operation expects a 2D profile on the left side of `|`"
                } else {
                    "this built-in cannot receive a piped shape"
                };
                self.error("bzi.pipe_stage", token.span, message)?;
                return Ok(None);
            }
            return self.natural(|analysis| analysis.builtin(token, args, false));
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
            if positional_group(name, args) {
                self.group_arguments(args)?;
            } else {
                self.call_fields(token, args, layout, pipe)?;
            }
        } else {
            let message = if node_op(name).is_some() {
                format!("operation {name:?} requires a record")
            } else {
                format!("unknown callable or geometry operation {name:?}")
            };
            self.error("bzi.unknown_call", token.span, message)?;
            for arg in args {
                self.expression(named_argument(arg).1)?;
            }
            return Ok(None);
        }
        Ok(Symbol::of(Ty::Shape))
    }

    fn group_arguments(&mut self, args: &'ast [Value]) -> Result<(), TextError> {
        for arg in args {
            let fact = self.expression(arg)?;
            if args.len() == 1
                && fact.as_ref().is_some_and(|value| {
                    value.ty == Ty::EmptyArray
                        || matches!(&value.ty, Ty::Array(element, _) if **element == Ty::Shape)
                })
            {
                continue;
            }
            self.require(&Ty::Shape, &fact, arg.span)?;
        }
        Ok(())
    }

    fn callable(
        &mut self,
        token: Token,
        args: &'ast [Value],
        id: usize,
        piped: bool,
    ) -> Result<Fact, TextError> {
        let kind = self.signatures[id].declaration.kind;
        if kind == CallableKind::Assembly {
            self.error(
                "bzi.assembly_placement",
                token.span,
                "instantiate an assembly in a placement's `assembly` field",
            )?;
            return Ok(None);
        }
        if piped {
            self.error(
                "bzi.pipe_stage",
                token.span,
                "calls to a function or part use explicit arguments",
            )?;
        }
        if self.in_fn() && kind == CallableKind::Part {
            self.error(
                "bzi.impure_fn",
                token.span,
                "a pure function cannot instantiate a part",
            )?;
        }
        self.check_call_arguments(token, args, id)?;
        if let Some(expected) = &self.signatures[id].result {
            charge_type_storage(self.ledger, expected)?;
            return Ok(Symbol::of(expected.clone()));
        }
        Ok(None)
    }

    pub(super) fn check_call_arguments(
        &mut self,
        head: Token,
        args: &'ast [Value],
        id: usize,
    ) -> Result<(), TextError> {
        self.edge(id, head.span)?;
        let declaration = self.signatures[id].declaration;
        let args = match declaration.arguments(self.source, args, head.span, self.ledger) {
            Ok(args) => args,
            Err(error) if error.error.kind == crate::error::ModelErrorKind::BudgetExceeded => {
                return Err(error);
            }
            Err(error) => return self.out.error(error, self.ledger),
        };
        for (index, argument) in args.iter().enumerate() {
            if let Some(value) = argument {
                let actual = self.natural(|analysis| analysis.expression(value))?;
                if let Some(expected) = &self.signatures[id].arguments[index] {
                    charge_type_storage(self.ledger, expected)?;
                    let expected = expected.clone();
                    self.require(&expected, &actual, value.span)?;
                }
            }
        }
        self.ledger
            .release_memory(args.capacity() * size_of::<Option<&Value>>());
        Ok(())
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

    pub(super) fn call_fields(
        &mut self,
        token: Token,
        args: &'ast [Value],
        layout: NamedCall,
        piped: Option<&str>,
    ) -> Result<(), TextError> {
        if layout.record == RecordKind::Node {
            self.check_node_axis(layout.variant, token.span)?;
        }
        let bound = match layout.bind(token, args, piped, self.source, self.ledger, self.control) {
            Ok(bound) => bound,
            Err(error) if error.error.kind == crate::error::ModelErrorKind::InvalidRecipe => {
                return self.out.error(error, self.ledger);
            }
            Err(error) => return Err(error),
        };
        for (arg, slot) in bound.positionals.iter().zip(bound.slots) {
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
        if bound
            .flat
            .is_some_and(|flat| flat.inner == RecordKind::Deform)
            && let Some(anchor) = bound
                .keywords
                .iter()
                .find(|keyword| keyword.flattened && keyword.field.name == "anchor")
        {
            let kind = bound
                .keywords
                .iter()
                .find_map(|keyword| match keyword.value.kind {
                    Form::Scalar(token) if keyword.flattened && keyword.field.name == "kind" => {
                        Some(token)
                    }
                    _ => None,
                });
            let kind = kind.map(|token| self.decoded_name(token)).transpose()?;
            self.check_deform_anchor(kind.as_deref(), anchor.value)?;
        }
        for keyword in &bound.keywords {
            if keyword.flattened && keyword.field.name == "anchor" {
                continue;
            }
            self.apply_rule(keyword.value, keyword.rule())?;
        }
        bound.release(self.ledger);
        Ok(())
    }

    pub(super) fn check_deform_anchor(
        &mut self,
        kind: Option<&str>,
        value: &Value,
    ) -> Result<(), TextError> {
        let Form::Scalar(token) = value.kind else {
            return self
                .out
                .error(invalid_deform_anchor(value.span), self.ledger);
        };
        let anchor = self.decoded_name(token)?;
        // Interpolated enum tokens are checked after expansion.
        if !anchor.contains(['{', '}'])
            && let Err(error) = deform_anchor_variant(kind, &anchor, value.span)
        {
            self.out.error(error, self.ledger)?;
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
