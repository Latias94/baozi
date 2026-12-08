use super::*;
use crate::recipe::metadata::MutualExclusionGroup;
use crate::recipe::text::sugar;
use crate::recipe::text::sugar::positional::{profile_pipe_field, unsupported_profile_pipe};
use crate::recipe::text::types;

mod material;
mod operations;
mod segments;

pub(super) use material::PrivateAssets;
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
        let result = self.named_chain(&key, token, stages, local);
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
        token: Token,
        stages: &[Value],
        local: bool,
    ) -> Result<String, TextError> {
        let span = token.span;
        let result = self.lower_pipeline(stages, span, |this, index, stage| {
            let last = index + 1 == stages.len();
            Ok(if last {
                Some(Destination {
                    key: this.copy_string(key)?,
                    key_span: Some(span),
                    hidden: local,
                })
            } else if matches!(&stage.kind, Form::Call(..) | Form::Tagged(..)) {
                let limit = local.then_some(this.limits.max_def_name_bytes);
                let name = write_name(
                    format_args!("{key}.__pipe_{index}"),
                    span,
                    limit,
                    this.ledger,
                )?;
                Some(Destination {
                    key: name,
                    key_span: Some(span),
                    hidden: true,
                })
            } else {
                None
            })
        })?;
        let last = stages.last().map_or(span, |stage| stage.span);
        let Val::Shape(name) = result.value else {
            return Err(TextError::non_shape_definition(
                last,
                token.text(self.source),
                &result.ty,
            ));
        };
        if self.defs.contains_key(key) {
            Ok(name)
        } else {
            let dest = Destination {
                key: self.copy_string(key)?,
                key_span: Some(span),
                hidden: local,
            };
            self.alias(name, Some(dest), last)
        }
    }

    pub(super) fn pipe_expression(
        &mut self,
        stages: &[Value],
        span: TextSpan,
    ) -> Result<Typed, TextError> {
        self.lower_pipeline(stages, span, |_, _, _| Ok(None))
    }

    fn lower_pipeline(
        &mut self,
        stages: &[Value],
        span: TextSpan,
        mut destination: impl FnMut(&mut Self, usize, &Value) -> Result<Option<Destination>, TextError>,
    ) -> Result<Typed, TextError> {
        let mut input = None;
        for (index, stage) in stages.iter().enumerate() {
            let value = self.lower_stage(stage, input, |this| destination(this, index, stage))?;
            input = Some((value, stage.span));
        }
        input
            .map(|(value, _)| value)
            .ok_or_else(|| TextError::invalid(span, "empty pipeline"))
    }

    fn lower_stage(
        &mut self,
        mut stage: &Value,
        input: Option<(Typed, TextSpan)>,
        destination: impl FnOnce(&mut Self) -> Result<Option<Destination>, TextError>,
    ) -> Result<Typed, TextError> {
        while let Some((condition, operation)) = sugar::conditional_stage(stage, self.source)? {
            self.step(stage.span)?;
            let Some((value, _)) = &input else {
                return Err(TextError::coded(
                    "bzi.pipe_stage",
                    stage.span,
                    "`when` requires a pipe input",
                ));
            };
            if !matches!(value.ty, Ty::Shape | Ty::Profile | Ty::Frame) {
                return Err(TextError::coded(
                    "bzi.type_mismatch",
                    stage.span,
                    "`when` requires a shape, profile, or frame",
                ));
            }
            let value = self.eval(condition)?;
            if !eval::boolean(&value, condition.span)? {
                return Ok(input.expect("conditional stage has input").0);
            }
            stage = operation;
        }
        let name = match input {
            Some((
                Typed {
                    value: Val::Profile(profile),
                    ..
                },
                input_span,
            )) => {
                self.step(stage.span)?;
                if let Form::Call(head, args) = &stage.kind
                    && types::is_profile_operation(head.text(self.source))
                {
                    return self.eval_builtin_call(*head, args, Some(profile), stage.span);
                }
                if let Form::Tagged(head, fields) = &stage.kind
                    && types::is_profile_operation(head.text(self.source))
                {
                    let name = head.text(self.source);
                    let args =
                        types::profile_record_arguments(name, fields, self.source, head.span)?;
                    return self.eval_builtin_arguments(name, args, Some(profile), stage.span);
                }
                let dest = destination(self)?;
                self.profile_node(stage, profile, input_span, dest)?
            }
            Some((
                Typed {
                    value: Val::Frame(frame),
                    ..
                },
                _,
            )) => {
                self.step(stage.span)?;
                if let Form::Call(head, args) = &stage.kind
                    && sugar::frame_kind(head.text(self.source)).is_some()
                {
                    return self.eval_frame(*head, args, Some(frame), stage.span);
                }
                return Err(TextError::coded(
                    "bzi.pipe_stage",
                    stage.span,
                    "a frame pipe requires translate_frame or rotate_frame",
                ));
            }
            Some((value, span)) => {
                let Val::Shape(source) = value.value else {
                    return Err(TextError::coded(
                        "bzi.type_mismatch",
                        span,
                        format!(
                            "left side of `|` must be a shape, profile, or frame, found {}",
                            value.ty,
                        ),
                    ));
                };
                let dest = destination(self)?;
                self.geometry(stage, Some(&source), dest)?
            }
            None => {
                let is_node = match &stage.kind {
                    Form::Call(head, _) => {
                        let name = head.text(self.source);
                        !types::is_builtin(name)
                            && sugar::frame_kind(name).is_none()
                            && name != "polyline_3d"
                            && self.callable(*head).is_none()
                    }
                    Form::Tagged(head, _) => !matches!(head.text(self.source), "profile" | "path"),
                    _ => false,
                };
                if is_node {
                    let dest = destination(self)?;
                    self.geometry(stage, None, dest)?
                } else {
                    let value = self.eval(stage)?;
                    let Val::Shape(name) = value.value else {
                        return Ok(value);
                    };
                    let dest = destination(self)?;
                    self.alias(name, dest, stage.span)?
                }
            }
        };
        Ok(Typed {
            ty: Ty::Shape,
            value: Val::Shape(name),
        })
    }

    pub(super) fn geometry(
        &mut self,
        expr: &Value,
        upstream: Option<&str>,
        destination: Option<Destination>,
    ) -> Result<String, TextError> {
        let span = expr.span;
        self.control.check()?;
        match &expr.kind {
            Form::Call(head, args) => {
                let raw = head.text(self.source);
                if let Some(shortcut) = sugar::boolean_shortcut(raw) {
                    return self.boolean_node(shortcut, args, upstream, destination, span);
                }
                if let Some(shortcut) = sugar::transform_shortcut(raw) {
                    return self.transform_node(shortcut, args, upstream, destination, span);
                }
                if self.callable(*head).is_some() {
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
                let bytes = self.json_bytes.len;
                let mut json = self.eval_node_call(*head, args, id, upstream)?;
                self.lower_frame_operation(&mut json, bytes, span)?;
                self.complete_segments(&mut json, id, span)?;
                self.store_node(destination, json)
            }
            Form::Tagged(head, fields) => {
                let raw = head.text(self.source);
                let variant = sugar::bzi_node_op(raw).ok_or_else(|| {
                    TextError::invalid(head.span, format!("unknown shape operation {raw:?}"))
                })?;
                let destination = self.destination(destination, span, raw)?;
                let id = self.begin_definition(&destination, span)?;
                let bytes = self.json_bytes.len;
                let mut json = if raw == "attach_socket"
                    && let Some(group) = self.socket_gap_group(fields, id, span, upstream)?
                {
                    group
                } else {
                    self.record(
                        fields,
                        Rule::Record(Record::Node),
                        id,
                        Some(*head),
                        upstream,
                    )?
                };
                self.lower_frame_operation(&mut json, bytes, span)?;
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

    fn profile_node(
        &mut self,
        stage: &Value,
        profile: Json,
        input_span: TextSpan,
        destination: Option<Destination>,
    ) -> Result<String, TextError> {
        let head = match &stage.kind {
            Form::Call(head, _) | Form::Tagged(head, _) => *head,
            _ => {
                return Err(TextError::invalid(
                    stage.span,
                    "expected an operation after `|`",
                ));
            }
        };
        let name = head.text(self.source);
        let field = profile_pipe_field(name).ok_or_else(|| {
            TextError::coded("bzi.pipe_stage", head.span, unsupported_profile_pipe(name))
        })?;
        let profile = profile_pipe_argument(profile, name, input_span, self.ledger, self.control)?;
        let destination = self.destination(destination, stage.span, name)?;
        let id = self.begin_definition(&destination, stage.span)?;
        let mut json = match &stage.kind {
            Form::Call(_, args) => {
                let call = sugar::node_layouts(name).expect("profile transition layout");
                let bound = call.bind(
                    head,
                    args,
                    Some(field),
                    self.source,
                    self.ledger,
                    self.control,
                )?;
                let mut node = self.node_head(name, id, head.span)?;
                for (arg, slot) in bound.positionals.iter().zip(bound.slots) {
                    self.argument(
                        &mut node,
                        id,
                        slot.key(),
                        arg,
                        slot.rule(call.record, Some(call.variant)),
                    )?;
                }
                for keyword in &bound.keywords {
                    self.argument(
                        &mut node,
                        id,
                        keyword.field.name,
                        keyword.value,
                        Rule::from_field(keyword.field, None),
                    )?;
                }
                bound.release(self.ledger);
                Json::Object(node)
            }
            Form::Tagged(_, fields) => {
                self.record(fields, Rule::Record(Record::Node), id, Some(head), None)?
            }
            _ => unreachable!("validated profile transition"),
        };
        let node = json.as_object_mut().expect("geometry lowers to a record");
        self.generated_argument(node, id, field, profile, input_span)?;
        self.complete_segments(&mut json, id, stage.span)?;
        self.store_node(destination, json)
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
        let parent = self.charge_definition(destination, span)?;
        let id = self.map.key(parent, &destination.key, self.ledger)?;
        self.origin(id, span, destination.key_span)?;
        Ok(id)
    }

    fn charge_definition(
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
        Ok(self.map.key(0, "defs", self.ledger)?)
    }

    pub(super) fn store_assembly_definition(
        &mut self,
        original: &str,
        value: Json,
        span: TextSpan,
    ) -> Result<String, TextError> {
        let mut index = self.def_count;
        let key = loop {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            let key = self.counted_name(format_args!("__bzi.__assembly_def_{index}"), span)?;
            if !self.defs.contains_key(&key) && !self.authored_defs.contains_key(&key) {
                break key;
            }
            self.ledger.release_memory(key.capacity());
            index = index.checked_add(1).ok_or_else(overflow)?;
        };
        let destination = Destination {
            key,
            key_span: None,
            hidden: true,
        };
        let parent = self.charge_definition(&destination, span)?;
        self.json_bytes.value(&value)?;
        self.map
            .alias_key(parent, original, &destination.key, self.ledger)?;
        self.store_node(destination, value)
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

    pub(super) fn counted_name(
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
        self.finish_assembly_prefixes(root)?;
        let material_slots = self.finish_materials(root)?;
        self.finish_textures(root)?;
        if !self.defs.is_empty() {
            let defs = Json::Object(std::mem::take(&mut self.defs));
            self.insert_fixed(root, "defs", defs)?;
        }
        Ok(material_slots)
    }
}

fn profile_pipe_argument(
    profile: Json,
    op: &str,
    span: TextSpan,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Json, TextError> {
    let Json::Object(mut rings) = profile else {
        return Err(TextError::at(
            ModelError::new(
                ModelErrorKind::InvalidProfile,
                format!("{op} requires a single connected profile"),
            ),
            span,
        ));
    };
    if op == "extrude" {
        return Ok(Json::Object(rings));
    }
    if rings
        .get("holes")
        .and_then(Json::as_array)
        .is_some_and(|holes| !holes.is_empty())
    {
        return Err(TextError::at(
            ModelError::new(
                ModelErrorKind::InvalidProfile,
                "revolve requires a profile without holes",
            ),
            span,
        ));
    }
    // Match the profile vertex tolerance in metres when snapping radii to the axis.
    const AXIS_EPSILON: f64 = 1e-12;
    let mut outer = rings
        .remove("outer")
        .expect("normalized profile outer ring");
    let points = outer
        .as_array_mut()
        .expect("profile outer ring is an array");
    ledger.charge_work(points.len())?;
    for point in points.iter_mut() {
        control.check()?;
        let radius = point[0].as_f64().expect("normalized profile X coordinate");
        if radius < -AXIS_EPSILON {
            return Err(TextError::at(
                ModelError::new(
                    ModelErrorKind::InvalidProfile,
                    format!(
                        "revolve profile has negative X ({radius} m), beyond the {AXIS_EPSILON:e} m tolerance of the axis X = 0. Keep the profile on the X >= 0 side"
                    ),
                ),
                span,
            ));
        }
        if radius.abs() <= AXIS_EPSILON {
            point[0] = Json::from(0.0);
        }
    }
    points.dedup();
    Ok(outer)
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
    loops: &'a [expand::Iteration<'a>],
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
                if call.file == 0 {
                    write!(formatter, "{separator}__s{}", call.site)?;
                } else {
                    write!(formatter, "{separator}__m{}_s{}", call.file, call.site)?;
                }
                first = false;
            }
            if let Some((frame, site)) = self.loops.get(depth).zip(self.sites.get(depth)) {
                let index = frame.value;
                let separator = if first { "." } else { ".." };
                match index {
                    LoopIterValue::Signed(index) if index < 0 => {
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
