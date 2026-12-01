use baozi_import::{ImportError, ImportLimits};

use crate::{
    copy_text, invalid,
    layer::{Layer, Prim, Specifier, Value, field, push},
    stage::time_code_rate,
};

use super::{
    ArcTrail, COMPOSITION, Composer, REFERENCES, Site, check_unsupported, composition_field,
    copy::{self, PathMapping},
    layers,
    list::{self, Item},
    owned, unsupported_field,
};

#[derive(Clone, Copy)]
enum ArcKind {
    Inherit,
    Reference,
    Payload,
    Specialize,
}

impl ArcKind {
    fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Inherit => &["inherits"],
            Self::Reference => &["references"],
            Self::Payload => &["payload", "payloads"],
            Self::Specialize => &["specializes"],
        }
    }

    fn loss(self) -> &'static str {
        if self.restricts_scope() {
            REFERENCES
        } else {
            COMPOSITION
        }
    }

    fn restricts_scope(self) -> bool {
        matches!(self, Self::Reference | Self::Payload)
    }
}

struct Group {
    sites: Vec<Site>,
}

struct Pending {
    parent: Option<usize>,
    path: String,
    depth: usize,
    group: Group,
}

impl<'data> Composer<'data, '_, '_, '_> {
    pub(super) fn flatten(&mut self) -> Result<Layer<'data>, ImportError> {
        let site = |tree, row| Site {
            stack: self.root,
            tree,
            row,
            trail: None,
            depth: 0,
        };
        let ids = &self.catalog.stacks[&self.root];
        let fields = layers::stage_fields(&self.catalog.trees, ids, &self.copier(None))?;
        let root_sites = ids.iter().rev().flat_map(|&tree| {
            self.catalog.trees[tree]
                .roots
                .iter()
                .map(move |&row| site(tree, row))
        });
        let mut pending = Vec::new();
        self.enqueue(self.groups(root_sites)?, None, "", 1, &mut pending)?;
        let mut prims = Vec::new();
        while let Some(Pending {
            parent,
            path,
            depth,
            group,
        }) = pending.pop()
        {
            self.context.check_cancelled()?;
            ImportLimits::check_count(
                "OpenUSD composed prim depth",
                depth,
                self.context.limits().max_depth,
            )?;
            let sites = self.expand(&group.sites, &[], &path)?;
            let specifier = sites.iter().find_map(|&site| {
                let specifier = self.prim(site).specifier;
                (specifier != Specifier::Over).then_some(specifier)
            });
            if specifier != Some(Specifier::Def) || self.active_opinion(&sites) == Some(false) {
                continue;
            }
            ImportLimits::check_count(
                "OpenUSD composed prims",
                prims.len() + 1,
                self.context.limits().max_nodes,
            )?;
            let row = prims.len();
            let name = &self.prim(group.sites[0]).name;
            push(
                &mut prims,
                self.materialize(&sites, parent, name)?,
                self.budget,
            )?;
            let children = sites.iter().rev().flat_map(|site| {
                self.catalog.trees[site.tree].children[site.row]
                    .iter()
                    .map(|&row| Site { row, ..*site })
            });
            self.enqueue(
                self.groups(children)?,
                Some(row),
                &path,
                depth + 1,
                &mut pending,
            )?;
        }
        Ok(Layer { fields, prims })
    }

    fn active_opinion(&self, sites: &[Site]) -> Option<bool> {
        sites
            .iter()
            .find_map(|&site| match field(&self.prim(site).fields, "active") {
                Some(Value::Bool(value)) => Some(*value),
                _ => None,
            })
    }

    fn groups(&self, sites: impl Iterator<Item = Site> + Clone) -> Result<Vec<Group>, ImportError> {
        let mut count = 0usize;
        for _ in sites.clone() {
            self.context.check_cancelled()?;
            count = count
                .checked_add(1)
                .ok_or_else(|| invalid("composition child count overflows"))?;
        }
        let (mut names, _reservation) = list::map(count, self.context)?;
        let mut groups: Vec<Group> = Vec::new();
        for site in sites {
            self.context.check_cancelled()?;
            let name = self.prim(site).name.as_ref();
            let row = match names.get(name) {
                Some(&row) => row,
                None => {
                    let row = groups.len();
                    push(&mut groups, Group { sites: Vec::new() }, self.budget)?;
                    names.insert(name, row);
                    row
                }
            };
            push(&mut groups[row].sites, site, self.budget)?;
        }
        for group in &mut groups {
            self.context.check_cancelled()?;
            group.sites.reverse();
        }
        Ok(groups)
    }

    fn enqueue(
        &self,
        groups: Vec<Group>,
        parent: Option<usize>,
        path: &str,
        depth: usize,
        pending: &mut Vec<Pending>,
    ) -> Result<(), ImportError> {
        for group in groups.into_iter().rev() {
            self.context.check_cancelled()?;
            let path = copy::joined(&[path, "/", &self.prim(group.sites[0]).name], self.context)?;
            push(
                pending,
                Pending {
                    parent,
                    path,
                    depth,
                    group,
                },
                self.budget,
            )?;
        }
        Ok(())
    }

    pub(super) fn expand(
        &mut self,
        sites: &[Site],
        selections: &[Site],
        destination: &str,
    ) -> Result<Vec<Site>, ImportError> {
        let mut result = self
            .budget
            .array(sites.len(), "OpenUSD composed opinions")?;
        for &site in sites {
            self.context.check_cancelled()?;
            let tree = &self.catalog.trees[site.tree];
            check_unsupported(
                &tree.layer.prims[site.row].fields,
                destination,
                self.context,
            )?;
            result.push(site);
        }
        if self.active_opinion(sites) == Some(false) {
            return Ok(result);
        }
        self.expand_arcs(
            ArcKind::Inherit,
            sites,
            selections,
            destination,
            &mut result,
        )?;
        self.expand_variants(sites, selections, destination, &mut result)?;
        self.expand_arcs(
            ArcKind::Reference,
            sites,
            selections,
            destination,
            &mut result,
        )?;
        self.expand_arcs(
            ArcKind::Payload,
            sites,
            selections,
            destination,
            &mut result,
        )?;
        self.expand_arcs(
            ArcKind::Specialize,
            sites,
            selections,
            destination,
            &mut result,
        )?;
        Ok(result)
    }

    pub(super) fn inherit_selections(
        &self,
        outer: &[Site],
        local: &[Site],
    ) -> Result<Vec<Site>, ImportError> {
        let count = outer
            .len()
            .checked_add(local.len())
            .ok_or_else(|| invalid("selection stack length overflows"))?;
        let mut all = self
            .budget
            .array(count, "OpenUSD variant selection stack")?;
        for &site in outer.iter().chain(local) {
            self.context.check_cancelled()?;
            if self
                .prim(site)
                .fields
                .iter()
                .any(|field| matches!(field.name.as_ref(), "variants" | "variantSets"))
            {
                all.push(site);
            }
        }
        Ok(all)
    }

    fn expand_arcs(
        &mut self,
        kind: ArcKind,
        sites: &[Site],
        selections: &[Site],
        destination: &str,
        result: &mut Vec<Site>,
    ) -> Result<(), ImportError> {
        let items = self.list(sites, kind.fields(), |item| self.arc_key(item))?;
        if items.is_empty() {
            return Ok(());
        }
        let selections = self.inherit_selections(selections, result)?;
        for item in items {
            self.context.check_cancelled()?;
            let Some(targets) = self.follow(kind, item, destination)? else {
                continue;
            };
            for opinion in self.expand(&targets, &selections, destination)? {
                self.context.check_cancelled()?;
                push(result, opinion, self.budget)?;
            }
        }
        Ok(())
    }

    fn arc_key(&self, item: Item) -> ArcKey<'_> {
        let (asset, target, offset, scale) =
            arc_parts(self.item(item)).unwrap_or((None, None, 0.0, 1.0));
        let origin = self.catalog.trees[item.site.tree].origin.as_str();
        let directory = origin.rsplit_once('/').map_or("", |(parent, _)| parent);
        ArcKey {
            asset: asset.map(|asset| (directory, asset.trim_start_matches("./"))),
            target,
            offset: offset.to_bits(),
            scale: scale.to_bits(),
        }
    }

    fn follow(
        &mut self,
        kind: ArcKind,
        item: Item,
        destination: &str,
    ) -> Result<Option<Vec<Site>>, ImportError> {
        let (asset, target, offset, scale) =
            arc_parts(self.item(item)).ok_or_else(|| invalid("invalid composition arc value"))?;
        if offset != 0.0 || scale != 1.0 {
            self.context.recover(
                COMPOSITION,
                format!("non-identity LayerOffset at {destination}"),
                None,
            )?;
            return Ok(None);
        }
        self.check_depth(item.site.depth + 1)?;
        let origin = self.catalog.trees[item.site.tree].origin.clone();
        let internal = asset.is_none();
        let owner = &self.catalog.trees[item.site.tree].paths[item.site.row];
        let target = target
            .map(|target| copy::absolute_path(owner, target, self.context))
            .transpose()?;
        let stack = if let Some(asset) = asset {
            let asset = copy_text(asset, self.context)?;
            let Some(stack) = self.load(&origin, &asset, kind.loss())? else {
                return Ok(None);
            };
            self.stack(stack)?;
            let host_rate = time_code_rate(&self.catalog.trees[self.root].layer.fields)?;
            if time_code_rate(&self.catalog.trees[stack].layer.fields)? != host_rate {
                self.context.recover(
                    "usd.reference_time",
                    "referenced layer has a different time-code rate",
                    None,
                )?;
            }
            stack
        } else {
            item.site.stack
        };
        let ids = &self.catalog.stacks[&stack];
        let target = match target {
            Some(target) => target,
            None => match layers::default_target(&self.catalog.trees, ids) {
                Some(target) => copy::absolute_path("", target, self.context)?,
                None => return self.missing(kind, "defaultPrim", stack),
            },
        };
        let mut previous = item.site.trail;
        while let Some(id) = previous {
            self.context.check_cancelled()?;
            let trail = &self.trails[id];
            if trail.stack == stack && trail.mapping.source == target {
                return Err(invalid(format_args!(
                    "cyclic composition arc to {target} in {}",
                    self.catalog.trees[stack].origin
                )));
            }
            previous = trail.previous;
        }
        let propagate = !kind.restricts_scope() && stack != self.root;
        let global_ids = if propagate {
            self.catalog.stacks[&self.root].as_slice()
        } else {
            &[]
        };
        let mut sources = Vec::new();
        for &tree in global_ids.iter().chain(ids) {
            self.context.check_cancelled()?;
            if let Some(row) = self.catalog.trees[tree].find(&target) {
                let source_stack = if global_ids.contains(&tree) {
                    self.root
                } else {
                    stack
                };
                push(&mut sources, (source_stack, tree, row), self.budget)?;
            }
        }
        if internal
            && !ids.contains(&item.site.tree)
            && !global_ids.contains(&item.site.tree)
            && let Some(row) = self.catalog.trees[item.site.tree].find(&target)
        {
            push(&mut sources, (stack, item.site.tree, row), self.budget)?;
        }
        if sources.is_empty() {
            return self.missing(kind, &target, stack);
        }
        let trail = self.trails.len();
        let destination = copy_text(destination, self.context)?;
        push(
            &mut self.trails,
            ArcTrail {
                previous: item.site.trail,
                stack,
                mapping: PathMapping {
                    source: target,
                    destination,
                    restricted: kind.restricts_scope(),
                },
            },
            self.budget,
        )?;
        let mut sites = self
            .budget
            .array(sources.len(), "OpenUSD composition targets")?;
        for (stack, tree, row) in sources {
            self.context.check_cancelled()?;
            sites.push(Site {
                stack,
                tree,
                row,
                trail: Some(trail),
                depth: item.site.depth + 1,
            });
        }
        Ok(Some(sites))
    }

    fn missing(
        &mut self,
        kind: ArcKind,
        target: &str,
        stack: usize,
    ) -> Result<Option<Vec<Site>>, ImportError> {
        self.context.recover(
            kind.loss(),
            format!(
                "cannot resolve {} target {target} in {}",
                kind.fields()[0],
                self.catalog.trees[stack].origin
            ),
            None,
        )?;
        Ok(None)
    }

    fn materialize(
        &self,
        sites: &[Site],
        parent: Option<usize>,
        name: &str,
    ) -> Result<Prim<'data>, ImportError> {
        let (field_count, property_count) = sites
            .iter()
            .try_fold((0usize, 0usize), |(fields, properties), &site| {
                let prim = self.prim(site);
                fields
                    .checked_add(prim.fields.len())
                    .zip(properties.checked_add(prim.properties.len()))
            })
            .ok_or_else(|| invalid("composed opinion count overflows"))?;
        let (mut field_names, _fields) = list::map(field_count, self.context)?;
        let (mut property_names, _properties) = list::map(property_count, self.context)?;
        let mut merged = Prim {
            parent,
            specifier: Specifier::Def,
            name: owned(name, self.context)?,
            type_name: std::borrow::Cow::Borrowed(""),
            fields: Vec::new(),
            properties: Vec::new(),
            variant_sets: Vec::new(),
        };
        for &site in sites {
            self.context.check_cancelled()?;
            let prim = self.prim(site);
            let copy = self.copier(Some(site));
            if merged.type_name.is_empty() && !prim.type_name.is_empty() {
                merged.type_name = copy.name(&prim.type_name)?;
            }
            for field in &prim.fields {
                self.context.check_cancelled()?;
                if !composition_field(&field.name)
                    && !unsupported_field(&field.name)
                    && field_names.insert(field.name.as_ref(), ()).is_none()
                {
                    push(&mut merged.fields, copy.field(field)?, self.budget)?;
                }
            }
            for property in &prim.properties {
                self.context.check_cancelled()?;
                match property_names.entry(property.name.as_ref()) {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        entry.insert(merged.properties.len());
                        push(
                            &mut merged.properties,
                            copy.property(property)?,
                            self.budget,
                        )?;
                    }
                    std::collections::hash_map::Entry::Occupied(entry) => {
                        let output = &mut merged.properties[*entry.get()];
                        if output.value.is_none() {
                            output.value = copy.property_value(property)?;
                        }
                        for field in &property.fields {
                            self.context.check_cancelled()?;
                            if !output
                                .fields
                                .iter()
                                .any(|authored| authored.name == field.name)
                            {
                                push(&mut output.fields, copy.field(field)?, self.budget)?;
                            }
                        }
                    }
                }
            }
        }
        Ok(merged)
    }
}

#[derive(Eq, PartialEq, Hash)]
struct ArcKey<'a> {
    asset: Option<(&'a str, &'a str)>,
    target: Option<&'a str>,
    offset: u64,
    scale: u64,
}

type ArcParts<'a> = (Option<&'a str>, Option<&'a str>, f64, f64);

fn arc_parts<'a>(value: &'a Value<'_>) -> Option<ArcParts<'a>> {
    Some(match value {
        Value::Reference(reference) => (
            reference.asset.as_deref(),
            reference.target.as_deref(),
            reference.offset,
            reference.scale,
        ),
        Value::Asset(path) => (Some(path), None, 0.0, 1.0),
        Value::Path(path) => (None, Some(path), 0.0, 1.0),
        _ => return None,
    })
}
