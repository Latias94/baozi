use std::collections::{BTreeMap, btree_map::Entry};
use std::fmt::Write;

use serde_json::{Map, Value as Json};

use crate::budget::{ModelLedger, overflow, product};
use crate::error::{ModelError, ModelErrorKind};
use crate::recipe::ParamValue;
use crate::recipe::params::NodeFields;

use super::lexer::{Kind, Token, plain_ident};
use super::parser::{Field, Form, Item, Key, Repeat, Statement, Value};
use super::rules::{Dimension, PLAIN, Record, Rule};
use super::{
    LoweredJsonBytes, TextError, TextOrigin, TextParseBudget, TextSourceMap, TextSpan,
    charge_map_entry, check_limit, push, reserve,
};

mod expand;
mod parameters;
mod shortcuts;
mod tree;

pub(super) struct Lowered {
    pub(super) value: Json,
    pub(super) overrides: BTreeMap<String, ParamValue>,
    pub(super) source_map: TextSourceMap,
    pub(super) json_bytes: usize,
}

pub(super) fn lower(
    source: &str,
    tokens: &[Token],
    statements: &[Item<Statement>],
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
) -> Result<Lowered, TextError> {
    let mut json_bytes = LoweredJsonBytes::new(limits.lowered_json_limit(ledger.budget()));
    let version = Json::from(1);
    json_bytes.add(2)?;
    json_bytes.field("schema_version", false)?;
    json_bytes.value(&version)?;
    let mut lowerer = Lowerer {
        source,
        tokens,
        ledger,
        limits,
        json_bytes,
        map: TextSourceMap::default(),
        scope: Vec::new(),
        parameters: BTreeMap::new(),
        placement_depth: 0,
    };
    lowerer.collect_parameters(statements)?;
    lowerer.preflight(statements)?;
    lowerer.map = TextSourceMap::new(lowerer.ledger)?;
    lowerer.origin(0, TextSpan::new(0, source.len()), None)?;
    let mut document = Map::new();
    lowerer.insert_fixed(&mut document, "schema_version", version)?;
    let mut overrides = BTreeMap::new();
    lowerer
        .statements(statements, &mut document, &mut overrides)
        .map_err(|mut error| {
            error
                .loop_iterations
                .extend(lowerer.scope.iter().map(|(_, value)| *value));
            error
        })?;
    Ok(Lowered {
        value: Json::Object(document),
        overrides,
        source_map: lowerer.map,
        json_bytes: lowerer.json_bytes.len,
    })
}

struct Lowerer<'a, 'ledger> {
    source: &'a str,
    tokens: &'a [Token],
    ledger: &'ledger mut ModelLedger,
    limits: &'a TextParseBudget,
    json_bytes: LoweredJsonBytes,
    map: TextSourceMap,
    scope: Vec<(&'a str, u64)>,
    parameters: BTreeMap<String, Dimension>,
    placement_depth: usize,
}

impl Lowerer<'_, '_> {
    fn statements(
        &mut self,
        items: &[Item<Statement>],
        root: &mut Map<String, Json>,
        overrides: &mut BTreeMap<String, ParamValue>,
    ) -> Result<(), TextError> {
        for item in items {
            self.ledger.charge_work(1)?;
            match item {
                Item::Entry(statement) => self.statement(statement, root, overrides)?,
                Item::For(repeat) => {
                    self.expand(repeat, |this, body| this.statements(body, root, overrides))?
                }
            }
        }
        Ok(())
    }

