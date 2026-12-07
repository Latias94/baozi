use crate::recipe::metadata::{RecordKind, SlotDescriptor};
use crate::recipe::text::parser::Conditional;

use super::records::{RecordStack, RecordTask};
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Element {
    Slot(&'static SlotDescriptor),
    Placement,
    Dynamic,
}

pub(super) enum SpliceTask<'ast> {
    Scoped(&'ast [Item<Value>], Element),
    Items(&'ast [Item<Value>], Element, Option<usize>),
    Continue(&'ast [Item<Value>], Element, Option<usize>),
    CloseScope,
    Multiply(Option<usize>),
    OtherBranch(&'ast Conditional<Value>, Element, Option<bool>),
    Select(Option<bool>, Option<usize>),
    RequireCount(TextSpan, usize, Element),
}

impl<'ast> Analyzer<'ast, '_, '_, '_> {
    pub(super) fn queue_splice(
        &mut self,
        stack: &mut RecordStack<'ast>,
        task: SpliceTask<'ast>,
    ) -> Result<(), TextError> {
        self.queue(stack, RecordTask::Splice(task))
    }

    pub(super) fn splice_task(
        &mut self,
        task: SpliceTask<'ast>,
        count: &mut Option<usize>,
        stack: &mut RecordStack<'ast>,
    ) -> Result<(), TextError> {
        // A finished item list leaves its cardinality for the next continuation.
        match task {
            SpliceTask::Scoped(items, element) => {
                self.open_scope()?;
                self.queue_splice(stack, SpliceTask::CloseScope)?;
                self.queue_splice(stack, SpliceTask::Items(items, element, Some(0)))?;
            }
            SpliceTask::Items(items, element, previous) => {
                self.splice_items(items, element, previous, count, stack)?;
            }
            SpliceTask::Continue(items, element, previous) => {
                let sum = previous.zip(*count).and_then(|(a, b)| a.checked_add(b));
                self.queue_splice(stack, SpliceTask::Items(items, element, sum))?;
            }
            SpliceTask::CloseScope => self.close_scope(true)?,
            SpliceTask::Multiply(iterations) => {
                *count = match (*count, iterations) {
                    (Some(0), _) | (_, Some(0)) => Some(0),
                    (Some(body), Some(iterations)) => body.checked_mul(iterations),
                    _ => None,
                };
            }
            SpliceTask::OtherBranch(branch, element, condition) => {
                self.queue_splice(stack, SpliceTask::Select(condition, *count))?;
                self.queue_splice(stack, SpliceTask::Scoped(&branch.no, element))?;
            }
            SpliceTask::Select(condition, yes) => {
                *count = match condition {
                    Some(true) => yes,
                    Some(false) => *count,
                    None if yes == *count => yes,
                    None => None,
                };
            }
            SpliceTask::RequireCount(span, required, element) => {
                if *count != Some(required) {
                    let (code, message) = match element {
                        Element::Slot(_) => (
                            "bzi.type_mismatch",
                            "array must have the required fixed length",
                        ),
                        Element::Placement => (
                            "bzi.if_value",
                            "each branch must produce exactly one placement",
                        ),
                        Element::Dynamic => unreachable!("dynamic field has no known shape"),
                    };
                    self.error(code, span, message)?;
                }
            }
        }
        Ok(())
    }

    fn splice_items(
        &mut self,
        mut items: &'ast [Item<Value>],
        element: Element,
        previous: Option<usize>,
        count: &mut Option<usize>,
        stack: &mut RecordStack<'ast>,
    ) -> Result<(), TextError> {
        while let Some((first, rest)) = items.split_first() {
            items = rest;
            match first {
                Item::Entry(value) => {
                    self.tick(value.span)?;
                    let sum = previous.and_then(|n| n.checked_add(1));
                    self.queue_splice(stack, SpliceTask::Items(rest, element, sum))?;
                    let task = match element {
                        Element::Slot(slot) => RecordTask::Slot(value, *slot, slot.dimension),
                        Element::Placement => RecordTask::Value(value, RecordKind::Placement),
                        Element::Dynamic => RecordTask::Dynamic(value),
                    };
                    return self.queue(stack, task);
                }
                Item::Let { name, ty, value } => {
                    self.tick(name.span)?;
                    self.let_binding(*name, ty.as_ref(), value)?;
                }
                Item::Assert { condition, message } => {
                    self.tick(condition.span)?;
                    self.assertion(condition, message.as_ref())?;
                }
                Item::If(branch) => {
                    let condition = self.condition(&branch.condition)?;
                    self.queue_splice(stack, SpliceTask::Continue(rest, element, previous))?;
                    self.queue_splice(stack, SpliceTask::OtherBranch(branch, element, condition))?;
                    return self.queue_splice(stack, SpliceTask::Scoped(&branch.yes, element));
                }
                Item::For(repeat) => {
                    let (ty, iterations) = self.loop_header(repeat)?;
                    self.open_scope()?;
                    self.bind(repeat.variable, Role::Loop, ty)?;
                    self.queue_splice(stack, SpliceTask::Continue(rest, element, previous))?;
                    self.queue_splice(stack, SpliceTask::Multiply(iterations))?;
                    self.queue_splice(stack, SpliceTask::CloseScope)?;
                    return self.queue_splice(stack, SpliceTask::Scoped(&repeat.body, element));
                }
            }
        }
        *count = previous;
        Ok(())
    }
}
