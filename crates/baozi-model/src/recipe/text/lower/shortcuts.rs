use super::*;

impl Lowerer<'_, '_> {
    pub(super) fn node_call(
        &mut self,
        token: Token,
        args: &[Value],
        id: usize,
        source: Option<&str>,
    ) -> Result<Json, TextError> {
        let name = token.text(self.source);
        let op = if name == "paint" {
            "paint_material"
        } else {
            name
        };
        let fields: &[&str] = match op {
            "box" | "chamfered_box" => return self.box_call(token, args, id, source),
            "cylinder" if args.len() == 3 => &["radius_bottom", "height", "segments"],
            "cylinder" => &["radius_bottom", "radius_top", "height", "segments"],
            "cone" => &["radius", "height", "segments"],
            "sphere" => &["radius", "segments_u", "segments_v"],
            "capsule" => &["radius", "cylinder_height", "segments_u", "segments_v"],
            "torus" => &[
                "major_radius",
                "minor_radius",
                "major_segments",
                "minor_segments",
            ],
            "external_part" | "external_solid" => &["logical_ref"],
            "paint_material" => &["source", "selector", "material"],
            "tag_faces" => &["source", "selector", "tag"],
            "mirror" => &["source", "axis"],
            _ => {
                return Err(TextError::invalid(
                    token.span,
                    format!("operation {name:?} requires a record"),
                ));
            }
        };
        let mut map = self.call_head(token, id, op, source)?;
        let fields = if source.is_some() {
            if args.len() == fields.len() {
                return Err(TextError::invalid(
                    args[0].span,
                    "a piped stage already has a source",
                ));
            }
            &fields[1..]
        } else {
            fields
        };
        if args.len() != fields.len() {
            return Err(arity(token, fields.len()));
        }
        let rule = Rule::Record(Record::Node);
        for (&field, value) in fields.iter().zip(args) {
            self.argument(
                &mut map,
                id,
                field,
                value,
                rule.field(field, op, Dimension::Other),
            )?;
        }
        if op == "cylinder" && args.len() == 3 {
            self.argument(
                &mut map,
                id,
                "radius_top",
                &args[0],
                Rule::Value(Dimension::Length),
            )?;
        }
        Ok(Json::Object(map))
    }

    fn box_call(
        &mut self,
        token: Token,
        args: &[Value],
        id: usize,
        source: Option<&str>,
    ) -> Result<Json, TextError> {
        let op = token.text(self.source);
        let chamfered = op == "chamfered_box";
        let mut map = self.call_head(token, id, op, source)?;
        let dimension = Rule::Value(Dimension::Length);
        let size_rule = Rule::Record(Record::Node).field("size", op, Dimension::Other);
        let extra = usize::from(chamfered);
        if args.len() == 1 + extra {
            self.argument(&mut map, id, "size", &args[0], size_rule)?;
        } else if args.len() == 3 + extra {
            self.json_bytes.field("size", !map.is_empty())?;
            self.json_bytes.add(2)?;
            let size = self.map.key(id, "size", self.ledger)?;
            self.origin(
                size,
                TextSpan::new(args[0].span.start, args[2].span.end),
                None,
            )?;
            let mut array = Vec::new();
            for arg in &args[..3] {
                self.json_bytes.add(usize::from(!array.is_empty()))?;
                let id = self.map.index(size, array.len(), self.ledger)?;
                let item = self.value(arg, dimension, id, None)?;
                push(&mut array, item, self.ledger)?;
            }
            self.insert_fixed(&mut map, "size", Json::Array(array))?;
        } else {
            return Err(arity(token, 3 + extra));
        }
        if chamfered {
            self.argument(
                &mut map,
                id,
                "chamfer",
                args.last().expect("inset argument"),
                dimension,
            )?;
        }
        Ok(Json::Object(map))
    }

    fn call_head(
        &mut self,
        token: Token,
        id: usize,
        op: &str,
        source: Option<&str>,
    ) -> Result<Map<String, Json>, TextError> {
        self.json_bytes.add(2)?;
        let mut map = Map::new();
        self.generated_field(&mut map, id, "op", op, token.span)?;
        if let Some(source) = source {
            self.require_pipe_source(op, token.span)?;
            self.generated_field(&mut map, id, "source", source, token.span)?;
        }
        Ok(map)
    }

    pub(super) fn value_call(
        &mut self,
        token: Token,
        args: &[Value],
        rule: Rule,
        id: usize,
    ) -> Result<Json, TextError> {
        self.json_bytes.add(2)?;
        let mut map = Map::new();
        let name = token.text(self.source);
        match (rule, name) {
            (Rule::Record(Record::Attach), "on_top") => {
                self.generated_field(&mut map, id, "kind", name, token.span)?;
                match args {
                    [] => {}
                    [gap] => {
                        self.argument(&mut map, id, "gap", gap, Rule::Value(Dimension::Length))?
                    }
                    _ => return Err(arity(token, 1)),
                }
            }
            (Rule::Record(Record::Attach), "socket") => {
                if !(2..=3).contains(&args.len()) {
                    return Err(arity(token, 2));
                }
                self.generated_field(&mut map, id, "kind", name, token.span)?;
                for (arg, key) in args[..2].iter().zip(["parent_socket", "child_socket"]) {
                    self.json_bytes.field(key, !map.is_empty())?;
                    let child = self.map.key(id, key, self.ledger)?;
                    let value = if matches!(arg.kind, Form::Scalar(_) | Form::Param(_)) {
                        self.json_bytes.add(2)?;
                        self.origin(child, arg.span, None)?;
                        let mut named = Map::new();
                        self.argument(&mut named, child, "named", arg, PLAIN)?;
                        Json::Object(named)
                    } else {
                        self.value(arg, Rule::Record(Record::SocketRef), child, None)?
                    };
                    self.insert_fixed(&mut map, key, value)?;
                }
                if let Some(gap) = args.get(2) {
                    self.argument(&mut map, id, "gap", gap, Rule::Value(Dimension::Length))?;
                }
            }
            (Rule::Record(Record::SocketRef), "named" | "anchor") => {
                let [arg] = args else {
                    return Err(arity(token, 1));
                };
                self.argument(&mut map, id, name, arg, PLAIN)?;
            }
            _ => {
                return Err(TextError::invalid(
                    token.span,
                    format!("unexpected positional form {name:?}"),
                ));
            }
        }
        Ok(Json::Object(map))
    }

    pub(super) fn on_top_literal(&mut self, span: TextSpan, id: usize) -> Result<Json, TextError> {
        self.json_bytes.add(2)?;
        let mut map = Map::new();
        self.generated_field(&mut map, id, "kind", "on_top", span)?;
        Ok(Json::Object(map))
    }

    fn argument(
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
        self.insert_fixed(map, key, value)?;
        Ok(())
    }
}

fn arity(token: Token, n: usize) -> TextError {
    TextError::invalid(
        token.span,
        format!("operation expects {n} positional arguments"),
    )
}
