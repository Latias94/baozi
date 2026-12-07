use crate::recipe::ALIGN_AXES_REQUIRED;
use crate::recipe::text::lexer::{Kind, Token};
use crate::recipe::text::parser::{Form, Value};
use crate::recipe::text::{TextError, TextSpan};

pub(in crate::recipe::text) const ALIGN_AXES: [&str; 3] = ["x", "y", "z"];

pub(in crate::recipe::text) struct AlignArguments<'a> {
    pub(in crate::recipe::text) operands: &'a [Value],
    pub(in crate::recipe::text) axes: [Option<AxisArgument<'a>>; 3],
}

pub(in crate::recipe::text) struct AxisArgument<'a> {
    pub(in crate::recipe::text) axis: &'static str,
    pub(in crate::recipe::text) key_span: TextSpan,
    pub(in crate::recipe::text) value: &'a Value,
}

pub(in crate::recipe::text) fn align_arguments<'a, S: AsRef<str>>(
    head: Token,
    args: &'a [Value],
    piped: bool,
    source: &str,
    mut decode_name: impl FnMut(Token) -> Result<S, TextError>,
) -> Result<AlignArguments<'a>, TextError> {
    let operand_count = if piped { 1 } else { 2 };
    let Some((operands, named)) = args.split_at_checked(operand_count) else {
        return Err(TextError::coded(
            "bzi.call_arity",
            head.span,
            "align requires a source or pipe input and an explicit target",
        ));
    };
    for value in operands {
        if let Form::NamedArg(name, _) = value.kind {
            return Err(TextError::coded(
                "bzi.named_argument",
                name.span,
                "align source and target use positional arguments",
            ));
        }
    }
    let mut axes: [Option<AxisArgument<'a>>; 3] = [None, None, None];
    for arg in named {
        let Form::NamedArg(name, value) = &arg.kind else {
            return Err(TextError::coded(
                "bzi.named_argument",
                arg.span,
                "align axes use named arguments",
            ));
        };
        let key = decode_name(*name)?;
        let Some((index, axis)) = ALIGN_AXES
            .into_iter()
            .enumerate()
            .find(|(_, axis)| *axis == key.as_ref())
        else {
            return Err(TextError::coded(
                "bzi.unknown_field",
                name.span,
                "unknown align axis",
            ));
        };
        if axes[index].is_some() {
            return Err(TextError::coded(
                "bzi.duplicate_field",
                name.span,
                "duplicate align axis",
            ));
        }
        axes[index] = Some(AxisArgument {
            axis,
            key_span: name.span,
            value,
        });
    }
    if axes.iter().flatten().all(|entry| {
        matches!(entry.value.kind, Form::Scalar(token)
            if token.kind == Kind::Ident && token.text(source) == "null")
    }) {
        return Err(TextError::coded(
            "bzi.missing_field",
            head.span,
            ALIGN_AXES_REQUIRED,
        ));
    }
    Ok(AlignArguments { operands, axes })
}
