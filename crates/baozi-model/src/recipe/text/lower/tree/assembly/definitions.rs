use std::collections::BTreeSet;

use crate::recipe::text::lexer::{ident_continue, plain_ident};

use super::*;

const PAIR_NAMES: [&str; 2] = ["target_name", "child_name"];

pub(super) fn definition_sources(definition: &Json) -> &'static [&'static str] {
    match definition.get("op").and_then(Json::as_str) {
        Some("place_on_top" | "attach_socket") => &["target", "child"],
        Some("boolean")
            if matches!(
                definition["operation"].as_str(),
                Some("difference" | "intersection")
            ) =>
        {
            &["left"]
        }
        Some(
            "transform" | "mirror" | "align" | "fit_bounds" | "array_linear" | "array_radial"
            | "define_sockets" | "tag_faces" | "paint_material" | "as_origin" | "project_decal",
        ) => &["source"],
        Some("face_feature")
            if definition["operation"]["kind"].as_str() == Some("define_sockets") =>
        {
            &["source"]
        }
        _ => &[],
    }
}

impl Lowerer<'_, '_> {
    pub(super) fn prefix_assembly(
        &mut self,
        root: &mut Json,
        prefix: &str,
        depth: usize,
        span: TextSpan,
        skip_root_joint: bool,
    ) -> Result<(), TextError> {
        let before = self.ledger.usage().memory_bytes;
        let mut scan = AssemblyScan {
            defs: &self.defs,
            names: AssemblyNames::default(),
            visited: BTreeSet::new(),
            postorder: Vec::new(),
            ledger: self.ledger,
            control: self.control,
        };
        scan.placement(root, depth, skip_root_joint)
            .map_err(|error| TextError::at(error, span))?;
        let AssemblyScan {
            names, postorder, ..
        } = scan;
        let scan_bytes = self.ledger.usage().memory_bytes - before;
        for (kind, names) in [("node", &names.nodes), ("joint", &names.joints)] {
            for name in names {
                self.control.check()?;
                self.ledger.charge_work(1)?;
                validate_name(name, kind, prefix, span)?;
            }
        }
        if skip_root_joint && let Some(name) = root["joint"]["name"].as_str() {
            validate_name(name, "joint", "", span)?;
        }
        if prefix.is_empty() {
            drop((names, postorder));
            self.ledger.release_memory(scan_bytes);
            return Ok(());
        }
        let mut renamer = Renamer {
            prefix,
            names,
            aliases: BTreeMap::new(),
        };
        let mut alias_bytes = 0;
        for name in &postorder {
            let input = &self.defs[name];
            if renamer.needs_definition(input, self.ledger, self.control)? {
                bill_json_clone(input, self.ledger, self.control)?;
                let mut output = input.clone();
                renamer.rewrite_definition(&mut output, self.ledger, self.control)?;
                let alias = self.store_assembly_definition(name, output, span)?;
                let before = self.ledger.usage().memory_bytes;
                charge_map_entry::<&str, String>(self.ledger)?;
                alias_bytes += self.ledger.usage().memory_bytes - before + alias.capacity();
                renamer.aliases.insert(name, alias);
            }
        }
        renamer.rewrite_placement(
            root,
            skip_root_joint,
            &mut Some(&mut self.json_bytes),
            self.ledger,
            self.control,
        )?;
        drop(renamer);
        drop(postorder);
        self.ledger.release_memory(scan_bytes + alias_bytes);
        Ok(())
    }
}

fn validate_name(name: &str, kind: &str, prefix: &str, span: TextSpan) -> Result<(), TextError> {
    let valid = if prefix.is_empty() {
        plain_ident(name)
    } else {
        !name.is_empty() && name.bytes().all(ident_continue)
    };
    if !valid {
        return Err(TextError::coded(
            "bzi.invalid_assembly_name",
            span,
            format!(
                "assembly {kind} name {name:?} must be non-empty and match [A-Za-z_][A-Za-z0-9_]* after prefixing"
            ),
        ));
    }
    Ok(())
}

#[derive(Default)]
struct AssemblyNames {
    nodes: BTreeSet<String>,
    joints: BTreeSet<String>,
}

