use super::super::super::types::is_reserved_callable;
use crate::recipe::text::lexer::is_reserved;

use super::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Role {
    Def,
    Material,
    Let,
    Parameter,
    Argument,
    Loop,
    LoopItem,
}

pub(super) struct Binding {
    pub(super) fact: Fact,
    pub(super) role: Role,
    entry_definition: bool,
    used: bool,
    span: TextSpan,
}

impl Binding {
    pub(super) fn mark_used(&mut self) {
        self.used = true;
    }
}

pub(super) struct Signature<'ast> {
    pub(super) declaration: &'ast Callable,
    pub(super) arguments: Vec<Option<Ty>>,
    pub(super) result: Option<Ty>,
    used: bool,
    edges: Vec<(usize, TextSpan)>,
}

impl<'ast> Analyzer<'ast, '_, '_, '_> {
    pub(super) fn with_scope<T>(
        &mut self,
        visit: impl FnOnce(&mut Self) -> Result<T, TextError>,
    ) -> Result<T, TextError> {
        self.open_scope()?;
        let result = visit(self);
        self.close_scope(result.is_ok())?;
        result
    }

    pub(super) fn open_scope(&mut self) -> Result<(), TextError> {
        Ok(push(&mut self.scopes, BTreeMap::new(), self.ledger)?)
    }

    pub(super) fn close_scope(&mut self, report_unused: bool) -> Result<(), TextError> {
        let scope = self.scopes.pop().expect("scope just pushed");
        if report_unused {
            for (name, binding) in scope {
                if binding.role != Role::Def || self.caller.is_some() {
                    unused(self.out, self.ledger, name, &binding)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn newer_name(&mut self, token: Token) -> Result<(), TextError> {
        let name = self.name(token);
        if name.contains("__") {
            self.error(
                "bzi.reserved_name",
                token.span,
                "new declarations cannot contain `__`",
            )?;
        }
        if token.kind == Kind::Ident && is_reserved(name) {
            self.error(
                "bzi.reserved_keyword",
                token.span,
                "reserved keyword cannot name a new declaration",
            )?;
        }
        Ok(())
    }

    pub(super) fn legacy_name(&mut self, token: Token) -> Result<(), TextError> {
        if token.kind == Kind::Ident && is_reserved(self.text(token)) {
            self.lint(
                "bzi.reserved_keyword",
                Severity::Warning,
                token.span,
                "legacy identifier uses a future reserved keyword",
                Some("Quote or rename this identifier."),
            )?;
        }
        Ok(())
    }

    pub(super) fn bind(&mut self, token: Token, role: Role, fact: Fact) -> Result<(), TextError> {
        let name = self.name(token);
        if matches!(role, Role::Let | Role::Argument)
            || self.caller.is_some() && matches!(role, Role::Material | Role::Def)
        {
            self.newer_name(token)?;
        } else {
            self.legacy_name(token)?;
        }
        let current = self.scopes.last().expect("scope exists");
        if let Some(previous) = current.get(name)
            && matches!(
                (role, previous.role),
                (Role::Let, Role::Def) | (Role::Def, Role::Let)
            )
        {
            return self.error(
                "bzi.duplicate_binding",
                token.span,
                format!("`{name}` already has a binding in this scope; rename the `let` or shape definition"),
            );
        }
        if let Some(previous) = current.get(name)
            && matches!(role, Role::Def | Role::Material | Role::Argument)
            && previous.role == role
            && !(role == Role::Def && self.caller.is_none() && name.contains('{'))
        {
            return self.error(
                "bzi.duplicate_name",
                token.span,
                "duplicate declaration in the same branch",
            );
        }
        let shadows = self.scopes.iter().any(|scope| scope.contains_key(name))
            || self.file == 0 && self.parameters.contains_key(name)
            || name == "pi"
            || self.callable_ids.contains_key(&(self.file, name))
            || self.file == 0
                && [Role::Def, Role::Material].into_iter().any(|global| {
                    self.globals
                        .get(&(name, global))
                        .is_some_and(|binding| binding.span != token.span)
                });
        if shadows
            && matches!(
                role,
                Role::Loop | Role::LoopItem | Role::Let | Role::Argument
            )
        {
            self.lint(
                "bzi.shadowed_binding",
                Severity::Warning,
                token.span,
                "binding shadows an existing name",
                Some("Rename the new binding to make references unambiguous."),
            )?;
        }
        charge_map_entry::<&str, Binding>(self.ledger)?;
        let previous = self.scopes.last_mut().expect("scope exists").insert(
            name,
            Binding {
                fact,
                role,
                entry_definition: self.file == 0 && self.caller.is_none() && role == Role::Def,
                used: false,
                span: token.span,
            },
        );
        if let Some(previous) = previous {
            unused(self.out, self.ledger, name, &previous)?;
        }
        Ok(())
    }

    fn lexical_scope(&self, name: &str) -> Option<(usize, &'ast str)> {
        let mut nearest = None;
        for (index, scope) in self.scopes.iter().enumerate().rev() {
            if let Some((&name, binding)) = scope.get_key_value(name) {
                // The lowerer resolves active loop indices before local values.
                if binding.role == Role::Loop {
                    return Some((index, name));
                }
                nearest.get_or_insert((index, name));
            }
        }
        nearest
    }

    fn lexical_binding(&self, name: &str) -> Option<&Binding> {
        let (index, name) = self.lexical_scope(name)?;
        self.scopes[index].get(name)
    }

    pub(super) fn lexical_role(&self, name: &str) -> Option<Role> {
        self.lexical_binding(name)
            .map(|binding| binding.role)
            .or_else(|| {
                (self.file == 0 && self.parameters.contains_key(name)).then_some(Role::Parameter)
            })
    }

    pub(super) fn has_string_binding(&self, name: &str) -> bool {
        match self.lexical_binding(name) {
            Some(binding) => binding
                .fact
                .as_ref()
                .is_some_and(|fact| fact.ty == Ty::String),
            None => self.file == 0 && self.parameters.get(name) == Some(&Ty::String),
        }
    }

    pub(super) fn has_scalar_binding(&self, name: &str) -> bool {
        match self.lexical_binding(name) {
            Some(binding) => matches!(
                binding.fact.as_ref().map(|fact| &fact.ty),
                Some(
                    Ty::String
                        | Ty::Bool
                        | Ty::Int
                        | Ty::Uint
                        | Ty::Number(_)
                        | Ty::ZeroLiteral
                        | Ty::ZeroFloatLiteral
                        | Ty::PosIntLiteral
                )
            ),
            None => self.file == 0 && self.parameters.contains_key(name),
        }
    }

    pub(super) fn is_value_path(&self, token: Token) -> bool {
        let name = self.text(token);
        token.kind == Kind::Ident
            && (self.modules.qualified(token.span, name).is_some()
                || name.split_once('.').is_some_and(|(base, _)| {
                    self.lexical_binding(base)
                        .and_then(|binding| binding.fact.as_ref())
                        .is_some_and(|symbol| matches!(symbol.ty, Ty::Record(_)))
                }))
    }

    pub(super) fn mark_global(&mut self, name: &'ast str, role: Role) {
        if let Some(binding) = self.globals.get_mut(&(name, role)) {
            binding.used = true;
        }
    }

    pub(super) fn lookup_lexical(&mut self, name: &str) -> Result<Option<(Role, Fact)>, TextError> {
        if let Some((index, name)) = self.lexical_scope(name) {
            let binding = self.scopes[index].get_mut(name).expect("matched binding");
            binding.mark_used();
            if let Some(fact) = &binding.fact {
                charge_type_storage(self.ledger, &fact.ty)?;
            }
            let (role, fact) = (binding.role, binding.fact.clone());
            if binding.entry_definition {
                self.mark_global(name, role);
            }
            return Ok(Some((role, fact)));
        }
        if self.file == 0
            && let Some(ty) = self.parameters.get(name)
        {
            if let Some(binding) = self.declared_parameters.get_mut(name) {
                binding.used = true;
            }
            charge_type_storage(self.ledger, ty)?;
            return Ok(Some((Role::Parameter, Symbol::of(ty.clone()))));
        }
        Ok(None)
    }

    pub(super) fn lookup(&mut self, name: &'ast str) -> Result<Option<(Role, Fact)>, TextError> {
        if let Some(binding) = self.lookup_lexical(name)? {
            return Ok(Some(binding));
        }
        if self.file != 0 {
            return Ok(match self.modules.export(self.file, name) {
                Some(Export::Material) => Some((Role::Material, Symbol::of(Ty::Material))),
                Some(Export::Texture) => Some((Role::Let, Symbol::of(Ty::String))),
                _ => None,
            });
        }
        for (role, ty) in [(Role::Def, Ty::Shape), (Role::Material, Ty::Material)] {
            if let Some(binding) = self.globals.get_mut(&(name, role)) {
                binding.used = true;
                return Ok(Some((role, Symbol::of(ty))));
            }
        }
        Ok(None)
    }

    pub(super) fn collect(&mut self, items: &'ast [Item<Statement>]) -> Result<(), TextError> {
        for item in items {
            self.tick(item_span(item))?;
            match item {
                Item::Entry(Statement::Callable(declaration)) => self.signature(declaration)?,
                Item::Entry(Statement::Define { name, .. }) => {
                    self.global(*name, Role::Def)?;
                    self.collect_definition(*name)?;
                }
                Item::Entry(Statement::Named {
                    collection: "materials",
                    name,
                    ..
                }) if self.modules.file_at(name.span) == 0 => self.global(*name, Role::Material)?,
                Item::Entry(Statement::Named {
                    collection: "params",
                    name,
                    ..
                }) => self.parameter(self.name(*name), name.span)?,
                Item::Entry(Statement::Params(Value {
                    kind: Form::Record(fields),
                    ..
                })) => {
                    for field in fields {
                        self.parameter(self.key(field.key), field.value.span)?;
                    }
                }
                Item::Entry(
                    Statement::Roots(_)
                    | Statement::Append {
                        collection: "roots",
                        ..
                    },
                ) => self.has_roots = true,
                Item::If(conditional) => {
                    self.in_branch(conditional.condition.span, true, |a| {
                        a.collect(&conditional.yes)
                    })?;
                    self.in_branch(conditional.condition.span, false, |a| {
                        a.collect(&conditional.no)
                    })?;
                }
                Item::For(repeat) => self.collect(&repeat.body)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn parameter(&mut self, name: &'ast str, span: TextSpan) -> Result<(), TextError> {
        if !self.declared_parameters.contains_key(name) {
            charge_map_entry::<&str, Binding>(self.ledger)?;
            self.declared_parameters.insert(
                name,
                Binding {
                    fact: None,
                    role: Role::Parameter,
                    entry_definition: false,
                    used: false,
                    span,
                },
            );
        }
        Ok(())
    }

    fn global(&mut self, token: Token, role: Role) -> Result<(), TextError> {
        let name = self.name(token);
        if !self.globals.contains_key(&(name, role)) {
            charge_map_entry::<(&str, Role), Binding>(self.ledger)?;
            self.globals.insert(
                (name, role),
                Binding {
                    fact: None,
                    role,
                    entry_definition: false,
                    used: false,
                    span: token.span,
                },
            );
        }
        Ok(())
    }

    fn signature(&mut self, declaration: &'ast Callable) -> Result<(), TextError> {
        self.newer_name(declaration.name)?;
        let name = self.name(declaration.name);
        if is_reserved_callable(name) {
            return self.error(
                "bzi.reserved_callable",
                declaration.name.span,
                "name is reserved for a built-in or geometry operation",
            );
        }
        let key = (self.modules.file_at(declaration.name.span), name);
        if self.callable_ids.contains_key(&key) {
            return self.error(
                "bzi.duplicate_name",
                declaration.name.span,
                "duplicate callable",
            );
        }
        let mut arguments = Vec::new();
        for parameter in &declaration.parameters {
            let ty = self.signature_type(&parameter.ty, declaration.kind)?;
            push(&mut arguments, ty, self.ledger)?;
        }
        let result = if let Some(result) = &declaration.result {
            self.signature_type(result, declaration.kind)?
        } else {
            None
        };
        charge_map_entry::<(usize, &str), usize>(self.ledger)?;
        self.callable_ids.insert(key, self.signatures.len());
        push(
            &mut self.signatures,
            Signature {
                declaration,
                arguments,
                result,
                used: false,
                edges: Vec::new(),
            },
            self.ledger,
        )?;
        Ok(())
    }

    pub(super) fn callable_id(&self, token: Token) -> Option<usize> {
        self.callable_ids
            .get(&self.modules.symbol(token.span, self.text(token)))
            .copied()
    }

    fn signature_type(
        &mut self,
        expr: &TypeExpr,
        kind: CallableKind,
    ) -> Result<Option<Ty>, TextError> {
        let ty = self.annotation(expr)?;
        if kind == CallableKind::Function && ty.as_ref().is_some_and(Ty::contains_shape) {
            self.error(
                "bzi.impure_fn",
                expr.span,
                "pure function signatures cannot contain shape types",
            )?;
        }
        Ok(ty)
    }

    pub(super) fn edge(&mut self, target: usize, span: TextSpan) -> Result<(), TextError> {
        self.signatures[target].used = true;
        if let Some(from) = self.caller {
            push(
                &mut self.signatures[from].edges,
                (target, span),
                self.ledger,
            )?;
        }
        Ok(())
    }

    pub(super) fn cycles(&mut self) -> Result<(), TextError> {
        self.ledger
            .charge_buffer(self.signatures.len(), size_of::<u8>())?;
        let mut colors = vec![0u8; self.signatures.len()];
        let mut stack = Vec::new();
        for root in 0..self.signatures.len() {
            if colors[root] != 0 {
                continue;
            }
            colors[root] = 1;
            push(&mut stack, (root, 0), self.ledger)?;
            while let Some((id, next_edge)) = stack.last_mut() {
                let span = self.signatures[*id].declaration.name.span;
                self.tick(span)?;
                if let Some(&(target, span)) = self.signatures[*id].edges.get(*next_edge) {
                    *next_edge += 1;
                    match colors[target] {
                        0 => {
                            colors[target] = 1;
                            push(&mut stack, (target, 0), self.ledger)?;
                        }
                        1 => self.error(
                            "bzi.recursive_call",
                            span,
                            "recursive function and part calls are not allowed",
                        )?,
                        _ => {}
                    }
                } else {
                    colors[*id] = 2;
                    stack.pop();
                }
            }
        }
        Ok(())
    }

    pub(super) fn finish(self) -> Result<(), TextError> {
        for (name, binding) in self.declared_parameters {
            self.control.check()?;
            unused(self.out, self.ledger, name, &binding)?;
        }
        for ((name, role), binding) in self.globals {
            self.control.check()?;
            if role != Role::Def || self.has_roots {
                unused(self.out, self.ledger, name, &binding)?;
            }
        }
        for signature in self.signatures {
            self.control.check()?;
            if !signature.used && self.modules.file_at(signature.declaration.name.span) == 0 {
                let (code, message) = match signature.declaration.kind {
                    CallableKind::Part => ("bzi.unused_part", "part is never called"),
                    CallableKind::Function => ("bzi.unused_fn", "function is never called"),
                    CallableKind::Assembly => {
                        ("bzi.unused_assembly", "assembly is never instantiated")
                    }
                };
                self.out.emit(
                    code,
                    Severity::Warning,
                    signature.declaration.name.span,
                    message,
                    None,
                    self.ledger,
                )?;
            }
        }
        Ok(())
    }
}

pub(super) fn charge_type_storage(ledger: &mut ModelLedger, ty: &Ty) -> Result<(), TextError> {
    Ok(ty.charge_storage(ledger)?)
}

fn unused(
    out: &mut Diagnostics<'_>,
    ledger: &mut ModelLedger,
    name: &str,
    binding: &Binding,
) -> Result<(), TextError> {
    if binding.used || name.starts_with('_') || name.contains('{') {
        return Ok(());
    }
    let (code, message) = match binding.role {
        Role::Def => ("bzi.unused_def", "definition is never referenced"),
        Role::Material => ("bzi.unused_material", "material is never referenced"),
        Role::Let => ("bzi.unused_let", "let binding is never referenced"),
        Role::Parameter => ("bzi.unused_param", "parameter is never referenced"),
        Role::Argument => (
            "bzi.unused_argument",
            "callable argument is never referenced",
        ),
        Role::Loop | Role::LoopItem => ("bzi.unused_loop_var", "loop variable is never referenced"),
    };
    out.emit(code, Severity::Warning, binding.span, message, None, ledger)
}

pub(in crate::recipe::text) fn item_span(item: &Item<Statement>) -> TextSpan {
    match item {
        Item::For(repeat) => repeat.variable.span,
        Item::If(conditional) => conditional.condition.span,
        Item::Let { name, .. } => name.span,
        Item::Assert { condition, .. } => condition.span,
        Item::Entry(statement) => item_span_for_statement(statement),
    }
}

pub(super) fn item_span_for_statement(statement: &Statement) -> TextSpan {
    match statement {
        Statement::Define { name, .. }
        | Statement::Named { name, .. }
        | Statement::Override { name, .. }
        | Statement::Let { name, .. } => name.span,
        Statement::Name(value)
        | Statement::Append { value, .. }
        | Statement::Roots(value)
        | Statement::Params(value)
        | Statement::UpAxis(value)
        | Statement::ChordTolerance(value)
        | Statement::Expression(value)
        | Statement::Assert {
            condition: value, ..
        } => value.span,
        Statement::Callable(callable) => callable.name.span,
        Statement::Use { path, .. } => path.span,
    }
}
