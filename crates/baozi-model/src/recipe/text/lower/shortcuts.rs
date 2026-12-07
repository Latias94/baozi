use super::*;
use crate::recipe::text::sugar;
use crate::recipe::text::sugar::positional::{NamedCall, PositionalArg};

impl Lowerer<'_, '_> {
    pub(super) fn node_call(
        &mut self,
        token: Token,
        args: &[Value],
        id: usize,
        source: Option<&str>,
    ) -> Result<Json, TextError> {
        let name = token.text(self.source);
        let op = sugar::positional_node_name(name);
        let pipe_key = if source.is_some() {
            self.require_pipe_source(op, token.span)?;
            sugar::pipe_input(op).map(|field| field.name)
        } else {
            None
        };
        let mut map = Map::new();
        self.json_bytes.add(2)?;
        self.generated_field(&mut map, id, "op", op, token.span)?;
        if let Some((key, source)) = pipe_key.zip(source) {
            self.generated_field(&mut map, id, key, source, token.span)?;
        }
        let layout = sugar::node_layouts(name).ok_or_else(|| {
            TextError::invalid(token.span, format!("operation {name:?} requires a record"))
        })?;
        if layout.variant == "align" {
            let arguments =
                sugar::align_arguments(token, args, pipe_key.is_some(), self.source, |name| {
                    self.name(name)
                })?;
            self.positional(&mut map, token, arguments.operands, id, layout, pipe_key)?;
            for axis in arguments.axes.into_iter().flatten() {
                let rule = Rule::Record(layout.record).field_with_sibling(
                    axis.axis,
                    Some(layout.variant),
                    |_| None,
                );
                self.json_bytes.field(axis.axis, true)?;
                let child = self.map.key(id, axis.axis, self.ledger)?;
                let value = self.value(axis.value, rule, child, Some(axis.key_span))?;
                self.insert_fixed(&mut map, axis.axis, value)?;
            }
        } else {
            self.positional(&mut map, token, args, id, layout, pipe_key)?;
        }
        Ok(Json::Object(map))
    }

    pub(super) fn value_call(
        &mut self,
        token: Token,
        args: &[Value],
        rule: Rule,
        id: usize,
    ) -> Result<Json, TextError> {
        let name = token.text(self.source);
        let Some(call) = rule
            .record_kind()
            .and_then(|record| sugar::value_layouts(record, name))
        else {
            return Err(TextError::invalid(
                token.span,
                format!("unexpected positional form {name:?}"),
            ));
        };
        self.json_bytes.add(2)?;
        let mut map = Map::new();
        if Some(call.record) != rule.record_kind() {
            self.json_bytes.field(call.variant, false)?;
            self.json_bytes.add(2)?;
            let child = self.map.key(id, call.variant, self.ledger)?;
            self.origin(child, token.span, None)?;
            let mut payload = Map::new();
            self.positional(&mut payload, token, args, child, call, None)?;
            self.insert_fixed(&mut map, call.variant, Json::Object(payload))?;
            return Ok(Json::Object(map));
        }
        if let Some(tag) = rule.tag() {
            self.generated_field(&mut map, id, tag, call.variant, token.span)?;
        }
        self.positional(&mut map, token, args, id, call, None)?;
        Ok(Json::Object(map))
    }

    fn positional(
        &mut self,
        map: &mut Map<String, Json>,
        token: Token,
        args: &[Value],
        id: usize,
        call: NamedCall,
        pipe_key: Option<&str>,
    ) -> Result<(), TextError> {
        let (layout, fields) = call.layout(args.len(), pipe_key).ok_or_else(|| {
            TextError::invalid(
                token.span,
                format!("invalid positional arguments for {:?}", call.variant),
            )
        })?;
        let mut pending: Option<(&str, Vec<Json>)> = None;
        for (&field, value) in fields.iter().zip(args) {
            let key = field.key();
            if let PositionalArg::Element(_, index) = field {
                if index == 0 {
                    self.json_bytes.field(key, !map.is_empty())?;
                    self.json_bytes.add(2)?;
                    pending = Some((key, Vec::new()));
                }
                let (_, array) = pending.as_mut().expect("consecutive positional tuple");
                let parent = self.map.key(id, key, self.ledger)?;
                self.origin(parent, value.span, None)?;
                let child = self.map.index(parent, index, self.ledger)?;
                self.json_bytes.add(usize::from(index != 0))?;
                let item = self.value(
                    value,
                    field.rule(call.record, Some(call.variant)),
                    child,
                    None,
                )?;
                push(array, item, self.ledger)?;
            } else {
                if let Some((key, array)) = pending.take() {
                    self.insert_fixed(map, key, Json::Array(array))?;
                }
                let rule = sugar::socket_pipe(call.variant)
                    .and_then(|socket| socket.gap)
                    .filter(|gap| gap.name == key)
                    .map_or_else(
                        || field.rule(call.record, Some(call.variant)),
                        |gap| Rule::from_field(gap, None),
                    );
                if let Some(named_rule) = field.implicit_named_rule(call.record, Some(call.variant))
                    && matches!(value.kind, Form::Scalar(_) | Form::Param(_))
                {
                    self.json_bytes.field(key, !map.is_empty())?;
                    self.json_bytes.add(2)?;
                    let child = self.map.key(id, key, self.ledger)?;
                    self.origin(child, value.span, None)?;
                    let mut socket = Map::new();
                    self.argument(&mut socket, child, "named", value, named_rule)?;
                    self.insert_fixed(map, key, Json::Object(socket))?;
                } else {
                    self.argument(map, id, key, value, rule)?;
                }
            }
        }
        if let Some((key, array)) = pending {
            self.insert_fixed(map, key, Json::Array(array))?;
        }
        if let Some(key) = layout.copy_first_to {
            let rule =
                Rule::Record(call.record).field_with_sibling(key, Some(call.variant), |_| None);
            self.argument(map, id, key, &args[0], rule)?;
        }
        Ok(())
    }

    pub(super) fn on_top_literal(&mut self, span: TextSpan, id: usize) -> Result<Json, TextError> {
        self.json_bytes.add(2)?;
        let mut map = Map::new();
        self.generated_field(&mut map, id, "kind", "on_top", span)?;
        Ok(Json::Object(map))
    }

    pub(super) fn argument(
        &mut self,
        map: &mut Map<String, Json>,
        parent: usize,
        key: &str,
        value: &Value,
        rule: Rule,
    ) -> Result<(), TextError> {
        self.json_bytes.field(key, !map.is_empty())?;
        let id = self.map.key(parent, key, self.ledger)?;
        let value = self.value(value, rule, id, None)?;
        Ok(self.insert_fixed(map, key, value)?)
    }
}
