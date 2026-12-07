use super::*;
use crate::recipe::metadata::{self, MutualExclusionGroup};
use crate::recipe::text::sugar;

mod material;
mod operations;
mod segments;

pub(super) use segments::DEFAULT_CHORD_TOL;

pub(super) struct Destination {
    key: String,
    key_span: Option<TextSpan>,
    hidden: bool,
}

impl<'a> Lowerer<'a, '_> {
    pub(super) fn definition(&mut self, token: Token, stages: &[Value]) -> Result<(), TextError> {
        let authored = self.name(token)?;
        let local = self.in_part();
        if local {
            self.check_new_name(token)?;
        }
        let key = if local {
            self.hidden_name(token.span, &authored)?
        } else {
            self.copy_string(&authored)?
        };
        if self.defs.contains_key(&key) {
            return Err(duplicate(&key, token.span));
        }
        let saved = if local {
            None
        } else {
            let owner = self.copy_string(&key)?;
            self.owner.replace(owner)
        };
        let result = self.named_chain(&key, token.span, stages, local);
        if !local {
            self.owner = saved;
        }
        let name = result?;
        if local {
            push(
                &mut self.bindings,
                (
                    authored,
                    Typed {
                        ty: Ty::Shape,
                        value: Val::Shape(name),
                    },
                ),
                self.ledger,
            )?;
        }
        Ok(())
    }

    fn named_chain(
        &mut self,
        key: &str,
        span: TextSpan,
        stages: &[Value],
        local: bool,
    ) -> Result<String, TextError> {
        let mut upstream = None;
        for (index, stage) in stages.iter().enumerate() {
            let last = index + 1 == stages.len();
            let dest = if last {
                Some(Destination {
                    key: self.copy_string(key)?,
                    key_span: Some(span),
                    hidden: local,
                })
            } else if matches!(&stage.kind, Form::Call(..) | Form::Tagged(..)) {
                let limit = local.then_some(self.limits.max_def_name_bytes);
                let name = write_name(
                    format_args!("{key}.__pipe_{index}"),
                    span,
                    limit,
                    self.ledger,
                )?;
                Some(Destination {
                    key: name,
                    key_span: Some(span),
                    hidden: true,
                })
            } else {
                None
            };
            upstream = Some(self.geometry(stage, upstream.as_deref(), dest)?);
        }
        upstream.ok_or_else(|| TextError::invalid(span, "empty shape definition"))
    }

    pub(super) fn geometry(
        &mut self,
        expr: &Value,
        upstream: Option<&str>,
        destination: Option<Destination>,
    ) -> Result<String, TextError> {
        let span = expr.span;
        self.control.check()?;
        if let Form::Pipe(stages) = &expr.kind {
            let mut destination = destination;
            let mut source = upstream.map(|name| self.copy_string(name)).transpose()?;
            for (index, stage) in stages.iter().enumerate() {
                let dest = if index + 1 == stages.len() {
                    destination.take()
                } else {
                    None
                };
                source = Some(self.geometry(stage, source.as_deref(), dest)?);
            }
            return source.ok_or_else(|| TextError::invalid(span, "empty geometry pipe"));
        }
        match &expr.kind {
            Form::Call(head, args) => {
                let raw = head.text(self.source);
                if let Some(shortcut) = sugar::boolean_shortcut(raw) {
                    return self.boolean_node(shortcut, args, upstream, destination, span);
                }
                if let Some(shortcut) = sugar::transform_shortcut(raw) {
                    return self.transform_node(shortcut, args, upstream, destination, span);
                }
                if self.callables.contains_key(raw) {
                    if upstream.is_some() {
                        return Err(TextError::invalid(
                            span,
                            "a callable needs explicit positional arguments",
                        ));
                    }
                    let value = self.call(*head, args, span)?;
                    let name = shape_name(value, span)?;
                    return self.alias(name, destination, span);
                }
                let destination = self.destination(destination, span, raw)?;
                let id = self.begin_definition(&destination, span)?;
                let mut json = self.node_call(*head, args, id, upstream)?;
                self.complete_segments(&mut json, id, span)?;
                self.store_node(destination, json)
            }
            Form::Tagged(head, fields) => {
                let raw = head.text(self.source);
                let variant = metadata::node_op(raw).ok_or_else(|| {
                    TextError::invalid(head.span, format!("unknown shape operation {raw:?}"))
                })?;
                let destination = self.destination(destination, span, raw)?;
                let id = self.begin_definition(&destination, span)?;
                let mut json = self.record(
                    fields,
                    Rule::Record(Record::Node),
                    id,
                    Some(*head),
                    upstream,
                )?;
                if raw == "align"
                    && !variant.fields.iter().any(|field| {
                        matches!(
                            field.mutual_exclusion_group,
                            Some(MutualExclusionGroup::AtLeastOne(_))
                        ) && json.get(field.name).is_some_and(|value| !value.is_null())
                    })
                {
                    return Err(TextError::coded(
                        "bzi.missing_field",
                        head.span,
                        crate::recipe::ALIGN_AXES_REQUIRED,
                    ));
                }
                self.complete_segments(&mut json, id, span)?;
                self.store_node(destination, json)
            }
            _ if upstream.is_none() => {
                let value = self.eval(expr)?;
                let name = shape_name(value, span)?;
                self.alias(name, destination, span)
            }
            _ => Err(TextError::invalid(span, "expected an operation after `|`")),
        }
    }

    fn alias(
        &mut self,
        source: String,
        destination: Option<Destination>,
        span: TextSpan,
    ) -> Result<String, TextError> {
        let Some(destination) = destination else {
            return Ok(source);
        };
        let id = self.begin_definition(&destination, span)?;
        let mut json = self.node_head("transform", id, span)?;
        self.generated_field(&mut json, id, "source", &source, span)?;
        self.json_bytes.field("transform", true)?;
        self.json_bytes.add(2)?;
        self.insert_fixed(&mut json, "transform", Json::Object(Map::new()))?;
        self.store_node(destination, Json::Object(json))
    }

    fn destination(
        &mut self,
        destination: Option<Destination>,
        span: TextSpan,
        tag: &str,
    ) -> Result<Destination, TextError> {
        match destination {
            Some(destination) => Ok(destination),
            None => Ok(Destination {
                key: self.hidden_name(span, tag)?,
                key_span: None,
                hidden: true,
            }),
        }
    }

    fn begin_definition(
        &mut self,
        destination: &Destination,
        span: TextSpan,
    ) -> Result<usize, TextError> {
        let key = &destination.key;
        if self.defs.contains_key(key)
            || destination.hidden && self.authored_defs.contains_key(key.as_str())
        {
            return Err(duplicate(key, destination.key_span.unwrap_or(span)));
        }
        self.ledger
            .charge_nodes(1)
            .map_err(|error| TextError::at(error, span))?;
        if self.def_count == 0 {
            self.json_bytes.field("defs", true)?;
            self.json_bytes.add(2)?;
        }
        self.json_bytes.field(key, self.def_count != 0)?;
        self.def_count += 1;
        let parent = self.map.key(0, "defs", self.ledger)?;
        let id = self.map.key(parent, key, self.ledger)?;
        self.origin(id, span, destination.key_span)?;
        Ok(id)
    }

    fn node_head(
        &mut self,
        op: &str,
        id: usize,
        span: TextSpan,
    ) -> Result<Map<String, Json>, TextError> {
        self.json_bytes.add(2)?;
        let mut node = Map::new();
        self.generated_field(&mut node, id, "op", op, span)?;
        Ok(node)
    }

    fn store_node(&mut self, destination: Destination, value: Json) -> Result<String, TextError> {
        if self.defs.contains_key(&destination.key) {
            return Err(duplicate(
                &destination.key,
                destination.key_span.unwrap_or(TextSpan::new(0, 0)),
            ));
        }
        let key = self.copy_string(&destination.key)?;
        charge_map_entry::<String, Json>(self.ledger)?;
        self.defs.insert(key, value);
        Ok(destination.key)
    }

    fn hidden_name(&mut self, span: TextSpan, tag: &str) -> Result<String, TextError> {
        let site = self.site_ordinal(syntax::SiteKind::Def, span)?;
        let path = HiddenName {
            owner: self.owner.as_deref().unwrap_or("__bzi"),
            loops: &self.scope,
            sites: &self.loop_sites,
            calls: &self.calls,
            site,
            tag,
        };
        write_name(
            format_args!("{path}"),
            span,
            Some(self.limits.max_def_name_bytes),
            self.ledger,
        )
    }

    fn counted_name(
        &mut self,
        name: std::fmt::Arguments<'_>,
        span: TextSpan,
    ) -> Result<String, TextError> {
        write_name(
            name,
            span,
            Some(self.limits.max_def_name_bytes),
            self.ledger,
        )
    }

    pub(super) fn finish_graph(
        &mut self,
        root: &mut Map<String, Json>,
    ) -> Result<Vec<u32>, TextError> {
        let material_slots = self.finish_materials(root)?;
        if !self.defs.is_empty() {
            let defs = Json::Object(std::mem::take(&mut self.defs));
            self.insert_fixed(root, "defs", defs)?;
        }
        Ok(material_slots)
    }
}

