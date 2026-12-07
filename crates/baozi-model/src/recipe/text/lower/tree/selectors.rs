use super::*;
use sugar::{Selector, Terms, selector_expression};

pub(super) struct SelectorFrame<'v> {
    terms: Vec<&'v Value>,
    rule: Rule,
    id: usize,
    values: Vec<Json>,
}

impl Lowerer<'_, '_> {
    pub(super) fn selector<'v>(
        &mut self,
        selector: Selector<'v>,
        rule: Rule,
        parent: usize,
        span: TextSpan,
        tasks: &mut Vec<Task<'v>>,
    ) -> Result<(), TextError> {
        let key = match selector {
            Selector::Not(_) => "not",
            Selector::Many(key, _) => key,
        };
        self.json_bytes.add(2)?;
        self.json_bytes.field(key, false)?;
        let id = self.map.key(parent, key, self.ledger)?;
        let key = self.copy_string(key)?;
        push(tasks, Task::ExternalTag(key), self.ledger)?;
        match selector {
            Selector::Not(value) => push(
                tasks,
                Task::Value {
                    value,
                    rule,
                    id,
                    key_span: None,
                },
                self.ledger,
            )?,
            Selector::Many(key, terms) => {
                self.json_bytes.add(2)?;
                self.origin(id, span, None)?;
                let mut terms = self.flatten_selector_terms(key, terms)?;
                terms.reverse();
                push(
                    tasks,
                    Task::SelectorTerms(SelectorFrame {
                        terms,
                        rule,
                        id,
                        values: Vec::new(),
                    }),
                    self.ledger,
                )?;
            }
        }
        Ok(())
    }

    fn flatten_selector_terms<'v>(
        &mut self,
        key: &str,
        terms: Terms<'v>,
    ) -> Result<Vec<&'v Value>, TextError> {
        let mut pending = Vec::new();
        let mut output = Vec::new();
        terms.visit_reverse(|value| Ok(push(&mut pending, value, self.ledger)?))?;
        while let Some(value) = pending.pop() {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            match selector_expression(value, self.source) {
                Some(Selector::Many(nested, terms)) if nested == key => {
                    terms.visit_reverse(|value| Ok(push(&mut pending, value, self.ledger)?))?;
                }
                _ => push(&mut output, value, self.ledger)?,
            }
        }
        self.ledger
            .release_memory(pending.capacity() * size_of::<&Value>());
        Ok(output)
    }

    pub(super) fn selector_term<'v>(
        &mut self,
        mut frame: SelectorFrame<'v>,
        result: &mut Option<Json>,
        tasks: &mut Vec<Task<'v>>,
    ) -> Result<(), TextError> {
        if let Some(value) = result.take() {
            push(&mut frame.values, value, self.ledger)?;
        }
        if let Some(value) = frame.terms.pop() {
            self.json_bytes.add(usize::from(!frame.values.is_empty()))?;
            let id = self.map.index(frame.id, frame.values.len(), self.ledger)?;
            let rule = frame.rule;
            push(tasks, Task::SelectorTerms(frame), self.ledger)?;
            push(
                tasks,
                Task::Value {
                    value,
                    rule,
                    id,
                    key_span: None,
                },
                self.ledger,
            )?;
        } else {
            self.ledger
                .release_memory(frame.terms.capacity() * size_of::<&Value>());
            *result = Some(Json::Array(frame.values));
        }
        Ok(())
    }
}
