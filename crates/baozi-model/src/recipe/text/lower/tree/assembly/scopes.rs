use std::collections::BTreeSet;

use super::definitions::definition_sources;
use super::*;

pub(in crate::recipe::text::lower) struct AssemblyPrefix {
    pub(super) prefix: String,
    pub(super) span: TextSpan,
    previous: Option<usize>,
    pub(super) skip_root_joint: bool,
}

impl Lowerer<'_, '_> {
    pub(super) fn defer_assembly_prefix(
        &mut self,
        id: usize,
        prefix: String,
        span: TextSpan,
        skip_root_joint: bool,
    ) -> Result<(), TextError> {
        let previous = self.map.replace_assembly_scope(id, None);
        if skip_root_joint {
            // A joint supplied at this invocation belongs to its caller. Any nested
            // invocations whose roots were promoted to this placement must skip it too.
            let mut current = previous;
            while let Some(index) = current {
                let scope = &mut self.assembly_prefixes[index];
                scope.skip_root_joint = true;
                current = scope.previous;
            }
        }
        if prefix.is_empty() {
            self.map.replace_assembly_scope(id, previous);
        } else {
            self.map
                .replace_assembly_scope(id, Some(self.assembly_prefixes.len()));
            push(
                &mut self.assembly_prefixes,
                AssemblyPrefix {
                    prefix,
                    span,
                    previous,
                    skip_root_joint,
                },
                self.ledger,
            )?;
        }
        Ok(())
    }

    pub(in crate::recipe::text::lower) fn finish_assembly_prefixes(
        &mut self,
        document: &mut Map<String, Json>,
    ) -> Result<(), TextError> {
        if self.assembly_prefixes.is_empty() {
            return Ok(());
        }
        // Resolve after lowering so forward definition references and nested scopes
        // can contribute their names before an enclosing assembly is prefixed.
        let before = self.ledger.usage().memory_bytes;
        let mut groups = Vec::new();
        for (key, value) in &self.defs {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            if value.get("op").and_then(Json::as_str) == Some("group") {
                self.ledger.charge_memory(key.len())?;
                push(&mut groups, key.clone(), self.ledger)?;
            }
        }
        let mut visited = BTreeSet::new();
        let snapshot_bytes = self.ledger.usage().memory_bytes - before;
        for key in &groups {
            self.resolve_definition_scopes(key, 1, &mut visited)?;
        }
        self.resolve_scope_children(
            document.get_mut("roots"),
            self.map.mapped_key(0, "roots"),
            1,
            &mut visited,
        )?;
        self.ledger.release_memory(snapshot_bytes);
        self.ledger.release_memory(product(
            visited.len() * 12,
            size_of::<(usize, (), usize)>(),
        )?);
        self.ledger.release_memory(product(
            self.assembly_prefixes.capacity(),
            size_of::<AssemblyPrefix>(),
        )?);
        self.assembly_prefixes = Vec::new();
        Ok(())
    }

    fn resolve_definition_scopes(
        &mut self,
        key: &str,
        depth: usize,
        visited: &mut BTreeSet<usize>,
    ) -> Result<(), TextError> {
        self.control.check()?;
        self.ledger.charge_work(1)?;
        let Some(id) = self
            .map
            .mapped_key(0, "defs")
            .and_then(|parent| self.map.mapped_key(parent, key))
        else {
            return Ok(());
        };
        if visited.contains(&id) {
            return Ok(());
        }
        let Some(definition) = self.defs.get_mut(key) else {
            return Ok(());
        };
        let fields = definition_sources(definition);
        if fields.is_empty() && definition["op"].as_str() != Some("group") {
            return Ok(());
        }
        self.ledger.check_depth(depth)?;
        charge_map_entry::<usize, ()>(self.ledger)?;
        visited.insert(id);
        let mut definition = std::mem::take(definition);
        for &field in fields {
            if let Some(source) = definition.get(field).and_then(Json::as_str) {
                self.resolve_definition_scopes(source, depth + 1, visited)?;
            }
        }
        self.resolve_scope_children(
            definition.get_mut("children"),
            self.map.mapped_key(id, "children"),
            depth,
            visited,
        )?;
        self.defs[key] = definition;
        Ok(())
    }

    fn resolve_scope_children(
        &mut self,
        children: Option<&mut Json>,
        id: Option<usize>,
        depth: usize,
        visited: &mut BTreeSet<usize>,
    ) -> Result<(), TextError> {
        if let Some(children) = children.and_then(Json::as_array_mut) {
            for (index, node) in children.iter_mut().enumerate() {
                self.control.check()?;
                self.ledger.charge_work(1)?;
                self.ledger.check_depth(depth)?;
                if let Some(source) = node.get("source").and_then(Json::as_str) {
                    self.resolve_definition_scopes(source, depth, visited)?;
                }
                let node_id = id.and_then(|id| self.map.mapped_index(id, index));
                let children_id = node_id.and_then(|id| self.map.mapped_key(id, "children"));
                self.resolve_scope_children(
                    node.get_mut("children"),
                    children_id,
                    depth + 1,
                    visited,
                )?;
                if let Some(scope) =
                    node_id.and_then(|id| self.map.replace_assembly_scope(id, None))
                {
                    self.apply_assembly_scope(node, scope, depth)?;
                }
            }
        }
        Ok(())
    }

    fn apply_assembly_scope(
        &mut self,
        node: &mut Json,
        index: usize,
        depth: usize,
    ) -> Result<(), TextError> {
        if let Some(previous) = self.assembly_prefixes[index].previous {
            self.apply_assembly_scope(node, previous, depth)?;
        }
        let scope = &mut self.assembly_prefixes[index];
        let prefix = std::mem::take(&mut scope.prefix);
        let (skip_root_joint, span) = (scope.skip_root_joint, scope.span);
        self.prefix_assembly(node, &prefix, depth, span, skip_root_joint)?;
        self.ledger.release_memory(prefix.capacity());
        Ok(())
    }
}