pub(super) fn shape_name(value: Typed, span: TextSpan) -> Result<String, TextError> {
    match value.value {
        Val::Shape(name) => Ok(name),
        _ => Err(TextError::coded(
            "bzi.type_mismatch",
            span,
            format!("expected shape, found {}", value.ty),
        )),
    }
}

struct HiddenName<'a> {
    owner: &'a str,
    loops: &'a [(&'a str, LoopIterValue)],
    sites: &'a [usize],
    calls: &'a [CallFrame<'a>],
    site: usize,
    tag: &'a str,
}

impl std::fmt::Display for HiddenName<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.owner)?;
        let mut calls = self.calls.iter().peekable();
        let mut first = true;
        for depth in 0..=self.loops.len() {
            while calls.peek().is_some_and(|call| call.loop_depth == depth) {
                let call = calls.next().expect("peeked call");
                let separator = if first { "." } else { ".." };
                write!(formatter, "{separator}__s{}", call.site)?;
                first = false;
            }
            if let Some(((_, index), site)) = self.loops.get(depth).zip(self.sites.get(depth)) {
                let separator = if first { "." } else { ".." };
                match index {
                    LoopIterValue::Signed(index) if *index < 0 => {
                        write!(formatter, "{separator}__l{site}_m{}", index.unsigned_abs())?
                    }
                    _ => write!(formatter, "{separator}__l{site}_{index}")?,
                }
                first = false;
            }
        }
        let separator = if first { "." } else { ".." };
        write!(formatter, "{separator}__d{}_{}", self.site, self.tag)
    }
}

fn write_name(
    arguments: std::fmt::Arguments<'_>,
    span: TextSpan,
    limit: Option<usize>,
    ledger: &mut ModelLedger,
) -> Result<String, TextError> {
    struct Count(usize);
    impl Write for Count {
        fn write_str(&mut self, value: &str) -> std::fmt::Result {
            self.0 = self.0.checked_add(value.len()).ok_or(std::fmt::Error)?;
            Ok(())
        }
    }
    let mut count = Count(0);
    count.write_fmt(arguments).map_err(|_| overflow())?;
    if let Some(limit) = limit {
        check_limit(count.0, limit, "expanded definition name bytes")
            .map_err(|error| TextError::at(error, span))?;
    }
    ledger.charge_memory(count.0)?;
    let mut name = String::with_capacity(count.0);
    name.write_fmt(arguments).expect("writing to String");
    Ok(name)
}
