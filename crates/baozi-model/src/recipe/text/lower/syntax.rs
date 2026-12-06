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
    let mut doc_ordinal = 0;
    builder.statement_items(statements, &mut doc_ordinal, false)?;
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

    fn statement_items(
        &mut self,
        root: &[Item<Statement>],
        root_ordinal: &mut usize,
        root_in_callable: bool,
    ) -> Result<(), TextError> {
        let mut scopes = vec![*root_ordinal];
        let mut stack = vec![Work::StatementItems(root, root_in_callable)];
        while let Some(work) = stack.pop() {
            self.control.check()?;
            match work {
                Work::ResetScope => scopes.push(0),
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
                                self.push_statement(statement, in_callable, &mut stack);
                            }
                            Item::For(repeat) => {
                                stack.push(Work::StatementItems(&repeat.body, in_callable));
                                stack.push(Work::Value(&repeat.end));
                                stack.push(Work::Value(&repeat.start));
                                stack.push(Work::Record(SiteKind::Loop, repeat.variable.span));
                            }
                            Item::If(branch) => {
                                stack.push(Work::StatementItems(&branch.no, in_callable));
                                stack.push(Work::StatementItems(&branch.yes, in_callable));
                                stack.push(Work::Value(&branch.condition));
                            }
                            Item::Let { value, .. } => stack.push(Work::Value(value)),
                            Item::Assert { condition, message } => {
                                if let Some(message) = message {
                                    stack.push(Work::Value(message));
                                }
                                stack.push(Work::Value(condition));
                            }
                        }
                    }
                }
                Work::ValueItems(items) => {
                    for item in items.iter().rev() {
                        match item {
                            Item::Entry(value) => stack.push(Work::Value(value)),
                            Item::For(repeat) => {
                                stack.push(Work::ValueItems(&repeat.body));
                                stack.push(Work::Value(&repeat.end));
                                stack.push(Work::Value(&repeat.start));
                                stack.push(Work::Record(SiteKind::Loop, repeat.variable.span));
                            }
                            Item::If(branch) => {
                                stack.push(Work::ValueItems(&branch.no));
                                stack.push(Work::ValueItems(&branch.yes));
                                stack.push(Work::Value(&branch.condition));
                            }
                            Item::Let { value, .. } => stack.push(Work::Value(value)),
                            Item::Assert { condition, message } => {
                                if let Some(message) = message {
                                    stack.push(Work::Value(message));
                                }
                                stack.push(Work::Value(condition));
                            }
                        }
                    }
                }
                Work::Value(value) => match &value.kind {
                    Form::Call(_, args) => {
                        for arg in args.iter().rev() {
                            stack.push(Work::Value(arg));
                        }
                        stack.push(Work::Record(SiteKind::Def, value.span));
                        stack.push(Work::Record(SiteKind::Call, value.span));
                    }
                    Form::Tagged(_, fields) => {
                        for field in fields.iter().rev() {
                            stack.push(Work::Value(&field.value));
                        }
                        stack.push(Work::Record(SiteKind::Def, value.span));
                    }
                    Form::Record(fields) => {
                        for field in fields.iter().rev() {
                            stack.push(Work::Value(&field.value));
                        }
                    }
                    Form::Array(items) => stack.push(Work::ValueItems(items)),
                    Form::Pipe(stages) => {
                        for stage in stages.iter().rev() {
                            stack.push(Work::Value(stage));
                        }
                    }
                    Form::Unary(_, inner) | Form::NamedArg(_, inner) => {
                        stack.push(Work::Value(inner));
                    }
                    Form::Binary(_, left, right) | Form::Index(left, right) => {
                        stack.push(Work::Value(right));
                        stack.push(Work::Value(left));
                    }
                    Form::If(branch) => {
                        stack.push(Work::ValueItems(&branch.no));
                        stack.push(Work::ValueItems(&branch.yes));
                        stack.push(Work::Value(&branch.condition));
                    }
                    Form::Scalar(_) | Form::Number { .. } | Form::Param(_) | Form::Expr(_) => {}
                },
            }
        }
        *root_ordinal = scopes[0];
        Ok(())
    }

    fn push_statement<'a>(
        &self,
        statement: &'a Statement,
        in_callable: bool,
        stack: &mut Vec<Work<'a>>,
    ) {
        match statement {
            Statement::Named {
                collection: "params",
                ..
            }
            | Statement::Params(_)
            | Statement::Override { .. } => {}
            Statement::Callable(callable) => {
                stack.push(Work::PopScope);
                stack.push(Work::StatementItems(&callable.body, true));
                stack.push(Work::ResetScope);
            }
            Statement::Define { name, stages } => {
                if in_callable {
                    for stage in stages.iter().rev() {
                        stack.push(Work::Value(stage));
                    }
                    stack.push(Work::Record(SiteKind::Def, name.span));
                } else {
                    stack.push(Work::PopScope);
                    for stage in stages.iter().rev() {
                        stack.push(Work::Value(stage));
                    }
                    stack.push(Work::ResetScope);
                }
            }
            Statement::Let { value, .. }
            | Statement::Expression(value)
            | Statement::Name(value)
            | Statement::Named { value, .. }
            | Statement::Append { value, .. }
            | Statement::Roots(value) => stack.push(Work::Value(value)),
            Statement::Assert { condition, message } => {
                if let Some(message) = message {
                    stack.push(Work::Value(message));
                }
                stack.push(Work::Value(condition));
            }
        }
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
        Statement::Override { .. } => false,
    })
}

fn items<T>(values: &[Item<T>], source: &str, entry: fn(&T, &str) -> bool) -> bool {
    values.iter().any(|item| match item {
        Item::Entry(value) => entry(value, source),
        Item::If(_) | Item::Let { .. } | Item::Assert { .. } => true,
        Item::For(repeat) => {
            !matches!(
                repeat.start.kind,
                Form::Number {
                    negative: false,
                    ..
                }
            ) || !matches!(
                repeat.end.kind,
                Form::Number {
                    negative: false,
                    ..
                }
            ) || items(&repeat.body, source, entry)
        }
    })
}

fn natural_value(value: &Value, source: &str) -> bool {
    match &value.kind {
        Form::Unary(..)
        | Form::Binary(..)
        | Form::If(_)
        | Form::Index(..)
        | Form::Pipe(_)
        | Form::NamedArg(..) => true,
        Form::Array(values) => items(values, source, natural_value),
        Form::Tagged(_, fields) | Form::Record(fields) => fields
            .iter()
            .any(|field| natural_value(&field.value, source)),
        Form::Call(head, args) => {
            let name = head.text(source);
            sugar::transform_shortcut(name).is_some()
                || sugar::boolean_shortcut(name).is_some()
                || types::is_builtin(name)
                || args.iter().any(|arg| natural_value(arg, source))
        }
        _ => false,
    }
}
