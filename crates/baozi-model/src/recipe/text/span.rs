use std::collections::BTreeMap;
use std::fmt;

use crate::budget::ModelLedger;
use crate::error::{ModelError, ModelErrorKind, ModelErrorSubject};
use crate::recipe::{InstanceNode, NodeDef, Recipe};

use super::{LoopIterValue, charge_map_entry, push};

mod frame_errors;

/// Half-open UTF-8 byte offsets into the original BZI text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSpan {
    /// First byte of the span.
    pub start: usize,
    /// First byte after the span.
    pub end: usize,
}

impl TextSpan {
    pub(super) const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// Returns the position of the first byte if it is a character boundary in `source`.
    pub fn start_position(self, source: &str) -> Option<TextPosition> {
        Self::position(source, self.start)
    }

    /// Returns the position immediately after the span if it is a character boundary in `source`.
    pub fn end_position(self, source: &str) -> Option<TextPosition> {
        Self::position(source, self.end)
    }

    fn position(source: &str, offset: usize) -> Option<TextPosition> {
        let prefix = source.get(..offset)?;
        let mut line = 1;
        let mut column = 1;
        let mut after_cr = false;
        for ch in prefix.strip_prefix('\u{feff}').unwrap_or(prefix).chars() {
            match ch {
                '\r' => {
                    line += 1;
                    column = 1;
                }
                '\n' if after_cr => {}
                '\n' => {
                    line += 1;
                    column = 1;
                }
                _ => column += 1,
            }
            after_cr = ch == '\r';
        }
        Some(TextPosition { line, column })
    }
}

/// A 1-based Unicode scalar position in the original source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextPosition {
    /// Line number, treating CRLF as a single line break.
    pub line: usize,
    /// Scalar column number, excluding a leading BOM.
    pub column: usize,
}

/// One decoded object key or array index in a lowered Recipe v1 path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum PathSegment {
    /// Decoded key with all punctuation retained.
    Key(String),
    /// Zero-based array index after expansion.
    Index(usize),
}

/// The correspondence between a rewritten expression token and the authored token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpressionTokenSpan {
    /// Token byte offsets in the lowered `$expr` string.
    pub lowered: TextSpan,
    /// Token byte offsets in the original source.
    pub source: TextSpan,
}

/// Source context for a value in the lowered recipe or embedded overrides.
#[derive(Debug, PartialEq, Eq)]
pub struct TextOrigin {
    /// Source bytes that supplied the value. Use [`TextSourceMap::module_span`] for module offsets.
    pub span: TextSpan,
    /// Original source bytes for the key, when a key was authored.
    pub key_span: Option<TextSpan>,
    /// Active loop variable values in outermost-to-innermost order.
    pub loop_iterations: Vec<u64>,
    /// Mappings for generated `$expr` tokens, in lowered byte order.
    pub expression_tokens: Vec<ExpressionTokenSpan>,
}

impl TextOrigin {
    fn expression_span(&self, offset: usize) -> TextSpan {
        self.expression_tokens
            .iter()
            .find(|token| offset < token.lowered.end)
            .or_else(|| self.expression_tokens.last())
            .map_or(self.span, |token| token.source)
    }
}

/// Source positions indexed by decoded paths. Historical JSON templates have no BZI map.
#[derive(Debug, Default)]
pub struct TextSourceMap {
    nodes: Vec<SourceNode>,
    pub(super) modules: Vec<super::modules::ModuleSite>,
}

#[derive(Debug, Default)]
struct SourceNode {
    origin: Option<TextOrigin>,
    face_span: Option<TextSpan>,
    assembly_scope: Option<usize>,
    iteration_context: Vec<(String, LoopIterValue)>,
    keys: BTreeMap<String, usize>,
    indices: BTreeMap<usize, usize>,
}

impl TextSourceMap {
    /// Returns the module ID and module-local span for an imported source origin.
    /// Entry document spans are already local and return `None`.
    pub fn module_span(&self, span: TextSpan) -> Option<(&str, TextSpan)> {
        let (id, span, _) = super::modules::ModuleSite::at(&self.modules, span)?.location(span)?;
        Some((id, span))
    }

    /// Finds the exact source origin of a lowered recipe path.
    /// Embedded overrides are indexed under `overrides` and their decoded name.
    pub fn get(&self, path: &[PathSegment]) -> Option<&TextOrigin> {
        self.node_at(path)?.origin.as_ref()
    }

    fn node_at(&self, path: &[PathSegment]) -> Option<&SourceNode> {
        let mut node = self.nodes.first()?;
        for segment in path {
            let index = match segment {
                PathSegment::Key(key) => node.keys.get(key),
                PathSegment::Index(index) => node.indices.get(index),
            }?;
            node = &self.nodes[*index];
        }
        Some(node)
    }

