use super::*;
use crate::recipe::text::sugar;
use crate::recipe::text::sugar::positional::{NamedCall, PositionalArg, positional_group};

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
        let layout = sugar::node_layouts(name).ok_or_else(|| {
            TextError::coded(
                "bzi.unknown_call",
                token.span,
                format!("unknown callable or geometry operation {name:?}"),
            )
        })?;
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
        if positional_group(name, args) {
            self.group_arguments(&mut map, id, args, token.span)?;
            return Ok(Json::Object(map));
        }
        self.call_fields(&mut map, token, args, id, layout, pipe_key)?;
        Ok(Json::Object(map))
    }

    fn group_arguments(
        &mut self,
        map: &mut Map<String, Json>,
        id: usize,
        args: &[Value],
        span: TextSpan,
    ) -> Result<(), TextError> {
        let rule =
            Rule::Record(Record::Node).field_with_sibling("children", Some("group"), |_| None);
        let children_id = self.map.key(id, "children", self.ledger)?;
        let mut children = Vec::new();
        for arg in args {
            let value = self.eval(arg)?;
            if args.len() == 1 && matches!(value.value, Val::Array(_)) {
                let array = self.typed_json(value, rule, arg.span)?;
                return self.generated_argument(map, id, "children", array, arg.span);
            }
            let child = self.typed_json(value, rule.element(), arg.span)?;
            let child_id = self.map.index(children_id, children.len(), self.ledger)?;
            self.origin(child_id, arg.span, None)?;
            push(&mut children, child, self.ledger)?;
        }
        self.generated_argument(map, id, "children", Json::Array(children), span)
    }

    pub(super) fn socket_gap_group(
        &mut self,
        fields: &[Field],
        id: usize,
        span: TextSpan,
        upstream: Option<&str>,
    ) -> Result<Option<Json>, TextError> {
        let mut keys = Vec::new();
        for field in fields {
            let key = self.key(field, &field.value)?;
            push(&mut keys, key, self.ledger)?;
        }
        let has_gap = keys.iter().any(|(key, _)| key == "gap");
        let result = if has_gap {
            Some(self.socket_gap_placements(fields, &keys, id, span, upstream)?)
        } else {
            None
        };
        self.ledger.release_memory(
            keys.capacity() * size_of::<(String, TextSpan)>()
                + keys.iter().map(|(key, _)| key.len()).sum::<usize>(),
        );
        Ok(result)
    }

    fn socket_gap_placements(
        &mut self,
        fields: &[Field],
        keys: &[(String, TextSpan)],
        id: usize,
        span: TextSpan,
        upstream: Option<&str>,
    ) -> Result<Json, TextError> {
        // Recipe v1 expresses a gapped socket mount as a nested placement.
        self.ledger.charge_nodes(2)?;
        self.ledger.charge_instances(2)?;
        let mut group = Map::new();
        let mut target = Map::new();
        let mut child = Map::new();
        let mut attach = Map::new();
        self.json_bytes.add(5 * 2 + 2)?; // Two arrays and four records.
        self.generated_field(&mut group, id, "op", "group", span)?;
        let children = self.map.key(id, "children", self.ledger)?;
        let target_id = self.map.index(children, 0, self.ledger)?;
        let nested = self.map.key(target_id, "children", self.ledger)?;
        let child_id = self.map.index(nested, 0, self.ledger)?;
        let attach_id = self.map.key(child_id, "attach", self.ledger)?;
        self.origin(target_id, span, None)?;
        self.origin(child_id, span, None)?;
        self.generated_field(&mut attach, attach_id, "kind", "socket", span)?;
        if let Some(upstream) = upstream {
            self.generated_field(&mut target, target_id, "source", upstream, span)?;
        }
        let rule = Rule::Record(Record::Node);
        for (field, (key, key_span)) in fields.iter().zip(keys) {
            let (record, parent, name) = match key.as_str() {
                "target" => (&mut target, target_id, "source"),
                "target_name" => (&mut target, target_id, "name"),
                "child" => (&mut child, child_id, "source"),
                "child_name" => (&mut child, child_id, "name"),
                "target_socket" => (&mut attach, attach_id, "parent_socket"),
                "child_socket" => (&mut attach, attach_id, "child_socket"),
                "gap" => (&mut attach, attach_id, "gap"),
                _ => {
                    return Err(TextError::invalid(
                        *key_span,
                        format!("unknown attach_socket field {key:?}"),
                    ));
                }
            };
            self.ensure_unique(record, name, *key_span)?;
            let rule = sugar::socket_gap_field(Record::Node, Some("attach_socket"), key)
                .map_or_else(
                    || rule.field_with_sibling(key, Some("attach_socket"), |_| None),
                    |gap| Rule::from_field(gap, None),
                );
            self.argument_at(record, parent, name, &field.value, rule, Some(*key_span))?;
        }
        for (record, key, authored) in [
            (&target, "source", "target"),
            (&child, "source", "child"),
            (&attach, "parent_socket", "target_socket"),
            (&attach, "child_socket", "child_socket"),
        ] {
            if record.get(key).is_none_or(Json::is_null) {
                return Err(TextError::coded(
                    "bzi.missing_field",
                    span,
                    format!("missing required field `{authored}`"),
                ));
            }
        }
        self.json_bytes.field("attach", !child.is_empty())?;
        self.insert_fixed(&mut child, "attach", Json::Object(attach))?;
        self.json_bytes.field("children", !target.is_empty())?;
        self.ledger.charge_buffer(2, size_of::<Json>())?;
        self.insert_fixed(
            &mut target,
            "children",
            Json::Array(vec![Json::Object(child)]),
        )?;
        self.json_bytes.field("children", true)?;
        self.insert_fixed(
            &mut group,
            "children",
            Json::Array(vec![Json::Object(target)]),
        )?;
        Ok(Json::Object(group))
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
            self.call_fields(&mut payload, token, args, child, call, None)?;
            self.insert_fixed(&mut map, call.variant, Json::Object(payload))?;
            return Ok(Json::Object(map));
        }
        if let Some(tag) = rule.tag() {
            self.generated_field(&mut map, id, tag, call.variant, token.span)?;
        }
        self.call_fields(&mut map, token, args, id, call, None)?;
        Ok(Json::Object(map))
    }

    pub(super) fn call_fields(
        &mut self,
        map: &mut Map<String, Json>,
        token: Token,
        args: &[Value],
        id: usize,
        call: NamedCall,
        pipe_key: Option<&str>,
    ) -> Result<(), TextError> {
        let bound = call.bind(
            token,
            args,
            pipe_key,
            self.source,
            self.ledger,
            self.control,
        )?;
        let mut pending: Option<(&str, Vec<Json>)> = None;
        for (&field, value) in bound.slots.iter().zip(bound.positionals) {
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
        if let Some(key) = bound.copy_first_to {
            let rule =
                Rule::Record(call.record).field_with_sibling(key, Some(call.variant), |_| None);
            self.argument(map, id, key, &bound.positionals[0], rule)?;
        }
        let mut flat = if let Some(flat) = bound.flat {
            self.json_bytes.field(flat.outer.name, !map.is_empty())?;
            self.json_bytes.add(2)?;
            let child = self.map.key(id, flat.outer.name, self.ledger)?;
            self.origin(child, token.span, None)?;
            Some((flat.outer.name, child, Map::new()))
        } else {
            None
        };
        let mut deform_anchor = None;
        for keyword in &bound.keywords {
            if keyword.flattened
                && keyword.field.name == "anchor"
                && bound.flat.is_some_and(|flat| flat.inner == Record::Deform)
            {
                deform_anchor = Some(keyword.value);
                continue;
            }
            let rule = keyword.rule();
            let (parent, object) = if keyword.flattened {
                let (_, parent, object) = flat.as_mut().expect("flattened keyword");
                (*parent, object)
            } else {
                (id, &mut *map)
            };
            self.argument_at(
                object,
                parent,
                keyword.field.name,
                keyword.value,
                rule,
                Some(keyword.span),
            )?;
            if keyword.uniform_radius {
                self.copy_uniform_radius(object, parent, keyword.value.span, keyword.span)?;
            }
        }
        if let Some((key, _, mut object)) = flat {
            if let Some(anchor) = deform_anchor {
                self.lower_deform_anchor(&mut object, anchor)?;
            }
            self.insert_fixed(map, key, Json::Object(object))?;
        }
        if call.default_match_mode(token.text(self.source)) && !map.contains_key("match_mode") {
            self.generated_field(map, id, "match_mode", "any", token.span)?;
        }
        bound.release(self.ledger);
        Ok(())
    }

    pub(super) fn lower_deform_anchor(
        &mut self,
        deform: &mut Map<String, Json>,
        value: &Value,
    ) -> Result<(), TextError> {
        let Form::Scalar(token) = value.kind else {
            return Err(sugar::invalid_deform_anchor(value.span));
        };
        let anchor = self.name(token)?;
        let kind = deform.get_mut("kind");
        if let Some(name) = sugar::deform_anchor_variant(
            kind.as_deref().and_then(Json::as_str),
            &anchor,
            value.span,
        )? {
            // The anchor itself has no wire field. Bill only the longer kind token.
            self.json_bytes.add(name.len() - "bend".len())?;
            *kind.expect("validated bend kind") = Json::String(self.copy_string(name)?);
        }
        Ok(())
    }

    pub(super) fn copy_uniform_radius(
        &mut self,
        map: &mut Map<String, Json>,
        parent: usize,
        span: TextSpan,
        key_span: TextSpan,
    ) -> Result<(), TextError> {
        let source = &map["radius_bottom"];
        self.json_bytes.field("radius_top", true)?;
        self.json_bytes.value(source)?;
        super::super::decode::charge_decode(self.ledger, source)?;
        let value = source.clone();
        let id = self.map.key(parent, "radius_top", self.ledger)?;
        self.origin(id, span, Some(key_span))?;
        self.insert_fixed(map, "radius_top", value)?;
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
        self.argument_at(map, parent, key, value, rule, None)
    }

    pub(super) fn argument_at(
        &mut self,
        map: &mut Map<String, Json>,
        parent: usize,
        key: &str,
        value: &Value,
        rule: Rule,
        key_span: Option<TextSpan>,
    ) -> Result<(), TextError> {
        self.json_bytes.field(key, !map.is_empty())?;
        let id = self.map.key(parent, key, self.ledger)?;
        let value = self.value(value, rule, id, key_span)?;
        Ok(self.insert_fixed(map, key, value)?)
    }
}
