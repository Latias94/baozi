//! Expand USD inherits, references, payloads and specializes into opinion sites.
//! Sublayers supply the local stacks and variants select their own sites.
//! Each arc carries a bounded trail for cycle checks and namespace remapping.

use baozi_import::ImportError;

use crate::{
    copy_text, invalid,
    layer::{Value, push},
    stage::time_code_rate,
};

use super::{
    ArcTrail, COMPOSITION, Composer, REFERENCES, Site,
    copy::{self, PathMapping},
    layers,
    list::Item,
    stack::ImpliedInherit,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ArcKind {
    Inherit,
    Reference,
    Payload,
    Specialize,
}

impl ArcKind {
    pub(super) fn fields(self) -> &'static [&'static str] {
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

impl Composer<'_, '_, '_, '_> {
    pub(super) fn expand_arcs(
        &mut self,
        kind: ArcKind,
        sites: &[Site],
        selections: &[Site],
        destination: &str,
        result: &mut Vec<Site>,
        mut implied: Option<&mut Vec<ImpliedInherit>>,
    ) -> Result<(), ImportError> {
        let items = self.list(sites, kind.fields(), |item| self.arc_key(item))?;
        if items.is_empty() {
            return Ok(());
        }
        let selections = self.inherit_selections(selections, result)?;
        for item in items {
            self.context.check_cancelled()?;
            let Some(targets) = self.follow(kind, item, destination, implied.as_deref_mut())?
            else {
                continue;
            };
            let nested_implied = if kind == ArcKind::Specialize {
                None
            } else {
                implied.as_deref_mut()
            };
            for opinion in self.expand(&targets, &selections, destination, nested_implied)? {
                self.context.check_cancelled()?;
                push(result, opinion, self.budget)?;
                self.charge_opinions(1, result.len())?;
            }
        }
        Ok(())
    }

    fn arc_key(&self, item: Item) -> Result<ArcKey, ImportError> {
        // Match list edits in the authoring namespace. The time mapping is
        // part of the key even when a non-identity offset cannot be composed.
        let (asset, target, offset, scale) =
            arc_parts(self.item(item)).unwrap_or((None, None, 0.0, 1.0));
        let tree = &self.catalog.trees[item.site.tree];
        let asset = asset
            .map(
                |asset| match self.files.layer(&tree.origin).resolve(asset, self.context) {
                    Ok(path) => copy_text(path.as_str(), self.context),
                    Err(_) => {
                        let mut trimmed = asset;
                        while let Some(rest) = trimmed.strip_prefix("./") {
                            trimmed = rest;
                        }
                        copy_text(trimmed, self.context)
                    }
                },
            )
            .transpose()?;
        let owner = &tree.paths[item.site.row];
        let target = target
            .map(|target| copy::absolute_path(owner, target, self.context))
            .transpose()?;
        let bits = |v: f64| {
            if v == 0.0 {
                0.0_f64.to_bits()
            } else {
                v.to_bits()
            }
        };
        Ok(ArcKey {
            asset,
            target,
            offset: bits(offset),
            scale: bits(scale),
        })
    }

    pub(super) fn enclosing_stacks(
        &self,
        trail: Option<usize>,
    ) -> Result<Vec<(usize, Option<usize>)>, ImportError> {
        let mut chain = Vec::new();
        let mut current = trail;
        while let Some(id) = current {
            self.context.check_cancelled()?;
            let entry = &self.trails[id];
            push(&mut chain, (entry.stack, Some(id)), self.budget)?;
            current = entry.previous;
        }
        push(&mut chain, (self.root, None), self.budget)?;
        chain.reverse();
        let mut unique: Vec<(usize, Option<usize>)> = Vec::new();
        for (stack, enc_trail) in chain {
            if !unique.iter().any(|&(seen, _)| seen == stack) {
                push(&mut unique, (stack, enc_trail), self.budget)?;
            }
        }
        Ok(unique)
    }

    pub(super) fn check_cycle(
        &self,
        trail: Option<usize>,
        stack: usize,
        target: &str,
    ) -> Result<(), ImportError> {
        // Only the active trail defines a cycle. The same stack and path can
        // legitimately be brought into another branch of the stage.
        let mut previous = trail;
        while let Some(id) = previous {
            self.context.check_cancelled()?;
            let entry = &self.trails[id];
            if entry.stack == stack && entry.mapping.source == target {
                return Err(invalid(format_args!(
                    "cyclic composition arc to {target} in {}",
                    self.catalog.trees[stack].origin
                )));
            }
            previous = entry.previous;
        }
        Ok(())
    }

    pub(super) fn push_trail(
        &mut self,
        previous: Option<usize>,
        stack: usize,
        source: &str,
        destination: &str,
        restricted: bool,
    ) -> Result<usize, ImportError> {
        let trail = self.trails.len();
        let source = copy_text(source, self.context)?;
        let destination = copy_text(destination, self.context)?;
        push(
            &mut self.trails,
            ArcTrail {
                previous,
                stack,
                mapping: PathMapping {
                    source,
                    destination,
                    restricted,
                },
            },
            self.budget,
        )?;
        self.charge_opinions(0, 1)?;
        Ok(trail)
    }

    fn follow(
        &mut self,
        kind: ArcKind,
        item: Item,
        destination: &str,
        implied: Option<&mut Vec<ImpliedInherit>>,
    ) -> Result<Option<Vec<Site>>, ImportError> {
        let (asset, target, offset, scale) =
            arc_parts(self.item(item)).ok_or_else(|| invalid("invalid composition arc value"))?;
        // This compositor does not retime samples across arcs. Recover by
        // omitting the arc instead of binding samples at incorrect times.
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
        self.check_cycle(item.site.trail, stack, &target)?;

        if kind == ArcKind::Specialize {
            // Fallback opinions can be authored in the enclosing stacks too.
            // A layer shared by those stacks should contribute only once.
            let mut chain = self.enclosing_stacks(item.site.trail)?;
            if !chain.iter().any(|&(seen, _)| seen == stack) {
                push(&mut chain, (stack, item.site.trail), self.budget)?;
            }
            let mut seen_trees: Vec<usize> = Vec::new();
            let mut sites = Vec::new();
            for (source_stack, source_trail) in chain {
                self.context.check_cancelled()?;
                let mut rows = Vec::new();
                for &tree in &self.catalog.stacks[&source_stack] {
                    self.context.check_cancelled()?;
                    if seen_trees.contains(&tree) {
                        continue;
                    }
                    push(&mut seen_trees, tree, self.budget)?;
                    if let Some(row) = self.catalog.trees[tree].find(&target) {
                        push(&mut rows, (tree, row), self.budget)?;
                    }
                }
                if internal
                    && source_stack == stack
                    && !seen_trees.contains(&item.site.tree)
                    && let Some(row) = self.catalog.trees[item.site.tree].find(&target)
                {
                    push(&mut seen_trees, item.site.tree, self.budget)?;
                    push(&mut rows, (item.site.tree, row), self.budget)?;
                }
                if rows.is_empty() {
                    continue;
                }
                let prev = if source_stack == stack {
                    item.site.trail
                } else {
                    source_trail
                };
                let trail = self.push_trail(prev, source_stack, &target, destination, false)?;
                for (tree, row) in rows {
                    push(
                        &mut sites,
                        Site {
                            stack: source_stack,
                            tree,
                            row,
                            trail: Some(trail),
                            depth: item.site.depth + 1,
                        },
                        self.budget,
                    )?;
                }
            }
            if sites.is_empty() {
                return self.missing(kind, &target, stack);
            }
            return Ok(Some(sites));
        }

        let mut sources = Vec::new();
        for &tree in ids {
            self.context.check_cancelled()?;
            if let Some(row) = self.catalog.trees[tree].find(&target) {
                push(&mut sources, (stack, tree, row), self.budget)?;
            }
        }
        if internal
            && !ids.contains(&item.site.tree)
            && let Some(row) = self.catalog.trees[item.site.tree].find(&target)
        {
            push(&mut sources, (stack, item.site.tree, row), self.budget)?;
        }

        let mut has_implied = false;
        if kind == ArcKind::Inherit && stack != self.root {
            let mut outer = Vec::new();
            for (anc_stack, anc_trail) in self.enclosing_stacks(item.site.trail)? {
                if anc_stack == stack {
                    continue;
                }
                if self.catalog.stacks[&anc_stack].iter().any(|tree| {
                    !ids.contains(tree) && self.catalog.trees[*tree].find(&target).is_some()
                }) {
                    has_implied = true;
                }
                push(&mut outer, (anc_stack, anc_trail), self.budget)?;
            }
            if has_implied && let Some(sink) = implied {
                push(
                    sink,
                    ImpliedInherit::new(
                        copy_text(&target, self.context)?,
                        stack,
                        outer,
                        item.site.depth + 1,
                    ),
                    self.budget,
                )?;
            }
        }

        if sources.is_empty() {
            if has_implied {
                return Ok(None);
            }
            return self.missing(kind, &target, stack);
        }
        let trail = self.push_trail(
            item.site.trail,
            stack,
            &target,
            destination,
            kind.restricts_scope(),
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
}

#[derive(Eq, PartialEq, Hash)]
struct ArcKey {
    asset: Option<String>,
    target: Option<String>,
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
