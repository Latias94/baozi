//! Resolves a document's imports and assigns each file its lexical namespace.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;

use super::cst::CstDocument;
use super::lexer::{Token, plain_ident};
use super::parser::{Item, Statement, parse_module_document};
use super::{
    CsgControl, ModelBudget, ModelLedger, Overrides, ParsedBziRecipe, SourceResolver,
    TemplateBudget, TextError, TextParseBudget, TextPosition, TextSpan, charge_map_entry,
    check_limit, lower, push, reserve, reserve_vec,
};

mod resolver;

pub(super) use resolver::LegacyResolver;
pub use resolver::{BuiltinModuleResolver, FsModuleResolver, ModuleResolver};

pub(super) const ROOT_ID: &str = "main.bzi";

/// Parses BZI with file imports resolved from the root-level entry ID `main.bzi`.
/// The standard modules are always supplied from the binary.
pub fn parse_recipe_bzi_with_modules(
    source: &str,
    budget: &ModelBudget,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    resolver: &mut dyn ModuleResolver,
) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi_with_modules_at(source, ROOT_ID, budget, limits, template_limits, resolver)
}

/// Parses BZI with a canonical file ID for the entry source, such as `parts/main.bzi`.
/// The entry itself is supplied by `source`. Its ID gives relative imports their
/// base directory and enables import-cycle detection that includes the entry.
pub fn parse_recipe_bzi_with_modules_at(
    source: &str,
    entry_id: &str,
    budget: &ModelBudget,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    resolver: &mut dyn ModuleResolver,
) -> Result<ParsedBziRecipe, TextError> {
    let overrides = BTreeMap::new();
    let options = lower::Options::new(
        limits,
        template_limits,
        CsgControl::default(),
        Overrides::Typed(&overrides),
    );
    super::parse_inner_with_stats(
        source,
        &mut ModelLedger::new(budget),
        options,
        false,
        Some(entry_id),
        resolver,
    )
    .map(|(recipe, _)| recipe)
    .map_err(|error| error.with_source(source))
}

fn builtin(id: &str) -> Option<&'static str> {
    match id {
        "std/fasteners" => Some(include_str!("fasteners.bzi")),
        "std/humanoid" => Some(include_str!("humanoid.bzi")),
        "std/profiles" => Some(include_str!("profiles.bzi")),
        _ => None,
    }
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct ModuleId {
    path: String,
    embedded: bool,
}

impl ModuleId {
    fn resolve(importer: &str, requested: &str) -> Result<Self, &'static str> {
        if requested.starts_with("std/") && builtin(requested).is_some() {
            return Ok(Self {
                path: requested.to_owned(),
                embedded: true,
            });
        }
        if !(requested.starts_with("./") || requested.starts_with("../"))
            || !valid_path_chars(requested)
        {
            return Err(
                "expected an embedded std module or a relative path starting with `./` or `../`",
            );
        }
        let mut parts: Vec<_> = importer
            .rsplit_once('/')
            .into_iter()
            .flat_map(|(parent, _)| parent.split('/'))
            .collect();
        for part in requested.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop().ok_or("module path escapes the module root")?;
                }
                name => parts.push(name),
            }
        }
        if parts.is_empty()
            || requested.ends_with(['/', '.'])
                && matches!(requested.rsplit('/').next(), Some("" | "." | ".."))
        {
            return Err("module path must identify a file");
        }
        Ok(Self {
            path: parts.join("/"),
            embedded: false,
        })
    }
}

fn valid_path_chars(path: &str) -> bool {
    !path.contains(['\\', ':']) && !path.chars().any(char::is_control)
}

