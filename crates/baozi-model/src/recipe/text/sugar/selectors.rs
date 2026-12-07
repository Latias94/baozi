use crate::recipe::text::TextError;
use crate::recipe::text::lexer::Kind;
use crate::recipe::text::parser::{Form, Value};

pub(in crate::recipe::text) enum Selector<'a> {
    Not(&'a Value),
    Many(&'static str, Terms<'a>),
}

pub(in crate::recipe::text) enum Terms<'a> {
    Pair(&'a Value, &'a Value),
    List(&'a [Value]),
}

impl<'a> Terms<'a> {
    pub(in crate::recipe::text) fn visit_reverse(
        self,
        mut visit: impl FnMut(&'a Value) -> Result<(), TextError>,
    ) -> Result<(), TextError> {
        match self {
            Self::Pair(left, right) => {
                visit(right)?;
                visit(left)
            }
            Self::List(values) => values.iter().rev().try_for_each(visit),
        }
    }
}

pub(in crate::recipe::text) fn selector_expression<'a>(
    value: &'a Value,
    source: &str,
) -> Option<Selector<'a>> {
    Some(match &value.kind {
        Form::Unary(Kind::Bang, value) => Selector::Not(value),
        Form::Binary(Kind::Amp | Kind::AndAnd, left, right) => {
            Selector::Many("and", Terms::Pair(left, right))
        }
        Form::Binary(Kind::OrOr, left, right) => Selector::Many("or", Terms::Pair(left, right)),
        // In selector slots only, a single pipe is another spelling for OR.
        // Both forms of OR are flattened together during lowering.
        Form::Pipe(values) => Selector::Many("or", Terms::List(values)),
        Form::Call(token, values) => match (token.text(source), values.as_slice()) {
            ("not", [value]) => Selector::Not(value),
            ("and", _) => Selector::Many("and", Terms::List(values)),
            ("or", _) => Selector::Many("or", Terms::List(values)),
            _ => return None,
        },
        _ => return None,
    })
}
