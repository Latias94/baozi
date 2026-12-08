use std::collections::{BTreeMap, btree_map::Entry};
use std::fmt::Write;

use serde_json::{Map, Value as Json};

use crate::budget::{ModelLedger, overflow, product};
use crate::error::{ModelError, ModelErrorKind};
use crate::recipe::{ParamValue, TemplateBudget, UpAxis};

use super::check::{Diagnostics, analyze, boundary_type};
use super::lexer::{Kind, Token};
use super::modules::{Namespaces, Program};
use super::parser::{
    Callable, CallableKind, Conditional, Field, Form, Item, Key, Repeat, RepeatInput, Statement,
    Value,
};
use super::sugar::{Dimension, PLAIN, Record, Rule};
use super::types::{Dim, Ty, Typed, Val};
use super::{
    CsgControl, LoopIterValue, LoweredJsonBytes, Overrides, TextCheckStats, TextError, TextOrigin,
    TextParseBudget, TextSourceMap, TextSpan, charge_map_entry, check_limit, push, reserve,
};

use geometry::PrivateAssets;

mod eval;
mod expand;
mod frames;
mod geometry;
mod options;
mod parameters;
mod shortcuts;
mod syntax;
mod tree;

#[cfg(test)]
mod tests;

pub(super) struct Lowered {
    pub(super) value: Json,
    pub(super) overrides: BTreeMap<String, ParamValue>,
    pub(super) selected: BTreeMap<String, ParamValue>,
    pub(super) material_slots: Vec<u32>,
    pub(super) source_map: TextSourceMap,
    pub(super) stats: TextCheckStats,
}

#[derive(Clone, Copy)]
pub(super) struct Options<'a> {
    pub(super) limits: &'a TextParseBudget,
    pub(super) template_limits: &'a TemplateBudget,
    pub(super) control: CsgControl<'a>,
    pub(super) external: Overrides<'a>,
    pub(super) default_up_axis: UpAxis,
}

impl<'a> Options<'a> {
    pub(super) fn new(
        limits: &'a TextParseBudget,
        template_limits: &'a TemplateBudget,
        control: CsgControl<'a>,
        external: Overrides<'a>,
    ) -> Self {
        Self {
            limits,
            template_limits,
            control,
            external,
            default_up_axis: UpAxis::PosZ,
        }
    }
}

pub(super) fn lower<'a>(
    program: &'a Program<'_>,
    ledger: &mut ModelLedger,
    options: Options<'a>,
    mut diagnostics: Option<&mut Diagnostics<'_>>,
) -> Result<Option<Lowered>, TextError> {
    let source = &program.source;
    let statements = &program.document.statements;
    let version = Json::from(1);
    let mut lowerer = Lowerer::new(program, ledger, options);
    lowerer.json_bytes.add(2)?;
    lowerer.json_bytes.field("schema_version", false)?;
    lowerer.json_bytes.value(&version)?;
    lowerer.configure_chord_tolerance(statements)?;
    lowerer.site_ordinals =
        syntax::build_site_ordinals(statements, lowerer.ledger, lowerer.control)?;
    lowerer.map = TextSourceMap::new(lowerer.ledger)?;
    lowerer.origin(
        0,
        TextSpan::new(0, program.modules.entry_len(source.len())),
        None,
    )?;
    let mut document = Map::new();
    lowerer.insert_fixed(&mut document, "schema_version", version)?;
    lowerer.lower_up_axis(statements, options.default_up_axis, &mut document)?;
    let overrides = match lowerer.hoist(
        statements,
        &mut document,
        options.external,
        diagnostics.is_some(),
    ) {
        Ok(overrides) => overrides,
        Err(error)
            if !matches!(
                error.error.kind,
                ModelErrorKind::BudgetExceeded
                    | ModelErrorKind::Cancelled
                    | ModelErrorKind::DeadlineExceeded
            ) && diagnostics.is_some() =>
        {
            diagnostics
                .as_deref_mut()
                .expect("check mode")
                .error(error, lowerer.ledger)?;
            BTreeMap::new()
        }
        Err(error) => return Err(error),
    };
    if let Some(diagnostics) = diagnostics {
        if !lowerer.analyze(program, diagnostics)? {
            return Ok(None);
        }
    } else if syntax::contains_natural(statements, source) {
        lowerer.analyze(program, &mut Diagnostics::fail_fast(source))?;
    }
    lowerer.statements(statements, &mut document)?;
    let material_slots = lowerer.finish_graph(&mut document)?;
    Ok(Some(Lowered {
        value: Json::Object(document),
        overrides,
        selected: lowerer.selected,
        material_slots,
        source_map: lowerer.map,
        stats: lowerer.stats,
    }))
}

