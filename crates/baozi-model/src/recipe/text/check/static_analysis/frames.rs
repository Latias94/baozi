use crate::recipe::metadata::RecordDescriptor;
use crate::recipe::text::sugar::{frame_field_alias, node_layouts};

use super::records::{RecordStack, RecordTask};
use super::*;

impl<'ast> Analyzer<'ast, '_, '_, '_> {
    pub(super) fn frame_call(
        &mut self,
        head: Token,
        args: &'ast [Value],
        pipe_key: Option<&'ast str>,
    ) -> Result<Fact, TextError> {
        let layout = node_layouts(self.text(head)).expect("frame constructor layout");
        self.call_fields(head, args, layout, pipe_key)?;
        Ok(Symbol::of(Ty::Frame))
    }

    pub(super) fn frame_slot(
        &mut self,
        value: &'ast Value,
        stack: &mut RecordStack<'ast>,
    ) -> Result<(), TextError> {
        let Form::Record(fields) = &value.kind else {
            let actual = self.natural(|analysis| analysis.expression(value))?;
            return self.require(&Ty::Frame, &actual, value.span);
        };
        let descriptor = RecordDescriptor::bzi_frame_spec();
        let mut variant = "explicit";
        for field in fields {
            self.tick(field.value.span)?;
            if self.decoded_key(field.key)? == "kind" {
                let Form::Scalar(token) = field.value.kind else {
                    return self.error(
                        "bzi.unknown_variant",
                        field.value.span,
                        "expected a literal frame kind",
                    );
                };
                variant = self.name(token);
                break;
            }
        }
        let Some(variant) = descriptor.variant(variant) else {
            return self.error("bzi.unknown_variant", value.span, "unknown frame kind");
        };
        let mut seen = 0u8;
        for field in fields.iter().rev() {
            self.tick(field.value.span)?;
            let key = self.decoded_key(field.key)?;
            if key == "kind" {
                continue;
            }
            let key = if variant.name == "explicit" {
                frame_field_alias(&key)
            } else {
                &key
            };
            let Some((index, slot)) = variant
                .fields
                .iter()
                .enumerate()
                .find(|(_, slot)| slot.name == key)
            else {
                self.error(
                    "bzi.unknown_field",
                    field.value.span,
                    format!("unknown field `{key}` in the `{}` frame", variant.name),
                )?;
                continue;
            };
            if seen & (1 << index) != 0 {
                self.error(
                    "bzi.duplicate_field",
                    field.value.span,
                    format!("duplicate frame field `{key}`"),
                )?;
            }
            seen |= 1 << index;
            if !slot.nullable || !self.is_null(&field.value) {
                self.queue(
                    stack,
                    RecordTask::Slot(&field.value, slot.slot, Some(slot.name)),
                )?;
            }
        }
        for (index, slot) in variant.fields.iter().enumerate() {
            if slot.required && seen & (1 << index) == 0 {
                self.error(
                    "bzi.missing_field",
                    value.span,
                    format!("missing frame field `{}`", slot.name),
                )?;
            }
        }
        Ok(())
    }
}
