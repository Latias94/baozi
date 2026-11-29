use baozi_core::NodeId;
use baozi_import::{ImportContext, ImportError, ImportLimits, ImportMode};

use crate::{
    Files, copy_text, decode, invalid, is_layer_path,
    layer::{ListOp, Prim, Reference, Value, push},
};

use super::{Index, Projection, Scope, has_items, time_code_rate};

impl Projection<'_> {
    pub(super) fn project_reference(
        &mut self,
        arc: &ArcTarget<'_>,
        index: &Index<'_, '_>,
        row: usize,
        node: NodeId,
        files: &Files<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        ImportLimits::check_count(
            "OpenUSD composition depth",
            self.active.len() + 1,
            ctx.limits().max_depth.min(32),
        )?;
        let local_order = index.nth(row).value("xformOpOrder").is_some();
        if let Some(asset) = arc.asset {
            let resolved = files.read_path(asset, ctx, |_| Ok(()));
            let (path, bytes) = match resolved {
                Ok(resolved) => resolved,
                Err(error) if ctx.mode() == ImportMode::Lenient && error.is_not_found() => {
                    return ctx.recover("usd.reference", error.to_string(), None);
                }
                Err(error) => return Err(error),
            };
            if !is_layer_path(&path) {
                return ctx.recover(
                    "usd.reference",
                    format!("unsupported layer asset {path}"),
                    None,
                );
            }
            let referenced = decode(&bytes, &path, self.budget, ctx)?;
            if time_code_rate(&referenced.fields)? != self.timeline.rate {
                ctx.recover(
                    "usd.reference_time",
                    "referenced layer has a different time-code rate",
                    None,
                )?;
            }
            let nested = Index::new(&referenced, self.budget, ctx)?;
            self.project_target(
                arc.target,
                &nested,
                node,
                &files.layer(&path),
                local_order,
                ctx,
            )
        } else {
            self.project_target(arc.target, index, node, files, local_order, ctx)
        }
    }

    fn project_target(
        &mut self,
        target: Option<&str>,
        index: &Index<'_, '_>,
        node: NodeId,
        files: &Files<'_>,
        skip_root_transform: bool,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let choice = match target {
            Some(path) => index.ordinal(path),
            None => index.default_prim(),
        };
        let Some(root) = choice else {
            return ctx.recover(
                "usd.reference",
                format!(
                    "cannot resolve referenced prim {target:?} in {}",
                    files.origin
                ),
                None,
            );
        };
        let path = index.path(root);
        if self
            .active
            .iter()
            .any(|(origin, active)| origin == files.origin && active == path)
        {
            return Err(invalid(format_args!("cyclic reference to {path}")));
        }
        let origin = files.origin.clone();
        push(
            &mut self.active,
            (origin, copy_text(path, ctx)?),
            self.budget,
        )?;
        let mut scope = Scope::new(files, root..index.ends[root], Some(node));
        scope.skip_root_transform = skip_root_transform;
        let result = self.project_scope(index, scope, ctx);
        self.active.pop();
        result
    }
}

pub(super) fn arc<'a>(
    prim: &'a Prim<'_>,
    path: &str,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<ArcTarget<'a>>, ImportError> {
    let mut result = None;
    for field in &prim.fields {
        if !matches!(field.name.as_ref(), "references" | "payload" | "payloads")
            || !has_items(&field.value)
        {
            continue;
        }
        let item = if let Value::Array(items) = &field.value {
            if let [item] = items.as_slice() {
                Some(item)
            } else {
                None
            }
        } else {
            Some(&field.value)
        };
        let target = match item {
            Some(Value::Reference(Reference {
                asset,
                target,
                offset,
                scale,
            })) if *offset == 0.0 && *scale == 1.0 => Some(ArcTarget {
                asset: asset.as_deref(),
                target: target.as_deref(),
            }),
            Some(Value::Asset(asset)) => Some(ArcTarget {
                asset: Some(asset),
                target: None,
            }),
            Some(Value::Path(path)) => Some(ArcTarget {
                asset: None,
                target: Some(path),
            }),
            _ => None,
        };
        if result.is_some()
            || target.is_none()
            || matches!(field.operation, Some(ListOp::Delete | ListOp::Reorder))
        {
            ctx.recover(
                "usd.composition",
                format!("unsupported list editing or time mapping at {path}"),
                None,
            )?;
            return Ok(None);
        }
        result = target;
    }
    Ok(result)
}

pub(super) struct ArcTarget<'a> {
    asset: Option<&'a str>,
    target: Option<&'a str>,
}