    pub(super) fn new(ledger: &mut ModelLedger) -> Result<Self, ModelError> {
        let mut map = Self::default();
        push(&mut map.nodes, SourceNode::default(), ledger)?;
        Ok(map)
    }

    pub(super) fn model_path(&self, name: &str) -> Option<Vec<PathSegment>> {
        let root = self.nodes.first()?;
        for collection in ["defs", "materials", "textures", "skeletons"] {
            if let Some(&id) = root.keys.get(collection)
                && self.nodes[id].keys.contains_key(name)
            {
                return Some(vec![
                    PathSegment::Key(collection.into()),
                    PathSegment::Key(name.into()),
                ]);
            }
        }
        None
    }

    pub(super) fn error_path(&self, error: &ModelError) -> Option<Vec<PathSegment>> {
        if let Some(ModelErrorSubject::Placement { group, indices }) = error.subject.as_deref() {
            return Some(placement_indices(group.as_deref(), indices));
        }
        let name = error.node.as_deref()?;
        let collection = match error.subject.as_deref() {
            Some(ModelErrorSubject::Definition) => "defs",
            Some(ModelErrorSubject::Material) => "materials",
            _ => return self.model_path(name),
        };
        Some(vec![
            PathSegment::Key(collection.into()),
            PathSegment::Key(name.into()),
        ])
    }

    pub(super) fn key(
        &mut self,
        parent: usize,
        key: &str,
        ledger: &mut ModelLedger,
    ) -> Result<usize, ModelError> {
        if let Some(&child) = self.nodes[parent].keys.get(key) {
            return Ok(child);
        }
        let child = self.nodes.len();
        charge_map_entry::<String, usize>(ledger)?;
        ledger.charge_memory(key.len())?;
        push(&mut self.nodes, SourceNode::default(), ledger)?;
        self.nodes[parent].keys.insert(key.to_owned(), child);
        Ok(child)
    }

    pub(super) fn index(
        &mut self,
        parent: usize,
        index: usize,
        ledger: &mut ModelLedger,
    ) -> Result<usize, ModelError> {
        let child = self.nodes.len();
        charge_map_entry::<usize, usize>(ledger)?;
        push(&mut self.nodes, SourceNode::default(), ledger)?;
        self.nodes[parent].indices.insert(index, child);
        Ok(child)
    }

    pub(super) fn detached(&mut self, ledger: &mut ModelLedger) -> Result<usize, ModelError> {
        let id = self.nodes.len();
        push(&mut self.nodes, SourceNode::default(), ledger)?;
        Ok(id)
    }

    pub(super) fn move_origin_tree(&mut self, to: usize, from: usize) {
        self.nodes[to] = std::mem::take(&mut self.nodes[from]);
    }

    pub(super) fn mapped_key(&self, parent: usize, key: &str) -> Option<usize> {
        self.nodes[parent].keys.get(key).copied()
    }

    pub(super) fn mapped_index(&self, parent: usize, index: usize) -> Option<usize> {
        self.nodes[parent].indices.get(&index).copied()
    }

    pub(super) fn replace_assembly_scope(
        &mut self,
        id: usize,
        scope: Option<usize>,
    ) -> Option<usize> {
        std::mem::replace(&mut self.nodes[id].assembly_scope, scope)
    }

    pub(super) fn alias_key(
        &mut self,
        parent: usize,
        original: &str,
        alias: &str,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        let id = self.nodes[parent].keys[original];
        charge_map_entry::<String, usize>(ledger)?;
        ledger.charge_memory(alias.len())?;
        self.nodes[parent].keys.insert(alias.to_owned(), id);
        Ok(())
    }

    pub(super) fn promote_first_element(&mut self, to: usize, array: usize) {
        self.move_origin_tree(to, self.nodes[array].indices[&0]);
    }

    pub(super) fn set_origin(&mut self, id: usize, origin: TextOrigin) {
        self.nodes[id].origin = Some(origin);
    }

    pub(super) fn set_face_span(&mut self, id: usize, span: Option<TextSpan>) {
        self.nodes[id].face_span = span;
    }

    pub(super) fn child_face_span(&self, id: usize, key: &str) -> Option<TextSpan> {
        self.nodes[*self.nodes[id].keys.get(key)?].face_span
    }

    pub(super) fn set_iteration_context(
        &mut self,
        id: usize,
        context: Vec<(String, LoopIterValue)>,
    ) {
        self.nodes[id].iteration_context = context;
    }

