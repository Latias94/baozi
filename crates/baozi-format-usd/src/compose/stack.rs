//! Flatten composed USD prims from bounded layer stacks.
//! Resolve strongest-first opinions in LIVRPS order (local, inherits, variants,
//! references, payloads, specializes), with sublayers in the local stack.

use baozi_import::{ImportError, ImportLimits};

use crate::{
    copy_text, invalid,
    layer::{Layer, Specifier, Value, field, push},
};

use super::{Composer, Site, arcs::ArcKind, check_unsupported, copy, layers, list};

pub(super) struct ImpliedInherit {
    target: String,
    source_stack: usize,
    ancestors: Vec<(usize, Option<usize>)>,
    depth: usize,
}

impl ImpliedInherit {
    pub(super) fn new(
        target: String,
        source_stack: usize,
        ancestors: Vec<(usize, Option<usize>)>,
        depth: usize,
    ) -> Self {
        Self {
            target,
            source_stack,
            ancestors,
            depth,
        }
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
            let sites = self.expand(&group.sites, &[], &path, None)?;
            let specifier = sites
                .iter()
                .find_map(|&site| {
                    let specifier = self.prim(site).specifier;
                    (specifier != Specifier::Over).then_some(specifier)
                })
                .unwrap_or(Specifier::Over);
            if specifier == Specifier::Class || self.active_opinion(&sites) == Some(false) {
                continue;
            }
            ImportLimits::check_count(
                "OpenUSD composed prims",
                prims.len() + 1,
                self.context.limits().max_nodes,
            )?;
            let row = prims.len();
            let name = &self.prim(group.sites[0]).name;
            let mut prim = self.materialize(&sites, parent, name)?;
            prim.specifier = specifier;
            push(&mut prims, prim, self.budget)?;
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
        // The weakest-first traversal fixes sibling order on first sight.
        // Reverse each group separately so field resolution sees its strongest site first.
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

    pub(super) fn charge_opinions(
        &mut self,
        added: usize,
        per_prim: usize,
    ) -> Result<(), ImportError> {
        // Bound both fan-out at a single prim and cumulative expansion. A
        // shallow graph can still multiply opinions through repeated arcs.
        let max_nodes = self.context.limits().max_nodes;
        let per_prim_limit = max_nodes.saturating_mul(8).clamp(64, 4_096);
        ImportLimits::check_count(
            "OpenUSD prim composition opinions",
            per_prim,
            per_prim_limit,
        )?;
        self.opinions = self.opinions.saturating_add(added);
        let total_limit = max_nodes.saturating_mul(32).clamp(256, 512_000);
        ImportLimits::check_count("OpenUSD composition opinions", self.opinions, total_limit)?;
        let trail_limit = max_nodes.saturating_mul(16).clamp(128, 256_000);
        ImportLimits::check_count("OpenUSD composition arcs", self.trails.len(), trail_limit)
    }

    pub(super) fn expand(
        &mut self,
        sites: &[Site],
        selections: &[Site],
        destination: &str,
        mut implied_out: Option<&mut Vec<ImpliedInherit>>,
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
        self.charge_opinions(sites.len(), result.len())?;
        if self.active_opinion(sites) == Some(false) {
            return Ok(result);
        }
        let mut local_implied = Vec::new();
        {
            let sink = implied_out.as_deref_mut().unwrap_or(&mut local_implied);
            self.expand_arcs(
                ArcKind::Inherit,
                sites,
                selections,
                destination,
                &mut result,
                Some(sink),
            )?;
        }
        // References and payloads can expose implied inherits. Record where
        // same-stack inherit opinions belong before appending weaker arcs.
        let mut i_insert = result.len();
        self.expand_variants(
            sites,
            selections,
            destination,
            &mut result,
            &mut local_implied,
        )?;
        self.expand_arcs(
            ArcKind::Reference,
            sites,
            selections,
            destination,
            &mut result,
            Some(&mut local_implied),
        )?;
        self.expand_arcs(
            ArcKind::Payload,
            sites,
            selections,
            destination,
            &mut result,
            Some(&mut local_implied),
        )?;
        if !local_implied.is_empty() {
            self.apply_implied_inherits(
                sites,
                selections,
                destination,
                &mut result,
                &mut i_insert,
                local_implied,
                implied_out,
            )?;
        }
        self.expand_arcs(
            ArcKind::Specialize,
            sites,
            selections,
            destination,
            &mut result,
            None,
        )?;
        Ok(result)
    }

    #[expect(clippy::too_many_arguments)]
    fn apply_implied_inherits(
        &mut self,
        sites: &[Site],
        selections: &[Site],
        destination: &str,
        result: &mut Vec<Site>,
        i_insert: &mut usize,
        implied: Vec<ImpliedInherit>,
        mut implied_out: Option<&mut Vec<ImpliedInherit>>,
    ) -> Result<(), ImportError> {
        let uniform_stack = sites
            .first()
            .map(|site| site.stack)
            .filter(|&stack| sites.iter().all(|site| site.stack == stack));
        let mut seen: Vec<(usize, String)> = Vec::new();
        let inherited = self.inherit_selections(selections, result)?;
        for mut entry in implied {
            self.context.check_cancelled()?;
            if let (Some(cur_stack), Some(parent_sink)) =
                (uniform_stack, implied_out.as_deref_mut())
            {
                if let Some(pos) = entry
                    .ancestors
                    .iter()
                    .rposition(|&(stack, _)| stack == cur_stack)
                {
                    let (anc_stack, anc_trail) = entry.ancestors[pos];
                    entry.ancestors.truncate(pos);
                    if !seen
                        .iter()
                        .any(|(stack, target)| *stack == anc_stack && target == &entry.target)
                    {
                        push(
                            &mut seen,
                            (anc_stack, copy_text(&entry.target, self.context)?),
                            self.budget,
                        )?;
                        let hoisted = self.expand_implied_at(
                            anc_stack,
                            anc_trail,
                            entry.source_stack,
                            &entry.target,
                            entry.depth,
                            &inherited,
                            destination,
                        )?;
                        let count = hoisted.len();
                        self.splice_opinions(result, *i_insert, hoisted)?;
                        *i_insert += count;
                    }
                }
                if !entry.ancestors.is_empty() {
                    push(parent_sink, entry, self.budget)?;
                }
            } else {
                for (index, &(anc_stack, anc_trail)) in entry.ancestors.iter().enumerate() {
                    self.context.check_cancelled()?;
                    if seen
                        .iter()
                        .any(|(stack, target)| *stack == anc_stack && target == &entry.target)
                    {
                        continue;
                    }
                    push(
                        &mut seen,
                        (anc_stack, copy_text(&entry.target, self.context)?),
                        self.budget,
                    )?;
                    let hoisted = self.expand_implied_at(
                        anc_stack,
                        anc_trail,
                        entry.source_stack,
                        &entry.target,
                        entry.depth,
                        &inherited,
                        destination,
                    )?;
                    if hoisted.is_empty() {
                        continue;
                    }
                    let count = hoisted.len();
                    let position = if uniform_stack == Some(anc_stack) {
                        let pos = *i_insert;
                        *i_insert += count;
                        pos
                    } else {
                        let stronger = &entry.ancestors[..=index];
                        result
                            .iter()
                            .position(|site| {
                                !stronger.iter().any(|&(stack, _)| stack == site.stack)
                            })
                            .unwrap_or(result.len())
                    };
                    self.splice_opinions(result, position, hoisted)?;
                }
            }
        }
        Ok(())
    }

    #[expect(clippy::too_many_arguments)]
    fn expand_implied_at(
        &mut self,
        anc_stack: usize,
        anc_trail: Option<usize>,
        source_stack: usize,
        target: &str,
        depth: usize,
        selections: &[Site],
        destination: &str,
    ) -> Result<Vec<Site>, ImportError> {
        self.check_depth(depth)?;
        self.check_cycle(anc_trail, anc_stack, target)?;
        let excluded = &self.catalog.stacks[&source_stack];
        let ids = &self.catalog.stacks[&anc_stack];
        let mut sources = Vec::new();
        for &tree in ids {
            self.context.check_cancelled()?;
            if excluded.contains(&tree) {
                continue;
            }
            if let Some(row) = self.catalog.trees[tree].find(target) {
                push(&mut sources, (anc_stack, tree, row), self.budget)?;
            }
        }
        if sources.is_empty() {
            return Ok(Vec::new());
        }
        let trail = self.push_trail(anc_trail, anc_stack, target, destination, false)?;
        let mut targets = self
            .budget
            .array(sources.len(), "OpenUSD implied inherit targets")?;
        for (stack, tree, row) in sources {
            self.context.check_cancelled()?;
            targets.push(Site {
                stack,
                tree,
                row,
                trail: Some(trail),
                depth,
            });
        }
        self.expand(&targets, selections, destination, None)
    }

    fn splice_opinions(
        &mut self,
        result: &mut Vec<Site>,
        position: usize,
        hoisted: Vec<Site>,
    ) -> Result<(), ImportError> {
        if hoisted.is_empty() {
            return Ok(());
        }
        let added = hoisted.len();
        let new_len = result
            .len()
            .checked_add(added)
            .ok_or_else(|| invalid("composed opinion count overflows"))?;
        self.charge_opinions(added, new_len)?;
        self.budget.charge_arrays(&[(added, size_of::<Site>())])?;
        result
            .try_reserve(added)
            .map_err(|_| ImportError::allocation("OpenUSD composed opinions", added))?;
        result.splice(position..position, hoisted);
        Ok(())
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
}
