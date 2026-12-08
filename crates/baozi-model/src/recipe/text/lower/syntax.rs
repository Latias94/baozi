use std::collections::BTreeMap;

use super::*;
use crate::recipe::text::{sugar, types};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum SiteKind {
    Call,
    Loop,
    Def,
}

pub(super) fn build_site_ordinals(
    statements: &[Item<Statement>],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<BTreeMap<(SiteKind, usize, usize), usize>, TextError> {
    let mut builder = SiteBuilder {
        ordinals: BTreeMap::new(),
        ledger,
        control,
    };
    builder.statement_items(statements)?;
    Ok(builder.ordinals)
}

struct SiteBuilder<'ledger, 'control> {
    ordinals: BTreeMap<(SiteKind, usize, usize), usize>,
    ledger: &'ledger mut ModelLedger,
    control: CsgControl<'control>,
}

enum Work<'a> {
    StatementItems(&'a [Item<Statement>], bool),
    ValueItems(&'a [Item<Value>]),
    Value(&'a Value),
    Record(SiteKind, TextSpan),
    ResetScope,
    PopScope,
}

impl SiteBuilder<'_, '_> {
    fn record(
        &mut self,
        kind: SiteKind,
        span: TextSpan,
        ordinal: &mut usize,
    ) -> Result<(), TextError> {
        let key = (kind, span.start, span.end);
        if !self.ordinals.contains_key(&key) {
            charge_map_entry::<(SiteKind, usize, usize), usize>(self.ledger)?;
            self.ordinals.insert(key, *ordinal);
            *ordinal += 1;
        }
        Ok(())
    }

    fn statement_items(&mut self, root: &[Item<Statement>]) -> Result<(), TextError> {
        let mut scopes = Vec::new();
        let mut stack = Vec::new();
        let result = (|| {
            push(&mut scopes, 0, self.ledger)?;
            self.enqueue(&mut stack, Work::StatementItems(root, false))?;
            self.scan(&mut stack, &mut scopes)
        })();
        let bytes = product(stack.capacity(), size_of::<Work<'_>>())?
            + product(scopes.capacity(), size_of::<usize>())?;
        drop(stack);
        drop(scopes);
        self.ledger.release_memory(bytes);
        result
    }

    fn scan<'a>(
        &mut self,
        stack: &mut Vec<Work<'a>>,
        scopes: &mut Vec<usize>,
    ) -> Result<(), TextError> {
        while let Some(work) = stack.pop() {
            self.control.check()?;
            match work {
                Work::ResetScope => push(scopes, 0, self.ledger)?,
                Work::PopScope => {
                    scopes.pop();
                }
                Work::Record(kind, span) => {
                    let ordinal = scopes.last_mut().expect("active scope");
                    self.record(kind, span, ordinal)?;
                }
                Work::StatementItems(items, in_callable) => {
                    for item in items.iter().rev() {
                        match item {
                            Item::Entry(statement) => {
                                self.push_statement(statement, in_callable, stack)?;
                            }
                            Item::For(repeat) => {
                                self.enqueue(
                                    stack,
                                    Work::StatementItems(&repeat.body, in_callable),
                                )?;
                                for value in repeat.input.expressions().rev() {
                                    self.enqueue(stack, Work::Value(value))?;
                                }
                                self.enqueue(
                                    stack,
                                    Work::Record(SiteKind::Loop, repeat.variable.span),
                                )?;
                            }
                            Item::If(branch) => {
                                self.enqueue(stack, Work::StatementItems(&branch.no, in_callable))?;
                                self.enqueue(
                                    stack,
                                    Work::StatementItems(&branch.yes, in_callable),
                                )?;
                                self.enqueue(stack, Work::Value(&branch.condition))?;
                            }
                            Item::Let { value, .. } => self.enqueue(stack, Work::Value(value))?,
                            Item::Assert { condition, message } => {
                                if let Some(message) = message {
                                    self.enqueue(stack, Work::Value(message))?;
                                }
                                self.enqueue(stack, Work::Value(condition))?;
                            }
                        }
                    }
                }
                Work::ValueItems(items) => {
                    for item in items.iter().rev() {
                        match item {
                            Item::Entry(value) => self.enqueue(stack, Work::Value(value))?,
                            Item::For(repeat) => {
                                self.enqueue(stack, Work::ValueItems(&repeat.body))?;
                                for value in repeat.input.expressions().rev() {
                                    self.enqueue(stack, Work::Value(value))?;
                                }
                                self.enqueue(
                                    stack,
                                    Work::Record(SiteKind::Loop, repeat.variable.span),
                                )?;
                            }
                            Item::If(branch) => {
                                self.enqueue(stack, Work::ValueItems(&branch.no))?;
                                self.enqueue(stack, Work::ValueItems(&branch.yes))?;
                                self.enqueue(stack, Work::Value(&branch.condition))?;
                            }
                            Item::Let { value, .. } => self.enqueue(stack, Work::Value(value))?,
                            Item::Assert { condition, message } => {
                                if let Some(message) = message {
                                    self.enqueue(stack, Work::Value(message))?;
                                }
                                self.enqueue(stack, Work::Value(condition))?;
                            }
                        }
                    }
                }
                Work::Value(value) => match &value.kind {
                    Form::Call(_, args) => {
                        for arg in args.iter().rev() {
                            self.enqueue(stack, Work::Value(arg))?;
                        }
                        self.enqueue(stack, Work::Record(SiteKind::Def, value.span))?;
                        self.enqueue(stack, Work::Record(SiteKind::Call, value.span))?;
                    }
                    Form::Tagged(_, fields) => {
                        for field in fields.iter().rev() {
                            self.enqueue(stack, Work::Value(&field.value))?;
                        }
                        self.enqueue(stack, Work::Record(SiteKind::Def, value.span))?;
                    }
                    Form::Record(fields) => {
                        for field in fields.iter().rev() {
                            self.enqueue(stack, Work::Value(&field.value))?;
                        }
                    }
                    Form::Array(items) => self.enqueue(stack, Work::ValueItems(items))?,
                    Form::Pipe(stages) => {
                        for stage in stages.iter().rev() {
                            self.enqueue(stack, Work::Value(stage))?;
                        }
                    }
                    Form::Unary(_, inner) | Form::NamedArg(_, inner) | Form::Access(inner, _) => {
                        self.enqueue(stack, Work::Value(inner))?;
                    }
                    Form::Binary(_, left, right) | Form::Index(left, right) => {
                        self.enqueue(stack, Work::Value(right))?;
                        self.enqueue(stack, Work::Value(left))?;
                    }
                    Form::If(branch) => {
                        self.enqueue(stack, Work::ValueItems(&branch.no))?;
                        self.enqueue(stack, Work::ValueItems(&branch.yes))?;
                        self.enqueue(stack, Work::Value(&branch.condition))?;
                    }
                    Form::Scalar(_)
                    | Form::Number { .. }
                    | Form::Param(_)
                    | Form::Expr(_)
                    | Form::ParamType(_) => {}
                },
            }
        }
        Ok(())
    }

    fn push_statement<'a>(
        &mut self,
        statement: &'a Statement,
        in_callable: bool,
        stack: &mut Vec<Work<'a>>,
    ) -> Result<(), TextError> {
        match statement {
            Statement::Use { .. } => {}
            Statement::Callable(callable) => {
                self.enqueue(stack, Work::PopScope)?;
                self.enqueue(stack, Work::StatementItems(&callable.body, true))?;
                for parameter in callable.parameters.iter().rev() {
                    if let Some(default) = &parameter.default {
                        self.enqueue(stack, Work::Value(default))?;
                    }
                }
                self.enqueue(stack, Work::ResetScope)?;
            }
            Statement::Define { name, stages } => {
                if in_callable {
                    for stage in stages.iter().rev() {
                        self.enqueue(stack, Work::Value(stage))?;
                    }
                    self.enqueue(stack, Work::Record(SiteKind::Def, name.span))?;
                } else {
                    self.enqueue(stack, Work::PopScope)?;
                    for stage in stages.iter().rev() {
                        self.enqueue(stack, Work::Value(stage))?;
                    }
                    self.enqueue(stack, Work::ResetScope)?;
                }
            }
            Statement::Let { value, .. }
            | Statement::Expression(value)
            | Statement::Name(value)
            | Statement::Named { value, .. }
            | Statement::Append { value, .. }
            | Statement::Roots(value)
            | Statement::Params(value)
            | Statement::UpAxis(value)
            | Statement::ChordTolerance(value)
            | Statement::Override { value, .. } => self.enqueue(stack, Work::Value(value))?,
            Statement::Assert { condition, message } => {
                if let Some(message) = message {
                    self.enqueue(stack, Work::Value(message))?;
                }
                self.enqueue(stack, Work::Value(condition))?;
            }
        }
        Ok(())
    }

    fn enqueue<'a>(&mut self, stack: &mut Vec<Work<'a>>, work: Work<'a>) -> Result<(), TextError> {
        self.control.check()?;
        self.ledger.charge_work(1)?;
        push(stack, work, self.ledger)?;
        Ok(())
    }
}

pub(super) fn contains_natural(statements: &[Item<Statement>], source: &str) -> bool {
    items(statements, source, |statement, source| match statement {
        Statement::Let { .. }
        | Statement::Assert { .. }
        | Statement::Callable(_)
        | Statement::Expression(_) => true,
        Statement::Define { stages, .. } => stages.iter().any(|stage| {
            !matches!(stage.kind, Form::Call(..) | Form::Tagged(..)) || natural_value(stage, source)
        }),
        Statement::Name(value)
        | Statement::Named { value, .. }
        | Statement::Append { value, .. }
        | Statement::Roots(value)
        | Statement::Params(value) => natural_value(value, source),
        Statement::Use { .. } => true,
        Statement::Override { .. } | Statement::ChordTolerance(_) | Statement::UpAxis(_) => false,
    })
}

fn items<T>(values: &[Item<T>], source: &str, entry: fn(&T, &str) -> bool) -> bool {
    values.iter().any(|item| match item {
        Item::Entry(value) => entry(value, source),
        Item::If(_) | Item::Let { .. } | Item::Assert { .. } => true,
        Item::For(repeat) => {
            matches!(repeat.input, super::RepeatInput::Collection { .. })
                || repeat.input.expressions().any(|value| {
                    !matches!(
                        value.kind,
                        Form::Number {
                            negative: false,
                            ..
                        }
                    )
                })
                || items(&repeat.body, source, entry)
        }
    })
}

fn natural_value(value: &Value, source: &str) -> bool {
    match &value.kind {
        Form::Unary(..)
        | Form::Binary(..)
        | Form::If(_)
        | Form::Index(..)
        | Form::Access(..)
        | Form::Pipe(_)
        | Form::NamedArg(..) => true,
        Form::Array(values) => items(values, source, natural_value),
        Form::Tagged(_, fields) | Form::Record(fields) => fields
            .iter()
            .any(|field| natural_value(&field.value, source)),
        Form::Call(head, args) => {
            let name = head.text(source);
            name == "when"
                || sugar::transform_shortcut(name).is_some()
                || sugar::boolean_shortcut(name).is_some()
                || types::is_builtin(name)
                || args.iter().any(|arg| natural_value(arg, source))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::ModelBudget;

    #[test]
    fn syntax_site_workspace_is_billed_and_released() {
        let span = TextSpan::new(0, 1);
        let items: Vec<_> = (0..5_000)
            .map(|_| {
                Item::Entry(Statement::Name(Value {
                    kind: Form::Scalar(Token {
                        kind: Kind::String,
                        span,
                    }),
                    span,
                }))
            })
            .collect();
        let ample = ModelBudget::default();
        let mut ledger = ModelLedger::new(&ample);
        assert!(
            build_site_ordinals(&items, &mut ledger, CsgControl::default())
                .unwrap()
                .is_empty()
        );
        assert_eq!(ledger.usage().memory_bytes, 0);

        for budget in [
            ModelBudget {
                max_memory_bytes: 1_024,
                ..ample.clone()
            },
            ModelBudget {
                max_triangles: 0,
                ..ample
            },
        ] {
            let mut ledger = ModelLedger::new(&budget);
            let error =
                build_site_ordinals(&items, &mut ledger, CsgControl::default()).unwrap_err();
            assert_eq!(error.error.kind, ModelErrorKind::BudgetExceeded);
            assert_eq!(ledger.usage().memory_bytes, 0);
        }
    }
}
