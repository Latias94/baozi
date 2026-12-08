use std::borrow::Cow;

use super::{NamedCall, PositionalArg, PositionalLayout, Record, Rule};
use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::recipe::metadata::{Discriminator, FieldDescriptor};
use crate::recipe::text::lexer::{Kind, Token};
use crate::recipe::text::parameters::decode_text;
use crate::recipe::text::parser::{Form, Value};
use crate::recipe::text::sugar::{
    ALIGN_AXES, FlattenedRecord, TextureFactor, bzi_record, field_alias, flattened_record,
    inferred_segments, place_on_top_field, texture_factor, uniform_radius,
};
use crate::recipe::text::{TextError, TextSpan, push};

pub(in crate::recipe::text) struct BoundCall<'a> {
    pub(in crate::recipe::text) positionals: &'a [Value],
    pub(in crate::recipe::text) slots: &'static [PositionalArg],
    pub(in crate::recipe::text) copy_first_to: Option<&'static str>,
    pub(in crate::recipe::text) keywords: Vec<Keyword<'a>>,
    pub(in crate::recipe::text) flat: Option<FlattenedRecord>,
}

impl BoundCall<'_> {
    pub(in crate::recipe::text) fn release(self, ledger: &mut ModelLedger) {
        let bytes = self.keywords.capacity() * size_of::<Keyword<'_>>();
        drop(self);
        ledger.release_memory(bytes);
    }
}

pub(in crate::recipe::text) struct Keyword<'a> {
    pub(in crate::recipe::text) field: &'static FieldDescriptor,
    pub(in crate::recipe::text) value: &'a Value,
    pub(in crate::recipe::text) span: TextSpan,
    pub(in crate::recipe::text) flattened: bool,
    pub(in crate::recipe::text) uniform_radius: bool,
    factor: Option<TextureFactor>,
}

impl Keyword<'_> {
    pub(in crate::recipe::text) fn rule(&self) -> Rule {
        self.factor
            .map_or_else(|| Rule::from_field(self.field, None), Rule::TextureFactor)
    }

    fn provides(&self, name: &str) -> bool {
        self.field.name == name || (self.uniform_radius && name == "radius_top")
    }
}

struct Named<'a> {
    name: Cow<'a, str>,
    value: &'a Value,
    span: TextSpan,
}

impl NamedCall {
    pub(in crate::recipe::text) fn bind<'a>(
        self,
        head: Token,
        args: &'a [Value],
        pipe_key: Option<&str>,
        source: &'a str,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<BoundCall<'a>, TextError> {
        let arity = args
            .iter()
            .take_while(|arg| !matches!(arg.kind, Form::NamedArg(..)))
            .count();
        let (positionals, named) = args.split_at(arity);
        let (keywords, flat) = self.keywords(named, source, ledger, control)?;
        let (slots, copy_first_to) = if positionals.is_empty() && !keywords.is_empty() {
            (&[][..], None)
        } else {
            let (layout, slots) =
                self.choose_layout(arity, pipe_key, &keywords)
                    .ok_or_else(|| {
                        TextError::coded(
                            "bzi.call_arity",
                            head.span,
                            format!("invalid positional arguments for {:?}", self.variant),
                        )
                    })?;
            (slots, layout.copy_first_to)
        };
        let bound = BoundCall {
            positionals,
            slots,
            copy_first_to,
            keywords,
            flat,
        };
        self.validate_binding(&bound, head, pipe_key, source)?;
        Ok(bound)
    }

