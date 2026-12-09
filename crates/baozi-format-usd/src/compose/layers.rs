use std::{collections::HashMap, sync::Arc};

use baozi_import::{
    AssetPath, ImportError, ImportLimits, ImportMode, util::alloc::try_reserve_map,
};

use crate::{
    decode, invalid, is_layer_path,
    layer::{Field, Layer, Value, field, push},
    stage::time_code_rate,
};

use super::{Composer, copy, list};

pub(super) struct BranchChoice<'a> {
    pub(super) set: crate::layer::Name<'a>,
    pub(super) selection: crate::layer::Name<'a>,
    pub(super) tree: usize,
}

pub(super) struct Tree<'a> {
    pub(super) origin: Arc<AssetPath>,
    pub(super) layer: Layer<'a>,
    pub(super) roots: Vec<usize>,
    pub(super) children: Vec<Vec<usize>>,
    pub(super) variants: Vec<Vec<BranchChoice<'a>>>,
    pub(super) paths: Vec<String>,
    lookup: Vec<usize>,
}

impl Tree<'_> {
    pub(super) fn find(&self, path: &str) -> Option<usize> {
        self.lookup
            .binary_search_by(|&row| self.paths[row].as_str().cmp(path))
            .ok()
            .map(|index| self.lookup[index])
    }
}

#[derive(Default)]
pub(super) struct Catalog<'a> {
    pub(super) trees: Vec<Tree<'a>>,
    loaded: HashMap<Arc<AssetPath>, usize>,
    pub(super) stacks: HashMap<usize, Vec<usize>>,
}

impl<'data> Composer<'data, '_, '_, '_> {
    pub(super) fn register_root(
        &mut self,
        path: AssetPath,
        layer: Layer<'data>,
    ) -> Result<usize, ImportError> {
        self.budget.charge_arrays(&[
            (1, size_of::<AssetPath>() + 2 * size_of::<usize>()),
            (path.as_str().len(), 1),
        ])?;
        let origin = Arc::new(path);
        let index = self.add_tree(Arc::clone(&origin), layer, None, 0)?;
        self.budget
            .charge_arrays(&[(1, 3 * (size_of::<(Arc<AssetPath>, usize)>() + 1))])?;
        try_reserve_map(&mut self.catalog.loaded, 1, "OpenUSD layer lookup")?;
        self.catalog.loaded.insert(origin, index);
        Ok(index)
    }

    fn add_tree(
        &mut self,
        origin: Arc<AssetPath>,
        layer: Layer<'data>,
        prefix: Option<&str>,
        depth: usize,
    ) -> Result<usize, ImportError> {
        self.check_depth(depth)?;
        let count = layer.prims.len();
        let mut roots = Vec::new();
        let mut children = self
            .budget
            .array::<Vec<usize>>(count, "OpenUSD source child lists")?;
        let mut paths: Vec<String> = self.budget.array(count, "OpenUSD source paths")?;
        let mut lookup = self.budget.array(count, "OpenUSD source lookup")?;
        let mut variants = self.budget.array(count, "OpenUSD variant index")?;
        for (row, prim) in layer.prims.iter().enumerate() {
            self.context.check_cancelled()?;
            let path = if row == 0
                && prim.parent.is_none()
                && let Some(prefix) = prefix
            {
                crate::copy_text(prefix, self.context)?
            } else if let Some(parent) = prim.parent {
                let parent_path = paths
                    .get(parent)
                    .ok_or_else(|| invalid("a source prim precedes its parent"))?;
                push(&mut children[parent], row, self.budget)?;
                copy::joined(&[parent_path, "/", &prim.name], self.context)?
            } else {
                push(&mut roots, row, self.budget)?;
                copy::joined(&["/", &prim.name], self.context)?
            };
            lookup.push(row);
            paths.push(path);
            children.push(Vec::new());
            variants.push(Vec::new());
        }
        lookup.sort_unstable_by(|&a, &b| paths[a].cmp(&paths[b]));
        for pair in lookup.windows(2) {
            self.context.check_cancelled()?;
            if paths[pair[0]] == paths[pair[1]] {
                return Err(invalid(format_args!(
                    "duplicate prim path {}",
                    paths[pair[0]]
                )));
            }
        }
        let index = self.catalog.trees.len();
        push(
            &mut self.catalog.trees,
            Tree {
                origin,
                layer,
                roots,
                children,
                variants,
                paths,
                lookup,
            },
            self.budget,
        )?;
        for row in 0..count {
            self.context.check_cancelled()?;
            let sets = std::mem::take(&mut self.catalog.trees[index].layer.prims[row].variant_sets);
            if sets.is_empty() {
                continue;
            }
            let prefix = crate::copy_text(&self.catalog.trees[index].paths[row], self.context)?;
            let mut choices = Vec::new();
            for set in sets {
                self.context.check_cancelled()?;
                for choice in set.variants {
                    let origin = Arc::clone(&self.catalog.trees[index].origin);
                    let tree = self.add_tree(origin, choice.layer, Some(&prefix), depth + 1)?;
                    push(
                        &mut choices,
                        BranchChoice {
                            set: super::owned(&set.name, self.context)?,
                            selection: choice.selection,
                            tree,
                        },
                        self.budget,
                    )?;
                }
            }
            self.catalog.trees[index].variants[row] = choices;
        }
        Ok(index)
    }

    pub(super) fn load(
        &mut self,
        origin: &Arc<AssetPath>,
        reference: &str,
        loss: &'static str,
    ) -> Result<Option<usize>, ImportError> {
        self.context.check_cancelled()?;
        let files = self.files.layer(origin);
        let path = files.resolve(reference, self.context)?;
        if let Some(&source) = self.catalog.loaded.get(&path) {
            return Ok(Some(source));
        }
        if !is_layer_path(&path) {
            return self
                .context
                .recover(loss, format!("unsupported layer asset {path}"), None)
                .map(|()| None);
        }
        let (path, bytes) = match files.read_path(reference, self.context, |_| Ok(())) {
            Ok(output) => output,
            Err(error) if self.context.mode() == ImportMode::Lenient && error.is_not_found() => {
                return self
                    .context
                    .recover(loss, error.to_string(), None)
                    .map(|()| None);
            }
            Err(error) => return Err(error),
        };
        let raw = decode(&bytes, &path, self.budget, self.context)?;
        let raw = copy::layer(&raw, self.budget, self.context)?;
        self.register_root(path, raw).map(Some)
    }

    pub(super) fn stack(&mut self, root: usize) -> Result<(), ImportError> {
        if self.catalog.stacks.contains_key(&root) {
            return Ok(());
        }
        let mut rows = Vec::new();
        let mut active = Vec::new();
        let rate = time_code_rate(&self.catalog.trees[root].layer.fields)?;
        self.sub_layers(root, rate, &mut rows, &mut active)?;
        self.budget
            .charge_arrays(&[(1, 3 * (size_of::<(usize, Vec<usize>)>() + 1))])?;
        try_reserve_map(&mut self.catalog.stacks, 1, "OpenUSD layer stack lookup")?;
        self.catalog.stacks.insert(root, rows);
        Ok(())
    }

    fn sub_layers(
        &mut self,
        tree: usize,
        rate: f64,
        rows: &mut Vec<usize>,
        active: &mut Vec<usize>,
    ) -> Result<(), ImportError> {
        self.context.check_cancelled()?;
        self.check_depth(active.len())?;
        if active.contains(&tree) {
            return Err(invalid(format_args!(
                "cyclic sublayer stack at {}",
                self.catalog.trees[tree].origin
            )));
        }
        if rows.contains(&tree) {
            return Ok(());
        }
        ImportLimits::check_count(
            "OpenUSD sublayer stack files",
            rows.len() + 1,
            self.context.limits().max_files,
        )?;
        let source = &self.catalog.trees[tree];
        super::check_unsupported(&source.layer.fields, source.origin.as_str(), self.context)?;
        let origin = Arc::clone(&source.origin);
        let fields = &source.layer.fields;
        if !active.is_empty()
            && (field(fields, "timeCodesPerSecond").is_some()
                || field(fields, "framesPerSecond").is_some())
            && time_code_rate(fields)? != rate
        {
            self.context.recover(
                "usd.composition",
                format!("sublayer {origin} has a different time-code rate"),
                None,
            )?;
        }
        push(rows, tree, self.budget)?;
        push(active, tree, self.budget)?;
        let count = sublayer_items(fields).len();
        for index in 0..count {
            self.context.check_cancelled()?;
            let layers = sublayer_items(&self.catalog.trees[tree].layer.fields);
            let path = match &layers[index] {
                Value::Reference(reference)
                    if reference.offset != 0.0 || reference.scale != 1.0 =>
                {
                    self.context.recover(
                        "usd.composition",
                        format!("non-identity sublayer LayerOffset in {origin}"),
                        None,
                    )?;
                    continue;
                }
                Value::Reference(reference) => reference.asset.as_deref(),
                Value::Asset(path) | Value::Text(path) => Some(path.as_ref()),
                _ => return Err(invalid("subLayers must contain layer asset paths")),
            }
            .filter(|path| !path.is_empty())
            .ok_or_else(|| invalid("empty sublayer asset path"))?;
            let path = crate::copy_text(path, self.context)?;
            if let Some(child) = self.load(&origin, &path, "usd.composition")? {
                self.sub_layers(child, rate, rows, active)?;
            }
        }
        active.pop();
        Ok(())
    }

    pub(super) fn check_depth(&self, depth: usize) -> Result<(), ImportError> {
        ImportLimits::check_count(
            "OpenUSD composition depth",
            depth,
            self.context.limits().max_depth.min(32),
        )
    }
}