struct AssemblyScan<'a, 'ledger, 'control> {
    defs: &'a Map<String, Json>,
    names: AssemblyNames,
    visited: BTreeSet<&'a str>,
    postorder: Vec<String>,
    ledger: &'ledger mut ModelLedger,
    control: CsgControl<'control>,
}

impl AssemblyScan<'_, '_, '_> {
    fn placement(&mut self, node: &Json, depth: usize, skip_joint: bool) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.charge_work(1)?;
        self.ledger.check_depth(depth)?;
        collect_name(&mut self.names.nodes, node.get("name"), self.ledger)?;
        if !skip_joint {
            collect_name(
                &mut self.names.joints,
                node.get("joint").and_then(|joint| joint.get("name")),
                self.ledger,
            )?;
        }
        if let Some(source) = node.get("source").and_then(Json::as_str) {
            self.definition(source, depth)?;
        }
        for child in children(node) {
            self.placement(child, depth + 1, false)?;
        }
        Ok(())
    }

    fn definition(&mut self, name: &str, depth: usize) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.charge_work(1)?;
        let Some((name, definition)) = self.defs.get_key_value(name) else {
            return Ok(());
        };
        let fields = definition_sources(definition);
        let placements = children(definition);
        if fields.is_empty() && placements.is_empty() || self.visited.contains(name.as_str()) {
            return Ok(());
        }
        self.ledger.check_depth(depth)?;
        charge_map_entry::<&str, ()>(self.ledger)?;
        self.visited.insert(name);
        for field in PAIR_NAMES {
            collect_name(&mut self.names.nodes, definition.get(field), self.ledger)?;
        }
        for &field in fields {
            if let Some(source) = definition.get(field).and_then(Json::as_str) {
                self.definition(source, depth + 1)?;
            }
        }
        for child in placements {
            self.placement(child, depth + 1, false)?;
        }
        self.ledger.charge_memory(name.len())?;
        push(&mut self.postorder, name.clone(), self.ledger)
    }
}

fn collect_name(
    names: &mut BTreeSet<String>,
    value: Option<&Json>,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    if let Some(name) = value.and_then(Json::as_str)
        && !names.contains(name)
    {
        charge_map_entry::<String, ()>(ledger)?;
        ledger.charge_memory(name.len())?;
        names.insert(name.to_owned());
    }
    Ok(())
}

fn children(value: &Json) -> &[Json] {
    value
        .get("children")
        .and_then(Json::as_array)
        .map_or(&[], Vec::as_slice)
}

fn collision_filters(node: &Json) -> &[Json] {
    node.get("rigid_body")
        .and_then(|body| body.get("disable_collision_with"))
        .and_then(Json::as_array)
        .map_or(&[], Vec::as_slice)
}

struct Renamer<'a> {
    prefix: &'a str,
    names: AssemblyNames,
    aliases: BTreeMap<&'a str, String>,
}