    fn iteration_context(&self, path: &[PathSegment]) -> Vec<(String, LoopIterValue)> {
        let Some(mut node) = self.nodes.first() else {
            return Vec::new();
        };
        let mut context = &node.iteration_context;
        for segment in path {
            let Some(&index) = (match segment {
                PathSegment::Key(key) => node.keys.get(key),
                PathSegment::Index(index) => node.indices.get(index),
            }) else {
                break;
            };
            node = &self.nodes[index];
            if node.origin.is_some() {
                context = &node.iteration_context;
            }
        }
        context.clone()
    }

    pub(super) fn set_expression_tokens(&mut self, id: usize, tokens: Vec<ExpressionTokenSpan>) {
        self.nodes[id]
            .origin
            .as_mut()
            .expect("value origin")
            .expression_tokens = tokens;
    }

    pub(in crate::recipe) fn located_error(
        &self,
        error: ModelError,
        path: Vec<PathSegment>,
        expression: Option<usize>,
        key: bool,
    ) -> TextError {
        self.located_error_with_span(error, path, expression, key, None)
    }

    pub(super) fn located_error_with_span(
        &self,
        error: ModelError,
        mut path: Vec<PathSegment>,
        expression: Option<usize>,
        key: bool,
        span: Option<TextSpan>,
    ) -> TextError {
        if expression.is_some()
            && self
                .get(&path)
                .is_some_and(|origin| origin.expression_tokens.is_empty())
        {
            path.push(PathSegment::Key("$expr".into()));
            if self.get(&path).is_none() {
                path.pop();
            }
        }
        let origin = (0..=path.len())
            .rev()
            .find_map(|len| self.get(&path[..len]));
        let span = span.or_else(|| {
            origin.map(|origin| {
                if let Some(offset) = expression {
                    origin.expression_span(offset)
                } else if key {
                    origin.key_span.unwrap_or(origin.span)
                } else {
                    origin.span
                }
            })
        });
        let iteration_context = self.iteration_context(&path);
        let error = TextError {
            error: Box::new(error),
            span,
            path,
            position: None,
            loop_iterations: origin.map_or_else(Vec::new, |origin| origin.loop_iterations.clone()),
            details: (!iteration_context.is_empty()).then(|| {
                Box::new(DiagnosticDetails {
                    iteration_context,
                    ..DiagnosticDetails::default()
                })
            }),
        };
        if let Some(span) = span
            && let Some((module, local, position)) =
                super::modules::ModuleSite::at(&self.modules, span)
                    .and_then(|site| site.location(span))
        {
            return error.in_module(module, local, position);
        }
        error
    }
}

/// BZI failure with the source span and structured path when available.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextError {
    /// Underlying model error.
    pub error: Box<ModelError>,
    /// Original source bytes associated with the failure.
    pub span: Option<TextSpan>,
    /// Path in the lowered recipe or embedded overrides, when known.
    pub path: Vec<PathSegment>,
    /// Line and column at the start of the span, when source bytes are available.
    pub position: Option<TextPosition>,
    /// Active loop variable values in outermost-to-innermost order.
    pub loop_iterations: Vec<u64>,
    pub(super) details: Option<Box<DiagnosticDetails>>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct DiagnosticDetails {
    pub(super) iteration_context: Vec<(String, LoopIterValue)>,
    pub(super) code: Option<&'static str>,
    pub(super) hint: Option<&'static str>,
    pub(super) module: Option<String>,
}