fn sublayer_items<'a, 'data>(fields: &'a [Field<'data>]) -> &'a [Value<'data>] {
    field(fields, "subLayers")
        .map(list::items)
        .unwrap_or_default()
}

pub(super) fn default_target<'a>(trees: &'a [Tree<'_>], ids: &[usize]) -> Option<&'a str> {
    ids.iter()
        .find_map(|&id| field(&trees[id].layer.fields, "defaultPrim").and_then(Value::text))
        .filter(|value| !value.is_empty())
}

pub(super) fn stage_fields<'a>(
    trees: &[Tree<'_>],
    ids: &[usize],
    copy: &copy::CopyValues<'_, '_>,
) -> Result<Vec<Field<'a>>, ImportError> {
    let mut fields = Vec::new();
    let count = ids
        .iter()
        .map(|&id| trees[id].layer.fields.len())
        .try_fold(0usize, usize::checked_add)
        .ok_or_else(|| invalid("layer metadata count overflows"))?;
    let (mut added, _reservation) = list::map(count, copy.ctx)?;
    for (strength, &id) in ids.iter().enumerate() {
        for field in &trees[id].layer.fields {
            copy.ctx.check_cancelled()?;
            if strength != 0
                && matches!(
                    field.name.as_ref(),
                    "metersPerUnit" | "upAxis" | "documentation"
                )
            {
                continue;
            }
            if field.name != "subLayers"
                && !super::unsupported_field(&field.name)
                && added.insert(field.name.as_ref(), ()).is_none()
            {
                push(&mut fields, copy.field(field)?, copy.budget)?;
            }
        }
    }
    Ok(fields)
}
