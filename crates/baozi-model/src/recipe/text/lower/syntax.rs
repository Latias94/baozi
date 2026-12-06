use super::*;
use crate::recipe::text::{sugar, types};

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