    fn choose_layout(
        self,
        arity: usize,
        pipe_key: Option<&str>,
        named: &[Keyword<'_>],
    ) -> Option<(PositionalLayout, &'static [PositionalArg])> {
        // Preserve exact legacy signatures before considering omitted segments.
        if named.is_empty()
            && let Some(exact) = self.layout(arity, pipe_key)
        {
            return Some(exact);
        }
        let mut layouts = self.layouts.iter().filter_map(|&layout| {
            let args = layout.arguments(pipe_key)?;
            let (prefix, tail) = args.split_at_checked(arity)?;
            if matches!(tail.first(), Some(PositionalArg::Element(_, 1..)))
                || named.is_empty()
                    && tail
                        .iter()
                        .any(|arg| !inferred_segments(self.record, Some(self.variant), arg.key()))
            {
                return None;
            }
            Some((layout, prefix))
        });
        let fallback = layouts.clone().next();
        layouts
            .find(|(layout, args)| {
                !named.iter().any(|arg| {
                    args.iter().any(|slot| arg.provides(slot.key()))
                        || layout.copy_first_to.is_some_and(|key| arg.provides(key))
                })
            })
            .or(fallback)
    }

    fn keywords<'a>(
        self,
        args: &'a [Value],
        source: &'a str,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(Vec<Keyword<'a>>, Option<FlattenedRecord>), TextError> {
        if args.is_empty() {
            return Ok((Vec::new(), None));
        }
        let mut named = Vec::new();
        for argument in args {
            control.check()?;
            ledger.charge_work(1)?;
            let Form::NamedArg(token, value) = &argument.kind else {
                return Err(TextError::coded(
                    "bzi.named_argument",
                    argument.span,
                    "positional arguments must precede keyword arguments",
                ));
            };
            let name = decode_text(source, *token, ledger, control)?;
            push(
                &mut named,
                Named {
                    name,
                    value,
                    span: token.span,
                },
                ledger,
            )?;
        }
        let flat = flattened_record(self.record, Some(self.variant));
        let inner_variant = if let Some(flat) = flat
            && let Discriminator::Internal(tag) = bzi_record(flat.inner).discriminator
            && let Some(named) = named.iter().find(|named| named.name == tag.name)
            && let Form::Scalar(token) = named.value.kind
        {
            Some(decode_text(source, token, ledger, control)?)
        } else {
            None
        };
        let mut keywords: Vec<Keyword<'_>> = Vec::new();
        for arg in &named {
            control.check()?;
            ledger.charge_work(1)?;
            let factor = texture_factor(self.record, Some(self.variant), &arg.name);
            let key = factor.map_or(arg.name.as_ref(), |factor| factor.wire_key);
            let outer = lookup(self.record, Some(self.variant), key).filter(|field| {
                !matches!(bzi_record(self.record).discriminator,
                    Discriminator::Internal(tag) if tag.name == field.name)
            });
            let (field, flattened) = if let Some(field) = outer {
                (field, false)
            } else if let Some(field) =
                flat.and_then(|flat| lookup(flat.inner, inner_variant.as_deref(), &arg.name))
            {
                (field, true)
            } else {
                return Err(TextError::coded(
                    "bzi.unknown_field",
                    arg.span,
                    format!("unknown keyword field `{}` in `{}`", arg.name, self.variant),
                ));
            };
            let uniform_radius = uniform_radius(self.record, Some(self.variant), &arg.name);
            let conflict = keywords.iter().find_map(|prior| {
                if prior.flattened == flattened && prior.provides(field.name) {
                    Some(field.name)
                } else if uniform_radius && prior.provides("radius_top") {
                    Some("radius_top")
                } else {
                    None
                }
            });
            if let Some(key) = conflict {
                return Err(duplicate(key, arg.span));
            }
            push(
                &mut keywords,
                Keyword {
                    field,
                    value: arg.value,
                    span: arg.span,
                    flattened,
                    uniform_radius,
                    factor,
                },
                ledger,
            )?;
        }
        ledger.release_memory(named.capacity() * size_of::<Named<'_>>());
        let flat = flat.filter(|_| keywords.iter().any(|keyword| keyword.flattened));
        Ok((keywords, flat))
    }

    fn validate_binding(
        self,
        bound: &BoundCall<'_>,
        head: Token,
        pipe_key: Option<&str>,
        source: &str,
    ) -> Result<(), TextError> {
        for keyword in &bound.keywords {
            let key = keyword.field.name;
            if keyword.flattened {
                continue;
            }
            if pipe_key == Some(key) {
                return Err(TextError::coded(
                    "bzi.pipe_source",
                    keyword.span,
                    "piped stage already receives its input",
                ));
            }
            if bound.slots.iter().any(|slot| keyword.provides(slot.key())) {
                return Err(duplicate(key, keyword.span));
            }
            if let Some(key) = bound.copy_first_to.filter(|key| keyword.provides(key)) {
                return Err(duplicate(key, keyword.span));
            }
        }
        let provided = |name| {
            pipe_key == Some(name)
                || bound.copy_first_to == Some(name)
                || bound.slots.iter().any(|slot| slot.key() == name)
                || bound
                    .keywords
                    .iter()
                    .any(|keyword| !keyword.flattened && keyword.provides(name))
        };
        if let Some(flat) = bound.flat
            && provided(flat.outer.name)
        {
            return Err(TextError::invalid(
                head.span,
                "cannot mix flattened and nested record fields",
            ));
        }
        let is_null = |value: &Value| matches!(value.kind, Form::Scalar(token) if token.kind == Kind::Ident && token.text(source) == "null");
        if self.variant == "align"
            && !bound
                .keywords
                .iter()
                .any(|keyword| ALIGN_AXES.contains(&keyword.field.name) && !is_null(keyword.value))
        {
            return Err(TextError::coded(
                "bzi.missing_field",
                head.span,
                crate::recipe::ALIGN_AXES_REQUIRED,
            ));
        }
        if !bound.keywords.is_empty() {
            let descriptor = bzi_record(self.record);
            let local = descriptor
                .variant(self.variant)
                .map_or(&[][..], |variant| variant.fields);
            for field in descriptor.fields.iter().chain(local) {
                let generated = bound.flat.is_some_and(|flat| flat.outer.name == field.name)
                    || self.default_match_mode(head.text(source)) && field.name == "match_mode";
                if field.required
                    && !generated
                    && !provided(field.name)
                    && !inferred_segments(self.record, Some(self.variant), field.name)
                {
                    return Err(TextError::coded(
                        "bzi.missing_field",
                        head.span,
                        format!("missing required field `{}`", field.name),
                    ));
                }
            }
        }
        Ok(())
    }

    pub(in crate::recipe::text) fn default_match_mode(self, name: &str) -> bool {
        self.record == Record::SelectorFaceTag && name == "tag"
    }
}

fn lookup(record: Record, variant: Option<&str>, key: &str) -> Option<&'static FieldDescriptor> {
    let descriptor = bzi_record(record);
    let key = field_alias(record, variant, key).unwrap_or(key);
    super::super::record_field(descriptor, variant, key)
        .or_else(|| place_on_top_field(record, variant, key))
}

fn duplicate(key: &str, span: TextSpan) -> TextError {
    TextError::coded(
        "bzi.duplicate_field",
        span,
        format!("duplicate field `{key}`"),
    )
}