struct Lowerer<'a, 'ledger> {
    source: &'a str,
    tokens: &'a [Token],
    modules: &'a Namespaces,
    ledger: &'ledger mut ModelLedger,
    limits: &'a TextParseBudget,
    template_limits: &'a TemplateBudget,
    control: CsgControl<'a>,
    json_bytes: LoweredJsonBytes,
    map: TextSourceMap,
    scope: Vec<expand::Iteration<'a>>,
    loop_sites: Vec<usize>,
    parameters: BTreeMap<String, Dim>,
    param_types: BTreeMap<String, Ty>,
    selected: BTreeMap<String, ParamValue>,
    callables: BTreeMap<(usize, &'a str), &'a Callable>,
    authored_defs: BTreeMap<String, TextSpan>,
    authored_materials: BTreeMap<String, TextSpan>,
    defs: Map<String, Json>,
    def_count: usize,
    private_materials: PrivateAssets,
    private_textures: PrivateAssets,
    bindings: Vec<(String, Typed)>,
    globals: BTreeMap<usize, BTreeMap<String, Typed>>,
    binding_base: usize,
    loop_base: usize,
    calls: Vec<CallFrame<'a>>,
    owner: Option<String>,
    local_depth: usize,
    stats: TextCheckStats,
    expression_types: BTreeMap<(usize, usize), Ty>,
    placement_depth: usize,
    next_assembly_prefix: usize,
    assembly_prefixes: Vec<tree::AssemblyPrefix>,
    site_ordinals: BTreeMap<(syntax::SiteKind, usize, usize), usize>,
    chord_tol: f64,
}

impl<'a, 'ledger> Lowerer<'a, 'ledger> {
    fn new(
        program: &'a Program<'_>,
        ledger: &'ledger mut ModelLedger,
        options: Options<'a>,
    ) -> Self {
        let json_bytes = LoweredJsonBytes::new(options.limits.lowered_json_limit(ledger.budget()));
        Self {
            source: &program.source,
            tokens: &program.document.tokens,
            modules: &program.modules,
            ledger,
            limits: options.limits,
            template_limits: options.template_limits,
            control: options.control,
            json_bytes,
            map: TextSourceMap::default(),
            scope: Vec::new(),
            loop_sites: Vec::new(),
            parameters: BTreeMap::new(),
            param_types: BTreeMap::new(),
            selected: BTreeMap::new(),
            callables: BTreeMap::new(),
            authored_defs: BTreeMap::new(),
            authored_materials: BTreeMap::new(),
            defs: Map::new(),
            def_count: 0,
            private_materials: PrivateAssets::default(),
            private_textures: PrivateAssets::default(),
            bindings: Vec::new(),
            globals: BTreeMap::new(),
            binding_base: 0,
            loop_base: 0,
            calls: Vec::new(),
            owner: None,
            local_depth: 0,
            stats: TextCheckStats::default(),
            expression_types: BTreeMap::new(),
            placement_depth: 0,
            next_assembly_prefix: 0,
            assembly_prefixes: Vec::new(),
            site_ordinals: BTreeMap::new(),
            chord_tol: geometry::DEFAULT_CHORD_TOL,
        }
    }
}

pub(super) fn parameter_declarations(
    program: &Program<'_>,
    ledger: &mut ModelLedger,
    options: Options<'_>,
) -> Result<BTreeMap<String, crate::recipe::ParamDecl>, TextError> {
    let mut lowerer = Lowerer::new(program, ledger, options);
    lowerer.map = TextSourceMap::new(lowerer.ledger)?;
    let statements = &program.document.statements;
    let mut document = Map::new();
    lowerer.json_bytes.add(2)?;
    lowerer.collect_parameters(statements)?;
    for item in statements {
        match item {
            Item::Entry(Statement::Named {
                collection: "params",
                name,
                value,
            }) => {
                let key = lowerer.name(*name)?;
                let rule = Rule::Parameter(lowerer.parameters[&key]);
                lowerer.named(&mut document, "params", key, Some(name.span), value, rule)?;
            }
            Item::Entry(Statement::Params(value)) => lowerer.params(&mut document, value)?,
            _ => (),
        }
    }
    let Some(params) = document.get("params").and_then(Json::as_object) else {
        return Ok(BTreeMap::new());
    };
    check_limit(
        params.len(),
        options.template_limits.max_params,
        "parameter declarations",
    )?;
    params
        .iter()
        .map(|(name, value)| {
            options.control.check()?;
            super::decode::charge_decode(lowerer.ledger, value)?;
            let decl = super::decode::declaration(&lowerer.map, name, value)?;
            charge_map_entry::<String, crate::recipe::ParamDecl>(lowerer.ledger)?;
            Ok((lowerer.copy_string(name)?, decl))
        })
        .collect()
}

struct CallFrame<'a> {
    name: &'a str,
    file: usize,
    site: usize,
    span: TextSpan,
    kind: CallableKind,
    loop_depth: usize,
}

