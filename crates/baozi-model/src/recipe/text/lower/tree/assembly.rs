use super::*;

mod definitions;
mod scopes;

pub(in crate::recipe::text::lower) use scopes::AssemblyPrefix;

impl Lowerer<'_, '_> {
    pub(super) fn assembly_field<'v>(
        &mut self,
        fields: &'v [Field],
        key: &str,
    ) -> Result<Option<&'v Value>, TextError> {
        for field in fields {
            if self.raw_key(field) == key {
                return Ok(Some(&field.value));
            }
            if let Key::Token(token) = field.key
                && token.kind == Kind::String
                && token.text(self.source).contains('\\')
                && self.name(token)? == key
            {
                return Ok(Some(&field.value));
            }
        }
        Ok(None)
    }

    pub(super) fn assembly_placement(
        &mut self,
        fields: &[Field],
        call: &Value,
        id: usize,
        span: TextSpan,
    ) -> Result<Json, TextError> {
        let Form::Call(head, args) = &call.kind else {
            return Err(TextError::invalid(
                call.span,
                "expected a call to an assembly",
            ));
        };
        let prefix = self.assembly_prefix(fields, span)?;
        let roots_id = self.map.detached(self.ledger)?;
        let mut roots = self.call_assembly(*head, args, call.span, roots_id)?;
        if roots.is_empty() {
            return Err(TextError::coded(
                "bzi.assembly_roots",
                call.span,
                "assembly has no root placements",
            ));
        }
        let has_attach_or_joint = self.assembly_field(fields, "attach")?.is_some()
            || self.assembly_field(fields, "joint")?.is_some();
        let has_caller_transform = self.assembly_field(fields, "transform")?.is_some()
            || self.assembly_field(fields, "translate")?.is_some()
            || self.assembly_field(fields, "rotate")?.is_some()
            || self.assembly_field(fields, "rotate_deg")?.is_some()
            || self.assembly_field(fields, "scale")?.is_some();
        let inner_has_transform = roots
            .first()
            .and_then(Json::as_object)
            .is_some_and(|root| root.contains_key("transform"));
        let pivot = roots.len() > 1
            || (!has_attach_or_joint && inner_has_transform && has_caller_transform);
        let mut root = if pivot {
            self.ledger.charge_nodes(1)?;
            self.ledger.charge_instances(1)?;
            self.json_bytes.add(4)?; // Pivot object and children array delimiters.
            self.json_bytes.field("children", false)?;
            let children = self.map.key(id, "children", self.ledger)?;
            self.map.move_origin_tree(children, roots_id);
            let mut root = Map::new();
            self.insert_fixed(&mut root, "children", Json::Array(roots))?;
            root
        } else {
            self.map.promote_first_element(id, roots_id);
            let Json::Object(root) = roots.pop().expect("single assembly root") else {
                return Err(TextError::invalid(
                    call.span,
                    "expected an assembly root placement",
                ));
            };
            self.ledger
                .release_memory(product(roots.capacity(), size_of::<Json>())?);
            root
        };
        let had_joint = root.contains_key("joint");
        self.apply_assembly_fields(&mut root, id, fields, pivot)?;
        self.defer_assembly_prefix(id, prefix, span, !had_joint && root.contains_key("joint"))?;
        Ok(Json::Object(root))
    }

    fn assembly_prefix(&mut self, fields: &[Field], span: TextSpan) -> Result<String, TextError> {
        if let Some(value) = self.assembly_field(fields, "prefix")? {
            let Val::String(prefix) = self.eval(value)?.value else {
                return Err(TextError::invalid(
                    value.span,
                    "assembly prefix must be a string",
                ));
            };
            if !prefix.is_empty() && !super::super::super::lexer::plain_ident(&prefix) {
                return Err(TextError::coded(
                    "bzi.invalid_assembly_prefix",
                    value.span,
                    "assembly prefix must be empty or match [A-Za-z_][A-Za-z0-9_]*",
                ));
            }
            return Ok(prefix);
        }
        let index = self.next_assembly_prefix;
        self.next_assembly_prefix = index.checked_add(1).ok_or_else(overflow)?;
        self.counted_name(format_args!("assembly_{index}_"), span)
    }

    fn apply_assembly_fields(
        &mut self,
        root: &mut Map<String, Json>,
        id: usize,
        fields: &[Field],
        pivot: bool,
    ) -> Result<(), TextError> {
        let placement = Rule::Record(Record::Placement);
        let transform = Rule::Record(Record::Transform);
        for field in fields {
            let (key, key_span) = self.key(field, &field.value)?;
            let value = &field.value;
            match key.as_str() {
                "assembly" | "prefix" => {}
                "attach" | "joint" => {
                    if pivot {
                        return Err(TextError::coded(
                            "bzi.assembly_roots",
                            key_span,
                            "an assembly placement with `attach` or `joint` requires a single root",
                        ));
                    }
                    self.ensure_unique(root, &key, key_span)?;
                    let rule = placement.field_with_sibling(&key, None, |_| None);
                    self.argument_at(root, id, &key, value, rule, Some(key_span))?;
                }
                "transform" => {
                    let prior = if let Some(prior) = root.remove("transform") {
                        self.remove_json_bytes(&prior)?;
                        prior
                    } else {
                        self.json_bytes.field("transform", !root.is_empty())?;
                        Json::Null
                    };
                    let child = self.map.key(id, "transform", self.ledger)?;
                    let mut json = self.value(value, transform, child, Some(key_span))?;
                    if let (Json::Object(mut prior), Json::Object(current)) = (prior, &mut json) {
                        prior.retain(|component, _| !current.contains_key(component));
                        for (component, value) in prior {
                            self.json_bytes.field(&component, !current.is_empty())?;
                            self.json_bytes.value(&value)?;
                            current.insert(component, value);
                        }
                    }
                    self.insert(root, key, json)?;
                }
                "translate" | "rotate" | "rotate_deg" | "scale" => {
                    let child = self.map.key(id, "transform", self.ledger)?;
                    if !root.contains_key("transform") {
                        self.json_bytes.field("transform", !root.is_empty())?;
                        self.json_bytes.add(2)?;
                        self.origin(child, value.span, Some(key_span))?;
                        self.insert_fixed(root, "transform", Json::Object(Map::new()))?;
                    }
                    let current = root["transform"].as_object_mut().ok_or_else(|| {
                        TextError::invalid(value.span, "expected a transform record")
                    })?;
                    let component =
                        sugar::field_alias(Record::Transform, None, &key).unwrap_or(&key);
                    if let Some(prior) = current.get(component) {
                        self.remove_json_bytes(prior)?;
                    } else {
                        self.json_bytes.field(component, !current.is_empty())?;
                    }
                    let slot = self.map.key(child, component, self.ledger)?;
                    let rule = transform.field_with_sibling(component, None, |_| None);
                    let json = self.value(value, rule, slot, Some(key_span))?;
                    self.insert_fixed(current, component, json)?;
                }
                _ => {
                    return Err(TextError::coded(
                        "bzi.assembly_field",
                        key_span,
                        "unsupported assembly placement field",
                    ));
                }
            }
        }
        Ok(())
    }

    fn remove_json_bytes(&mut self, value: &Json) -> Result<(), ModelError> {
        let mut count = LoweredJsonBytes::new(self.json_bytes.len);
        count.value(value)?;
        self.json_bytes.len -= count.len;
        Ok(())
    }
}