fn is_canonical_file_id(id: &str) -> bool {
    valid_path_chars(id) && id.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Export {
    Callable,
    Constant,
    Material,
    Texture,
}

#[derive(Default)]
pub(super) struct Namespaces {
    files: Vec<FileScope>,
    order: Vec<usize>,
}

struct FileScope {
    site: ModuleSite,
    statements: Range<usize>,
    aliases: BTreeMap<String, usize>,
    exports: BTreeMap<String, Export>,
}

#[derive(Debug)]
pub(super) struct ModuleSite {
    id: String,
    source: Range<usize>,
    lines: Vec<usize>,
    continuations: Vec<usize>,
    bom: bool,
}

impl ModuleSite {
    pub(super) fn location(
        &self,
        span: TextSpan,
    ) -> Option<(&str, TextSpan, Option<TextPosition>)> {
        let offset = self.source.start;
        if offset == 0 || span.start < offset || span.end > self.source.end {
            return None;
        }
        let local = TextSpan::new(span.start - offset, span.end - offset);
        let position =
            super::cst::indexed_position(self.bom, local.start, &self.lines, &self.continuations);
        Some((&self.id, local, position))
    }

    pub(super) fn at(sites: &[Self], span: TextSpan) -> Option<&Self> {
        let index = sites
            .partition_point(|site| site.source.start <= span.start)
            .checked_sub(1)?;
        sites.get(index)
    }

    fn retained_memory(&self) -> usize {
        self.id.len()
            + (self.lines.capacity() + self.continuations.capacity()) * std::mem::size_of::<usize>()
    }
}

impl Namespaces {
    pub(super) fn entry_statements<'a>(
        &self,
        statements: &'a [Item<Statement>],
    ) -> &'a [Item<Statement>] {
        self.files
            .first()
            .map_or(statements, |file| &statements[file.statements.clone()])
    }

    pub(super) fn units<'a>(
        &'a self,
        statements: &'a [Item<Statement>],
    ) -> impl Iterator<Item = (usize, &'a [Item<Statement>])> {
        self.order
            .is_empty()
            .then_some((0, statements))
            .into_iter()
            .chain(
                self.order
                    .iter()
                    .map(|&id| (id, &statements[self.files[id].statements.clone()])),
            )
    }

    pub(super) fn file_at(&self, span: TextSpan) -> usize {
        self.files
            .partition_point(|file| file.site.source.start <= span.start)
            .saturating_sub(1)
    }

    pub(super) fn qualified<'a>(&self, span: TextSpan, name: &'a str) -> Option<(usize, &'a str)> {
        let (alias, member) = name.split_once('.')?;
        let file = self.files.get(self.file_at(span))?;
        Some((*file.aliases.get(alias)?, member))
    }

    pub(super) fn symbol<'a>(&self, span: TextSpan, name: &'a str) -> (usize, &'a str) {
        self.qualified(span, name)
            .unwrap_or((self.file_at(span), name))
    }

    pub(super) fn export(&self, file: usize, name: &str) -> Option<Export> {
        self.files.get(file)?.exports.get(name).copied()
    }

    pub(super) fn missing_export(&self, file: usize, name: &str, span: TextSpan) -> TextError {
        TextError::coded(
            "bzi.module_missing_export",
            span,
            format!(
                "module {:?} has no export `{name}` of the expected kind",
                self.files[file].site.id
            ),
        )
    }

    pub(super) fn locate_error(&self, source: &str, mut error: TextError) -> TextError {
        if error.module_id().is_none()
            && let Some(span) = error.span
            && let Some((id, local, position)) = self.source_location(source, span)
        {
            error = error.in_module(id, local, position);
        }
        error
    }

    pub(super) fn source_location<'a>(
        &'a self,
        source: &str,
        span: TextSpan,
    ) -> Option<(&'a str, TextSpan, Option<TextPosition>)> {
        let site = &self.files.get(self.file_at(span))?.site;
        let (id, local, position) = site.location(span)?;
        let position = position.or_else(|| local.start_position(&source[site.source.clone()]));
        Some((id, local, position))
    }

    pub(super) fn entry_len(&self, linked_len: usize) -> usize {
        self.files
            .first()
            .map_or(linked_len, |file| file.site.source.end)
    }
}

pub(super) struct Program<'a> {
    pub(super) source: Cow<'a, str>,
    pub(super) modules: Namespaces,
    pub(super) document: CstDocument,
}

impl<'a> Program<'a> {
    pub(super) fn into_sites(
        self,
        ledger: &mut ModelLedger,
    ) -> Result<(Vec<ModuleSite>, usize), TextError> {
        let mut sites = Vec::new();
        let mut retained = 0;
        for file in self.modules.files.into_iter().skip(1) {
            retained += file.site.retained_memory();
            push(&mut sites, file.site, ledger)?;
        }
        Ok((sites, retained))
    }