    fn statement(
        &mut self,
        statement: &Statement,
        root: &mut Map<String, Json>,
        overrides: &mut BTreeMap<String, ParamValue>,
    ) -> Result<(), TextError> {
        match statement {
            Statement::Name(value) => {
                self.ensure_unique(root, "name", value.span)?;
                self.json_bytes.field("name", !root.is_empty())?;
                let id = self.map.key(0, "name", self.ledger)?;
                let lowered = self.value(value, PLAIN, id, None)?;
                self.insert_fixed(root, "name", lowered)?;
            }
            Statement::Define { name, stages } => self.definition(*name, stages, root)?,
            Statement::Named {
                collection,
                name,
                value,
            } => {
                let key = self.name(*name)?;
                let rule = if *collection == "params" {
                    Rule::Record(Record::Parameter(self.parameters[&key]))
                } else {
                    Record::for_collection(collection)
                };
                self.named(root, collection, key, Some(name.span), value, rule)?;
            }
            Statement::Append { collection, value } => {
                let array = self
                    .collection(root, collection, Json::Array(Vec::new()))?
                    .as_array_mut()
                    .expect("known array");
                self.json_bytes.add(usize::from(!array.is_empty()))?;
                let id = self.map.key(0, collection, self.ledger)?;
                let index = self.map.index(id, array.len(), self.ledger)?;
                let item = self.value(value, Record::for_collection(collection), index, None)?;
                push(array, item, self.ledger)?;
            }
            Statement::Roots(value) => {
                let Form::Array(values) = &value.kind else {
                    return Err(TextError::invalid(
                        value.span,
                        "expected an array of root placements",
                    ));
                };
                let id = self.map.key(0, "roots", self.ledger)?;
                self.origin(id, value.span, None)?;
                let array = self
                    .collection(root, "roots", Json::Array(Vec::new()))?
                    .as_array_mut()
                    .expect("root array");
                self.elements(values, Record::for_collection("roots"), id, array)?;
            }
            Statement::Params(value) => self.params(root, value)?,
            Statement::Override { name, value } => self.param_override(overrides, *name, value)?,
        }
        Ok(())
    }

    fn named(
        &mut self,
        root: &mut Map<String, Json>,
        collection: &str,
        key: String,
        key_span: Option<TextSpan>,
        value: &Value,
        rule: Rule,
    ) -> Result<(), TextError> {
        let parent = self.map.key(0, collection, self.ledger)?;
        let map = self
            .collection(root, collection, Json::Object(Map::new()))?
            .as_object_mut()
            .expect("known map");
        self.ensure_unique(map, &key, key_span.unwrap_or(value.span))?;
        self.json_bytes.field(&key, !map.is_empty())?;
        let id = self.map.key(parent, &key, self.ledger)?;
        let item = self.value(value, rule, id, key_span)?;
        self.insert(map, key, item)?;
        Ok(())
    }

    fn definition(
        &mut self,
        token: Token,
        stages: &[Value],
        root: &mut Map<String, Json>,
    ) -> Result<(), TextError> {
        let name = self.name(token)?;
        let parent = self.map.key(0, "defs", self.ledger)?;
        let map = self
            .collection(root, "defs", Json::Object(Map::new()))?
            .as_object_mut()
            .expect("definitions map");
        let mut source: Option<String> = None;
        for (index, stage) in stages.iter().enumerate() {
            self.ledger
                .charge_nodes(1)
                .map_err(|error| TextError::at(error, stage.span))?;
            let key = if index + 1 == stages.len() {
                self.copy_string(&name)?
            } else {
                let capacity = name.len().checked_add(8 + 20).ok_or_else(overflow)?;
                self.ledger.charge_memory(capacity)?;
                let mut generated = String::with_capacity(capacity);
                write!(generated, "{name}.__pipe_{index}").expect("writing to String");
                generated
            };
            self.ensure_unique(map, &key, token.span)?;
            self.json_bytes.field(&key, !map.is_empty())?;
            let id = self.map.key(parent, &key, self.ledger)?;
            self.origin(id, stage.span, Some(token.span))?;
            let rule = Rule::Record(Record::Node);
            let item = match &stage.kind {
                Form::Tagged(op, fields) => {
                    self.record(fields, rule, id, Some(*op), source.as_deref())?
                }
                Form::Call(op, args) => self.node_call(*op, args, id, source.as_deref())?,
                _ => unreachable!("validated pipe stage"),
            };
            if index + 1 < stages.len() {
                source = Some(self.copy_string(&key)?);
            }
            self.insert(map, key, item)?;
        }
        Ok(())
    }