impl TextError {
    /// Returns the stable diagnostic code when the text compiler assigned one.
    pub fn code(&self) -> Option<&'static str> {
        self.details.as_ref()?.code
    }

    /// Returns the imported module ID when this diagnostic spans that module's source.
    pub fn module_id(&self) -> Option<&str> {
        self.details.as_ref()?.module.as_deref()
    }

    /// Returns active loop names and their signed or unsigned values, outermost first.
    pub fn iteration_context(&self) -> &[(String, LoopIterValue)] {
        self.details
            .as_ref()
            .map_or(&[], |details| details.iteration_context.as_slice())
    }

    /// Returns the underlying modeling failure, discarding its text location.
    pub fn into_model_error(mut self) -> ModelError {
        if let Some(hint) = self.details.and_then(|details| details.hint) {
            self.error.message.push_str(". ");
            self.error.message.push_str(hint);
        }
        *self.error
    }

    pub(super) fn non_shape_definition(span: TextSpan, name: &str, ty: &super::types::Ty) -> Self {
        Self::coded(
            "bzi.type_mismatch",
            span,
            format!("expected shape, found {ty} (use 'let {name} = ...' for non-shape bindings)"),
        )
    }

    pub(super) fn at(error: ModelError, span: TextSpan) -> Self {
        Self {
            span: Some(span),
            ..Self::from(error)
        }
    }

    pub(in crate::recipe) fn unknown_override(name: &str) -> Self {
        Self::from(ModelError::new(
            ModelErrorKind::InvalidRecipe,
            format!("params.{name}: unknown parameter override"),
        ))
        .with_code("bzi.unknown_parameter")
    }

    pub(super) fn invalid(span: TextSpan, message: impl Into<String>) -> Self {
        Self::at(
            ModelError::new(ModelErrorKind::InvalidRecipe, message),
            span,
        )
    }

    pub(super) fn coded(code: &'static str, span: TextSpan, message: impl Into<String>) -> Self {
        Self::invalid(span, message).with_code(code)
    }

    pub(in crate::recipe) fn with_code(mut self, code: &'static str) -> Self {
        self.details.get_or_insert_with(Default::default).code = Some(code);
        self
    }

    pub(super) fn with_hint(mut self, hint: &'static str) -> Self {
        self.details.get_or_insert_with(Default::default).hint = Some(hint);
        self
    }

    pub(super) fn with_source(mut self, source: &str) -> Self {
        if self.position.is_none() && self.module_id().is_none() {
            self.position = self.span.and_then(|span| span.start_position(source));
        }
        self
    }

    pub(super) fn in_module(
        mut self,
        id: &str,
        span: TextSpan,
        position: Option<TextPosition>,
    ) -> Self {
        self.span = Some(span);
        self.position = position;
        self.details.get_or_insert_with(Default::default).module = Some(id.to_owned());
        self
    }
}

impl From<ModelError> for TextError {
    fn from(error: ModelError) -> Self {
        Self {
            error: Box::new(error),
            span: None,
            path: Vec::new(),
            position: None,
            loop_iterations: Vec::new(),
            details: None,
        }
    }
}

impl fmt::Display for TextError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(module) = self.module_id() {
            write!(formatter, "{module}:")?;
        }
        if let Some(position) = self.position {
            write!(formatter, "{}:{}: ", position.line, position.column)?;
        }
        self.error.fmt(formatter)?;
        if !self.iteration_context().is_empty() {
            formatter.write_str(" (loop iterations [")?;
            for (index, (_, value)) in self.iteration_context().iter().enumerate() {
                if index != 0 {
                    formatter.write_str(", ")?;
                }
                write!(formatter, "{value}")?;
            }
            formatter.write_str("])")?;
        } else if !self.loop_iterations.is_empty() {
            write!(formatter, " (loop iterations {:?})", self.loop_iterations)?;
        }
        if let Some(hint) = self.details.as_ref().and_then(|details| details.hint) {
            write!(formatter, " (hint: {hint})")?;
        }
        Ok(())
    }
}

impl std::error::Error for TextError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.error.as_ref())
    }
}

pub(super) fn placement_indices(group: Option<&str>, indices: &[usize]) -> Vec<PathSegment> {
    let mut path = if let Some(group) = group {
        vec![
            PathSegment::Key("defs".into()),
            PathSegment::Key(group.into()),
            PathSegment::Key("children".into()),
        ]
    } else {
        vec![PathSegment::Key("roots".into())]
    };
    for (depth, &index) in indices.iter().enumerate() {
        if depth != 0 {
            path.push(PathSegment::Key("children".into()));
        }
        path.push(PathSegment::Index(index));
    }
    path
}

pub(super) fn placement_path(recipe: &Recipe, name: &str) -> Option<Vec<PathSegment>> {
    fn find(placements: &[InstanceNode], name: &str, path: &mut Vec<PathSegment>) -> bool {
        for (index, placement) in placements.iter().enumerate() {
            path.push(PathSegment::Index(index));
            if placement.name.as_deref().or(placement.source.as_deref()) == Some(name) {
                return true;
            }
            path.push(PathSegment::Key("children".into()));
            if find(&placement.children, name, path) {
                return true;
            }
            path.pop();
            path.pop();
        }
        false
    }
    let mut path = vec![PathSegment::Key("roots".into())];
    if find(&recipe.roots, name, &mut path) {
        return Some(path);
    }
    for (definition, node) in &recipe.defs {
        if let NodeDef::Group { children } = node {
            let mut path = vec![
                PathSegment::Key("defs".into()),
                PathSegment::Key(definition.clone()),
                PathSegment::Key("children".into()),
            ];
            if find(children, name, &mut path) {
                return Some(path);
            }
        }
    }
    None
}