    pub(super) fn link(
        source: &'a str,
        mut document: CstDocument,
        entry_id: Option<&str>,
        resolver: &mut dyn ModuleResolver,
        ledger: &mut ModelLedger,
        options: lower::Options<'_>,
    ) -> Result<Self, TextError> {
        if entry_id.is_some_and(|id| !is_canonical_file_id(id)) {
            return Err(TextError::coded(
                "bzi.module_path",
                TextSpan::new(0, 0),
                "entry module ID must be a canonical root-relative file path",
            ));
        }
        let mut modules = Namespaces::default();
        if !document
            .statements
            .iter()
            .any(|item| matches!(item, Item::Entry(Statement::Use { .. })))
        {
            return Ok(Self {
                source: Cow::Borrowed(source),
                modules,
                document,
            });
        }
        ledger.charge_memory(source.len())?;
        let mut linked = source.to_owned();
        let mut loader = Loader {
            source: &mut linked,
            modules: &mut modules,
            tokens: &mut document.tokens,
            statements: Vec::new(),
            ledger,
            options,
            resolver,
            ids: BTreeMap::new(),
            stack: Vec::new(),
            source_bytes: source.len(),
            token_count: document.token_count,
        };
        let id = ModuleId {
            path: entry_id.unwrap_or_default().to_owned(),
            embedded: false,
        };
        let entry = loader.register(id, 0..source.len())?;
        if let Err(error) = loader.visit(entry, std::mem::take(&mut document.statements)) {
            return Err(loader.modules.locate_error(loader.source, error));
        }
        document.statements = loader.statements;
        Ok(Self {
            source: Cow::Owned(linked),
            modules,
            document,
        })
    }
}

struct Loader<'a, 'run> {
    source: &'a mut String,
    modules: &'a mut Namespaces,
    tokens: &'a mut Vec<Token>,
    statements: Vec<Item<Statement>>,
    ledger: &'a mut ModelLedger,
    options: lower::Options<'run>,
    resolver: &'a mut dyn ModuleResolver,
    ids: BTreeMap<ModuleId, usize>,
    stack: Vec<usize>,
    source_bytes: usize,
    token_count: usize,
}

impl Loader<'_, '_> {
    fn register(&mut self, id: ModuleId, source: Range<usize>) -> Result<usize, TextError> {
        self.ledger.charge_buffer(id.path.len(), 2)?;
        charge_map_entry::<ModuleId, usize>(self.ledger)?;
        let index = self.modules.files.len();
        self.ids.insert(id.clone(), index);
        push(
            &mut self.modules.files,
            FileScope {
                site: ModuleSite {
                    id: id.path,
                    source,
                    lines: Vec::new(),
                    continuations: Vec::new(),
                    bom: false,
                },
                statements: 0..0,
                aliases: BTreeMap::new(),
                exports: BTreeMap::new(),
            },
            self.ledger,
        )?;
        Ok(index)
    }

    fn visit(
        &mut self,
        file: usize,
        mut statements: Vec<Item<Statement>>,
    ) -> Result<(), TextError> {
        push(&mut self.stack, file, self.ledger)?;
        for item in &statements {
            self.options.control.check()?;
            self.ledger.charge_work(1)?;
            match item {
                Item::Entry(Statement::Use { path, alias }) => self.import(file, *path, *alias)?,
                _ if file != 0 => self.collect_export(file, item)?,
                _ => {}
            }
        }
        let start = self.statements.len();
        reserve_vec(&mut self.statements, statements.len(), self.ledger)?;
        self.statements.append(&mut statements);
        self.ledger
            .release_memory(statements.capacity() * std::mem::size_of::<Item<Statement>>());
        self.modules.files[file].statements = start..self.statements.len();
        push(&mut self.modules.order, file, self.ledger)?;
        self.stack.pop();
        Ok(())
    }

    fn collect_export(&mut self, file: usize, item: &Item<Statement>) -> Result<(), TextError> {
        let (token, role) = match item {
            Item::Entry(Statement::Callable(callable)) => (callable.name, Export::Callable),
            Item::Entry(Statement::Let { name, .. }) => (*name, Export::Constant),
            Item::Entry(Statement::Named {
                collection: "materials",
                name,
                ..
            }) => (*name, Export::Material),
            Item::Entry(Statement::Named {
                collection: "textures",
                name,
                ..
            }) => (*name, Export::Texture),
            Item::Entry(Statement::UpAxis(_) | Statement::Assert { .. }) | Item::Assert { .. } => {
                return Ok(());
            }
            _ => {
                return Err(TextError::coded(
                    "bzi.module_forbidden_item",
                    super::check::statement_span(item),
                    "imported modules may contain only `let`, `fn`, `part`, `assembly`, `material`, `texture`, `use`, `assert`, and `option up_axis`",
                ));
            }
        };
        let raw = token.text(self.source);
        let name = raw
            .strip_prefix('"')
            .and_then(|name| name.strip_suffix('"'))
            .unwrap_or(raw);
        if !plain_ident(name) {
            return Err(TextError::coded(
                "bzi.module_export_name",
                token.span,
                "module exports require a plain identifier",
            ));
        }
        let exports = &mut self.modules.files[file].exports;
        if exports.contains_key(name) {
            return Err(TextError::coded(
                "bzi.module_duplicate_export",
                token.span,
                format!("duplicate module export `{name}`"),
            ));
        }
        self.ledger.charge_memory(name.len())?;
        charge_map_entry::<String, Export>(self.ledger)?;
        exports.insert(name.to_owned(), role);
        Ok(())
    }