    fn scalar(&mut self, token: Token) -> Result<Json, TextError> {
        if token.kind == Kind::Ident {
            match token.text(self.source) {
                "true" => return Ok(Json::Bool(true)),
                "false" => return Ok(Json::Bool(false)),
                "null" => return Ok(Json::Null),
                name => {
                    if let Some(index) = self.loop_value(name) {
                        return Ok(Json::from(index));
                    }
                }
            }
        }
        self.name(token).map(Json::String)
    }

    fn key(&mut self, field: &Field, value: &Value) -> Result<(String, TextSpan), TextError> {
        match field.key {
            Key::Token(token) => self.name(token).map(|key| (key, token.span)),
            Key::Fixed(key) => Ok((self.copy_string(key)?, value.span)),
        }
    }

    fn require_pipe_source(&self, op: &str, span: TextSpan) -> Result<(), TextError> {
        if NodeFields::new(op).accepts_source() {
            Ok(())
        } else {
            Err(TextError::invalid(
                span,
                format!("operation {op:?} does not accept a pipe source"),
            ))
        }
    }

    fn ensure_unique(
        &self,
        map: &Map<String, Json>,
        key: &str,
        span: TextSpan,
    ) -> Result<(), TextError> {
        if map.contains_key(key) {
            Err(duplicate(key, span))
        } else {
            Ok(())
        }
    }

    fn collection<'m>(
        &mut self,
        map: &'m mut Map<String, Json>,
        key: &str,
        empty: Json,
    ) -> Result<&'m mut Json, ModelError> {
        if !map.contains_key(key) {
            self.json_bytes.field(key, !map.is_empty())?;
            self.json_bytes.value(&empty)?;
            self.insert_fixed(map, key, empty)?;
        }
        Ok(map.get_mut(key).expect("known collection"))
    }

    fn origin(
        &mut self,
        id: usize,
        span: TextSpan,
        key_span: Option<TextSpan>,
    ) -> Result<(), ModelError> {
        self.ledger
            .charge_buffer(self.scope.len(), size_of::<u64>())?;
        self.map.set_origin(
            id,
            TextOrigin {
                span,
                key_span,
                loop_iterations: self.scope.iter().map(|(_, value)| *value).collect(),
                expression_tokens: Vec::new(),
            },
        );
        Ok(())
    }

    fn generated_field(
        &mut self,
        object: &mut Map<String, Json>,
        parent: usize,
        key: &str,
        value: &str,
        span: TextSpan,
    ) -> Result<(), ModelError> {
        self.json_bytes.field(key, !object.is_empty())?;
        self.json_bytes.value(value)?;
        let id = self.map.key(parent, key, self.ledger)?;
        self.origin(id, span, None)?;
        let value = self.copy_string(value)?;
        self.insert_fixed(object, key, Json::String(value))
    }

    fn insert_fixed(
        &mut self,
        object: &mut Map<String, Json>,
        key: &str,
        value: Json,
    ) -> Result<(), ModelError> {
        let key = self.copy_string(key)?;
        self.insert(object, key, value)
    }

    fn insert(
        &mut self,
        object: &mut Map<String, Json>,
        key: String,
        value: Json,
    ) -> Result<(), ModelError> {
        // JSON bytes are counted before lowering child values, so a subtree
        // already accounts for its contents by the time it is inserted.
        charge_map_entry::<String, Json>(self.ledger)?;
        object.insert(key, value);
        Ok(())
    }

    fn copy_string(&mut self, text: &str) -> Result<String, ModelError> {
        self.ledger.charge_memory(text.len())?;
        Ok(text.to_owned())
    }

    fn check_unit(&self, token: Token, dimension: Dimension) -> Result<(), TextError> {
        super::units::split(token.text(self.source))
            .and_then(|(_, unit)| unit.map_or(Ok(()), |unit| super::units::check(unit, dimension)))
            .map_err(|error| TextError::at(error, token.span))
    }
}

fn duplicate(name: &str, span: TextSpan) -> TextError {
    TextError::at(
        ModelError::new(
            ModelErrorKind::DuplicateName,
            format!("duplicate name or key {name:?}"),
        ),
        span,
    )
}