impl<'a> Lowerer<'a, '_> {
    pub(super) fn site_ordinal(
        &self,
        kind: syntax::SiteKind,
        span: TextSpan,
    ) -> Result<usize, TextError> {
        self.site_ordinals
            .get(&(kind, span.start, span.end))
            .copied()
            .ok_or_else(|| TextError::invalid(span, "missing static expansion site"))
    }
    fn analyze(
        &mut self,
        program: &Program<'_>,
        diagnostics: &mut Diagnostics<'_>,
    ) -> Result<bool, TextError> {
        analyze(
            program,
            &self.param_types,
            self.limits,
            self.ledger,
            self.control,
            diagnostics,
        )?;
        self.expression_types = diagnostics.take_expression_types();
        Ok(!diagnostics.has_error())
    }

    fn statements(
        &mut self,
        items: &'a [Item<Statement>],
        root: &mut Map<String, Json>,
    ) -> Result<(), TextError> {
        for item in items {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            let result = match item {
                Item::Entry(statement) => self.statement(statement, root),
                Item::For(repeat) => self.expand(repeat, |this, body| this.statements(body, root)),
                Item::If(branch) => {
                    let values = self.active_branch(branch)?;
                    self.with_scope(|this| this.statements(values, root))
                }
                Item::Let { name, ty, value } => self.let_binding(*name, ty.as_ref(), value),
                Item::Assert { condition, message } => self.assertion(condition, message.as_ref()),
            };
            result.map_err(|error| self.locate_loop(error))?;
        }
        Ok(())
    }

    fn statement(
        &mut self,
        statement: &'a Statement,
        root: &mut Map<String, Json>,
    ) -> Result<(), TextError> {
        match statement {
            Statement::Name(value) => {
                self.ensure_unique(root, "name", value.span)?;
                self.json_bytes.field("name", !root.is_empty())?;
                let id = self.map.key(0, "name", self.ledger)?;
                if let Form::Scalar(token) = value.kind
                    && token.kind == Kind::Ident
                    && self.loop_value(token.text(self.source)).is_some()
                {
                    return Err(TextError::invalid(
                        value.span,
                        "recipe name must be a string, not a loop index",
                    ));
                }
                let rule = Rule::Record(Record::Recipe).field("name", "", Dimension::Other);
                let lowered = self.value(value, rule, id, None)?;
                self.insert_fixed(root, "name", lowered)?;
            }
            Statement::Define { name, stages } => self.definition(*name, stages)?,
            Statement::Named {
                collection,
                name,
                value,
            } => {
                if *collection != "params" {
                    let key = self.asset_declaration(*name)?;
                    self.named(
                        root,
                        collection,
                        key,
                        Some(name.span),
                        value,
                        Rule::for_collection(collection),
                    )?;
                }
            }
            Statement::Append { collection, value } => {
                let array = self
                    .collection(root, collection, Json::Array(Vec::new()))?
                    .as_array_mut()
                    .expect("known array");
                let id = self.map.key(0, collection, self.ledger)?;
                self.append_value(value, collection, id, array)?;
            }
            Statement::Roots(value) => {
                let id = self.map.key(0, "roots", self.ledger)?;
                let array = self
                    .collection(root, "roots", Json::Array(Vec::new()))?
                    .as_array_mut()
                    .expect("root array");
                self.append_roots(value, id, array)?;
            }
            Statement::Let { name, ty, value } => self.let_binding(*name, ty.as_ref(), value)?,
            Statement::Assert { condition, message } => {
                self.assertion(condition, message.as_ref())?
            }
            Statement::Expression(value) => {
                self.eval(value)?;
            }
            Statement::Use { .. }
            | Statement::Params(_)
            | Statement::ChordTolerance(_)
            | Statement::UpAxis(_)
            | Statement::Override { .. }
            | Statement::Callable(_) => {}
        }
        Ok(())
    }

    fn callable(&self, token: Token) -> Option<&'a Callable> {
        self.callables
            .get(&self.modules.symbol(token.span, token.text(self.source)))
            .copied()
    }

    fn asset_declaration(&mut self, token: Token) -> Result<String, TextError> {
        let file = self.modules.file_at(token.span);
        let name = self.name(token)?;
        if file == 0 {
            Ok(name)
        } else {
            self.module_asset_name(file, &name, token.span)
        }
    }

    fn module_asset_name(
        &mut self,
        file: usize,
        name: &str,
        span: TextSpan,
    ) -> Result<String, TextError> {
        let name = format!("~__module_{file}.{name}");
        check_limit(
            name.len(),
            self.limits.max_def_name_bytes,
            "module asset name bytes",
        )
        .map_err(|error| TextError::at(error, span))?;
        self.ledger.charge_memory(name.len())?;
        Ok(name)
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

    fn scalar(&mut self, token: Token) -> Result<Json, TextError> {
        if token.kind == Kind::Ident {
            match token.text(self.source) {
                "true" => return Ok(Json::Bool(true)),
                "false" => return Ok(Json::Bool(false)),
                "null" => return Ok(Json::Null),
                name => {
                    if let Some(index) = self.loop_value(name) {
                        return Ok(iteration_json(index));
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
        if super::sugar::pipe_input(op).is_some() {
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
                loop_iterations: self
                    .scope
                    .iter()
                    .map(|frame| frame.value.legacy())
                    .collect(),
                expression_tokens: Vec::new(),
            },
        );
        let mut context = Vec::new();
        for frame in &self.scope {
            self.ledger.charge_memory(frame.label.len())?;
            push(
                &mut context,
                (frame.label.to_owned(), frame.value),
                self.ledger,
            )?;
        }
        self.map.set_iteration_context(id, context);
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

fn iteration_json(index: LoopIterValue) -> Json {
    match index {
        LoopIterValue::Signed(value) => Json::from(value),
        LoopIterValue::Unsigned(value) => Json::from(value),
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