    fn import(&mut self, file: usize, path: Token, alias: Token) -> Result<(), TextError> {
        let name = alias.text(self.source);
        if self.modules.files[file].aliases.contains_key(name) {
            return Err(TextError::coded(
                "bzi.module_duplicate_alias",
                alias.span,
                format!("duplicate module alias `{name}`"),
            ));
        }
        self.ledger
            .charge_memory(name.len() + path.text(self.source).len())?;
        let name = name.to_owned();
        let requested: String = serde_json::from_str(path.text(self.source))
            .map_err(|error| TextError::coded("bzi.module_path", path.span, error.to_string()))?;
        let id = ModuleId::resolve(&self.modules.files[file].site.id, &requested).map_err(
            |message| {
                TextError::coded(
                    "bzi.module_path",
                    path.span,
                    format!("{requested:?}: {message}"),
                )
            },
        )?;
        let imported = if let Some(&index) = self.ids.get(&id) {
            if let Some(first) = self.stack.iter().position(|&entry| entry == index) {
                let chain = self.stack[first..]
                    .iter()
                    .chain(std::iter::once(&index))
                    .map(|&file| self.modules.files[file].site.id.as_str())
                    .collect::<Vec<_>>()
                    .join(" -> ");
                return Err(TextError::coded(
                    "bzi.module_cycle",
                    path.span,
                    format!("module import cycle: {chain}"),
                ));
            }
            index
        } else {
            self.load(id, path.span)?
        };
        charge_map_entry::<String, usize>(self.ledger)?;
        self.modules.files[file].aliases.insert(name, imported);
        Ok(())
    }

    fn load(&mut self, id: ModuleId, import_span: TextSpan) -> Result<usize, TextError> {
        check_limit(
            self.stack.len(),
            self.options.limits.max_nesting_depth.min(256),
            "module import depth",
        )
        .map_err(|error| TextError::at(error, import_span))?;
        let max = self
            .options
            .limits
            .max_source_bytes
            .min(self.ledger.budget().max_recipe_bytes);
        let remaining = max.saturating_sub(self.source_bytes);
        let module = if id.embedded {
            Cow::Borrowed(builtin(&id.path).expect("embedded module ID"))
        } else {
            Cow::Owned(
                self.resolver
                    .load_bounded_error(&id.path, remaining)
                    .map_err(|error| match error.kind {
                        crate::ModelErrorKind::InvalidRecipe => TextError::coded(
                            "bzi.module_load",
                            import_span,
                            format!("could not load {:?}: {}", id.path, error.message),
                        ),
                        _ => TextError::at(error, import_span),
                    })?,
            )
        };
        check_limit(module.len(), remaining, "total BZI source bytes")
            .map_err(|error| TextError::at(error, import_span))?;
        self.source_bytes += module.len();
        reserve(self.source, module.len() + 1, self.ledger)?;
        self.source.push('\n');
        let offset = self.source.len();
        self.source.push_str(&module);
        let index = self.register(id, offset..self.source.len())?;
        let limits = TextParseBudget {
            max_tokens: self.options.limits.max_tokens - self.token_count,
            ..self.options.limits.clone()
        };
        let mut document = parse_module_document(
            self.source,
            offset,
            self.tokens.len(),
            self.ledger,
            &limits,
            self.options.control,
        )?;
        let site = &mut self.modules.files[index].site;
        site.bom = module.starts_with('\u{feff}');
        site.lines = std::mem::take(&mut document.line_offsets);
        site.continuations = std::mem::take(&mut document.continuation_offsets);
        self.token_count += document.token_count;
        reserve_vec(self.tokens, document.tokens.len(), self.ledger)?;
        self.tokens.append(&mut document.tokens);
        self.ledger
            .release_memory(document.tokens.capacity() * std::mem::size_of::<Token>());
        self.visit(index, document.statements)?;
        Ok(index)
    }
}