impl Renamer<'_> {
    fn needs_definition(
        &self,
        definition: &Json,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<bool, ModelError> {
        if PAIR_NAMES
            .iter()
            .any(|field| has_name(definition.get(field)))
            || definition_sources(definition)
                .iter()
                .any(|field| self.has_alias(definition.get(field)))
        {
            return Ok(true);
        }
        self.needs_placements(children(definition), ledger, control)
    }

    fn needs_placements(
        &self,
        nodes: &[Json],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<bool, ModelError> {
        for node in nodes {
            control.check()?;
            ledger.charge_work(1 + collision_filters(node).len())?;
            if has_name(node.get("name"))
                || self.has_alias(node.get("source"))
                || node.get("joint").is_some_and(|joint| {
                    has_name(joint.get("name"))
                        || internal(
                            joint.get("mimic").and_then(|mimic| mimic.get("joint")),
                            &self.names.joints,
                        )
                })
                || collision_filters(node)
                    .iter()
                    .any(|value| internal(Some(value), &self.names.nodes))
                || self.needs_placements(children(node), ledger, control)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn has_alias(&self, value: Option<&Json>) -> bool {
        value
            .and_then(Json::as_str)
            .is_some_and(|name| self.aliases.contains_key(name))
    }

    fn rewrite_definition(
        &self,
        definition: &mut Json,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        let fields = definition_sources(definition);
        for &field in fields {
            self.rewrite_source(definition.get_mut(field), &mut None, ledger)?;
        }
        for field in PAIR_NAMES {
            self.prepend(definition.get_mut(field), &mut None, ledger)?;
        }
        self.rewrite_children(definition, &mut None, ledger, control)
    }

    fn rewrite_placement(
        &self,
        node: &mut Json,
        skip_joint: bool,
        bytes: &mut Option<&mut LoweredJsonBytes>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        control.check()?;
        ledger.charge_work(1)?;
        self.prepend(node.get_mut("name"), bytes, ledger)?;
        self.rewrite_source(node.get_mut("source"), bytes, ledger)?;
        if !skip_joint && let Some(joint) = node.get_mut("joint") {
            self.prepend(joint.get_mut("name"), bytes, ledger)?;
            let mimic = joint
                .get_mut("mimic")
                .and_then(|mimic| mimic.get_mut("joint"));
            if internal(mimic.as_deref(), &self.names.joints) {
                self.prepend(mimic, bytes, ledger)?;
            }
        }
        if let Some(filters) = node
            .get_mut("rigid_body")
            .and_then(|body| body.get_mut("disable_collision_with"))
            .and_then(Json::as_array_mut)
        {
            for target in filters {
                control.check()?;
                ledger.charge_work(1)?;
                if internal(Some(target), &self.names.nodes) {
                    self.prepend(Some(target), bytes, ledger)?;
                }
            }
        }
        self.rewrite_children(node, bytes, ledger, control)
    }

    fn rewrite_children(
        &self,
        node: &mut Json,
        bytes: &mut Option<&mut LoweredJsonBytes>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        if let Some(children) = node.get_mut("children").and_then(Json::as_array_mut) {
            if bytes.is_none() {
                ledger.charge_nodes(children.len())?;
                ledger.charge_instances(children.len())?;
            }
            for child in children {
                self.rewrite_placement(child, false, bytes, ledger, control)?;
            }
        }
        Ok(())
    }

    fn rewrite_source(
        &self,
        value: Option<&mut Json>,
        count: &mut Option<&mut LoweredJsonBytes>,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        if let Some(Json::String(current)) = value
            && let Some(alias) = self.aliases.get(current.as_str())
        {
            if let Some(bytes) = count.as_deref_mut() {
                let mut old = LoweredJsonBytes::new(bytes.len);
                old.value(current)?;
                bytes.len -= old.len;
                bytes.value(alias)?;
            }
            reserve(current, alias.len().saturating_sub(current.len()), ledger)?;
            current.clear();
            current.push_str(alias);
        }
        Ok(())
    }

    fn prepend(
        &self,
        value: Option<&mut Json>,
        bytes: &mut Option<&mut LoweredJsonBytes>,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        if let Some(Json::String(name)) = value {
            if let Some(bytes) = bytes.as_deref_mut() {
                bytes.add(self.prefix.len())?;
            }
            reserve(name, self.prefix.len(), ledger)?;
            name.insert_str(0, self.prefix);
        }
        Ok(())
    }
}

fn internal(value: Option<&Json>, names: &BTreeSet<String>) -> bool {
    value
        .and_then(Json::as_str)
        .is_some_and(|name| names.contains(name))
}

fn has_name(value: Option<&Json>) -> bool {
    value.is_some_and(Json::is_string)
}

fn bill_json_clone(
    value: &Json,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    control.check()?;
    ledger.charge_work(1)?;
    match value {
        Json::Object(object) => {
            for (key, child) in object {
                charge_map_entry::<String, Json>(ledger)?;
                ledger.charge_memory(key.len())?;
                bill_json_clone(child, ledger, control)?;
            }
        }
        Json::Array(items) => {
            ledger.charge_buffer(items.len(), size_of::<Json>())?;
            for child in items {
                bill_json_clone(child, ledger, control)?;
            }
        }
        Json::String(text) => ledger.charge_memory(text.len())?,
        _ => {}
    }
    Ok(())
}
