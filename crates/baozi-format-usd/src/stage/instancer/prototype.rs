use std::{ops::Range, slice};

use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits};
use glam::DMat4;

use crate::{
    invalid,
    layer::{ListOp, Prim, Specifier, Value, field, paths, push},
    stage::{Index, has_items, metadata_bool},
    xform,
};

pub(super) const LOSS: &str = "usd.point_instancer";

pub(in crate::stage) fn supported_host(
    index: &Index<'_, '_>,
    row: usize,
    start: usize,
    ctx: &mut ImportContext<'_>,
) -> Result<bool, ImportError> {
    if field(&index.layer.fields, "subLayers").is_some_and(has_items) {
        return unsupported(index, row, "sublayer composition", ctx);
    }
    if field(&index.layer.fields, "relocates").is_some_and(has_items) {
        return unsupported(index, row, "layer relocates", ctx);
    }
    if !static_opinions(index, row, ctx)? || !supported_xform(index, row, ctx)? {
        return Ok(false);
    }
    let prim = index.nth(row);
    for (i, property) in prim.properties.iter().enumerate() {
        xform::checkpoint(i, ctx)?;
        if matches!(
            property.name.as_ref(),
            "velocities" | "angularVelocities" | "accelerations"
        ) && property.value.as_ref().is_some_and(has_items)
        {
            return unsupported(index, row, &property.name, ctx);
        }
        if property.name.starts_with("primvars:")
            && property.value.as_ref().is_some_and(has_items)
            && field(&property.fields, "interpolation")
                .and_then(Value::text)
                .is_some_and(|value| value != "constant")
        {
            return unsupported(index, row, "per-instance primvars", ctx);
        }
    }
    if field(&prim.fields, "inactiveIds").is_some_and(has_items) {
        return unsupported(index, row, "inactiveIds list editing", ctx);
    }
    if prim.property("prototypes").is_some_and(|property| {
        property.fields.iter().any(|field| {
            field.name == "targetPaths"
                && matches!(field.operation, Some(ListOp::Delete | ListOp::Reorder))
        })
    }) {
        return unsupported(index, row, "prototype relationship list editing", ctx);
    }
    for ancestor in ancestors(index, index.parent(row), start) {
        ctx.check_cancelled()?;
        if !composition(index, ancestor, ctx)? {
            return Ok(false);
        }
        if index
            .nth(ancestor)
            .value("visibility.timeSamples")
            .is_some_and(authored_samples)
        {
            return unsupported(index, ancestor, "time-sampled visibility", ctx);
        }
    }
    for ancestor in ancestors(index, Some(row), start) {
        ctx.check_cancelled()?;
        if !visible(index.nth(ancestor))? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn ancestors<'a>(
    index: &'a Index<'_, '_>,
    start: Option<usize>,
    lower: usize,
) -> impl Iterator<Item = usize> + 'a {
    std::iter::successors(start, |&row| index.parent(row)).take_while(move |&row| row >= lower)
}

fn visible(prim: &Prim<'_>) -> Result<bool, ImportError> {
    match prim.value("visibility") {
        None | Some(Value::None) => Ok(true),
        Some(value) => match value.text() {
            Some("inherited") => Ok(true),
            Some("invisible") => Ok(false),
            _ => Err(invalid("visibility must be inherited or invisible")),
        },
    }
}

fn composition(
    index: &Index<'_, '_>,
    row: usize,
    ctx: &mut ImportContext<'_>,
) -> Result<bool, ImportError> {
    for (i, field) in index.nth(row).fields.iter().enumerate() {
        xform::checkpoint(i, ctx)?;
        if matches!(
            field.name.as_ref(),
            "references"
                | "payload"
                | "payloads"
                | "inherits"
                | "specializes"
                | "variantSet"
                | "variantSets"
                | "variants"
                | "relocates"
                | "clips"
                | "clipSets"
        ) && has_items(&field.value)
        {
            return unsupported(index, row, &field.name, ctx);
        }
    }
    Ok(true)
}

fn static_opinions(
    index: &Index<'_, '_>,
    row: usize,
    ctx: &mut ImportContext<'_>,
) -> Result<bool, ImportError> {
    if !composition(index, row, ctx)? {
        return Ok(false);
    }
    for (i, property) in index.nth(row).properties.iter().enumerate() {
        xform::checkpoint(i, ctx)?;
        if !property.value.as_ref().is_some_and(has_items) {
            continue;
        }
        if let Some(name) = property.name.strip_suffix(".timeSamples") {
            if !matches!(name, "extent" | "extentsHint")
                && property.value.as_ref().is_some_and(authored_samples)
            {
                return unsupported(index, row, &format!("time-sampled {name}"), ctx);
            }
        } else if property.name.ends_with(".connect") {
            return unsupported(index, row, &property.name, ctx);
        }
    }
    Ok(true)
}

fn authored_samples(value: &Value<'_>) -> bool {
    has_items(value) && !matches!(value, Value::Dictionary(samples) if samples.is_empty())
}

fn supported_xform(
    index: &Index<'_, '_>,
    row: usize,
    ctx: &mut ImportContext<'_>,
) -> Result<bool, ImportError> {
    // The ordinary xform reader may skip an unsupported operation in Lenient
    // mode. A prototype must be complete before any of its meshes are reused.
    let prim = index.nth(row);
    let Some(order) = prim.value("xformOpOrder") else {
        return Ok(true);
    };
    let order = order
        .sequence()
        .ok_or_else(|| invalid("xformOpOrder must be an array"))?;
    let (mut authored, _bytes) = paths::lookup(prim.properties.len(), ctx)?;
    for (i, property) in prim.properties.iter().enumerate() {
        xform::checkpoint(i, ctx)?;
        if property.name.starts_with("xformOp:") && property.value.is_some() {
            authored.insert(property.name.as_ref(), ());
        }
    }
    for (i, operation) in order.iter().enumerate() {
        xform::checkpoint(i, ctx)?;
        let name = operation
            .text()
            .ok_or_else(|| invalid("xformOpOrder entries must be tokens"))?;
        if name == "!resetXformStack!" {
            continue;
        }
        let name = name.strip_prefix("!invert!").unwrap_or(name);
        let kind = name
            .strip_prefix("xformOp:")
            .and_then(|value| value.split(':').next());
        if !authored.contains_key(name)
            || !matches!(
                kind,
                Some(
                    "transform"
                        | "translate"
                        | "translateX"
                        | "translateY"
                        | "translateZ"
                        | "scale"
                        | "scaleX"
                        | "scaleY"
                        | "scaleZ"
                        | "rotateX"
                        | "rotateY"
                        | "rotateZ"
                        | "rotateXYZ"
                        | "rotateXZY"
                        | "rotateYXZ"
                        | "rotateYZX"
                        | "rotateZXY"
                        | "rotateZYX"
                        | "orient"
                )
            )
        {
            return unsupported(index, row, name, ctx);
        }
    }
    Ok(true)
}

fn unsupported(
    index: &Index<'_, '_>,
    row: usize,
    reason: &str,
    ctx: &mut ImportContext<'_>,
) -> Result<bool, ImportError> {
    ctx.recover(
        LOSS,
        format!(
            "{}: {reason} is outside the static PointInstancer profile",
            index.path(row)
        ),
        None,
    )?;
    Ok(false)
}

pub(super) fn mesh_leaves(
    index: &Index<'_, '_>,
    root: usize,
    start: usize,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<Vec<(usize, DMat4)>>, ImportError> {
    let mut defined_namespace = true;
    for ancestor in ancestors(index, index.parent(root), start) {
        ctx.check_cancelled()?;
        let prim = index.nth(ancestor);
        if disabled(prim) {
            unsupported(index, ancestor, "inactive prototype namespace", ctx)?;
            return Ok(None);
        }
        if !composition(index, ancestor, ctx)? {
            return Ok(None);
        }
        defined_namespace &= prim.specifier == Specifier::Def;
    }
    if disabled(index.nth(root)) {
        unsupported(index, root, "inactive prototype root", ctx)?;
        return Ok(None);
    }

    let mut leaves = Vec::new();
    let mut stack: Vec<(usize, DMat4)> = Vec::new();
    let mut row = root;
    while row < index.ends[root] {
        ctx.check_cancelled()?;
        let prim = index.nth(row);
        let end = index.ends[row];
        if row != root && disabled(prim) {
            if prim.type_name == "GeomSubset" {
                unsupported(index, row, "inactive prototype geometry subset", ctx)?;
                return Ok(None);
            }
            row = end;
            continue;
        }
        if row != root && matches!(prim.type_name.as_ref(), "Material" | "Shader" | "NodeGraph") {
            row = end;
            continue;
        }
        if !static_opinions(index, row, ctx)? {
            return Ok(None);
        }
        if row != root && !visible(prim)? {
            row = end;
            continue;
        }
        if prim.specifier != Specifier::Def {
            unsupported(index, row, "uncomposed prototype override", ctx)?;
            return Ok(None);
        }
        if prim.type_name == "GeomSubset"
            && index
                .parent(row)
                .is_some_and(|p| index.nth(p).type_name == "Mesh")
            && row != root
        {
            row = end;
            continue;
        }
        if !matches!(prim.type_name.as_ref(), "Mesh" | "Xform" | "Scope" | "") {
            unsupported(
                index,
                row,
                &format!("{} prototype prim", prim.type_name),
                ctx,
            )?;
            return Ok(None);
        }
        if prim.type_name == "Mesh" {
            for ancestor in ancestors(index, Some(row), start) {
                ctx.check_cancelled()?;
                for (i, property) in index.nth(ancestor).properties.iter().enumerate() {
                    xform::checkpoint(i, ctx)?;
                    if (property.name.starts_with("skel:")
                        || property.name.starts_with("primvars:skel:"))
                        && property.value.as_ref().is_some_and(has_items)
                    {
                        unsupported(index, row, "prototype skin or morph data", ctx)?;
                        return Ok(None);
                    }
                }
            }
        }
        while stack.last().is_some_and(|(end, _)| *end <= row) {
            stack.pop();
        }
        let mut matrix = stack.last().map_or(DMat4::IDENTITY, |&(_, matrix)| matrix);
        // Scope and untyped namespace prims are not UsdGeomXformable.
        if matches!(prim.type_name.as_ref(), "Mesh" | "Xform") {
            if !supported_xform(index, row, ctx)? {
                return Ok(None);
            }
            let transform = xform::read(prim, budget, ctx)?;
            if transform.reset && row != root {
                unsupported(
                    index,
                    row,
                    "reset transform stack below prototype root",
                    ctx,
                )?;
                return Ok(None);
            }
            for step in transform.steps {
                let columns = step.value.to_matrix().to_cols_array_2d();
                matrix *= DMat4::from_cols_array_2d(&columns.map(|column| column.map(f64::from)));
            }
        }
        if prim.type_name == "Mesh" {
            push(&mut leaves, (row, matrix), budget)?;
        }
        // A direct target can be evaluated below a pure over, but USD's default
        // child predicate excludes its undefined descendants.
        if !defined_namespace {
            break;
        }
        if end > row + 1 {
            push(&mut stack, (end, matrix), budget)?;
        }
        row += 1;
    }
    Ok(Some(leaves))
}

fn disabled(prim: &Prim<'_>) -> bool {
    prim.specifier == Specifier::Class || metadata_bool(&prim.fields, "active") == Some(false)
}

pub(super) fn prototype_paths<'a, 'data>(
    index: &Index<'a, 'data>,
    row: usize,
) -> Result<&'a [Value<'data>], ImportError> {
    let property = index
        .nth(row)
        .property("prototypes")
        .filter(|property| property.type_name == "rel");
    let paths = property
        .and_then(|p| p.value.as_ref())
        .and_then(path_items)
        .filter(|paths| !paths.is_empty());
    paths.ok_or_else(|| {
        invalid(format_args!(
            "{}: prototypes must be a relationship with prim targets",
            index.path(row)
        ))
    })
}

fn path_items<'a, 'data>(value: &'a Value<'data>) -> Option<&'a [Value<'data>]> {
    match value {
        Value::Array(items) => Some(items),
        Value::Path(_) => Some(std::slice::from_ref(value)),
        _ => None,
    }
}

pub(super) fn target(
    index: &Index<'_, '_>,
    owner: usize,
    mut path: &str,
    ctx: &ImportContext<'_>,
) -> Result<Option<usize>, ImportError> {
    ctx.check_cancelled()?;
    if path.starts_with('/') {
        return Ok(index.ordinal(path));
    }
    if path.is_empty() {
        return Ok(None);
    }
    let mut anchor = Some(owner);
    path = path.strip_prefix("./").unwrap_or(path);
    while let Some(rest) = path.strip_prefix("../").or((path == "..").then_some("")) {
        ctx.check_cancelled()?;
        let Some(row) = anchor else {
            return Ok(None);
        };
        anchor = index.parent(row);
        path = rest;
    }
    if matches!(path, "" | ".") {
        return Ok(anchor);
    }
    let prefix = anchor.map_or("", |row| index.path(row));
    let len = prefix
        .len()
        .checked_add(path.len())
        .and_then(|n| n.checked_add(1))
        .ok_or_else(|| invalid("point prototype path length overflows"))?;
    let _bytes = ctx.reserve_bytes("OpenUSD point prototype path", len as u64)?;
    let mut absolute = String::new();
    absolute
        .try_reserve_exact(len)
        .map_err(|_| ImportError::allocation("OpenUSD point prototype path", len))?;
    absolute.push_str(prefix);
    absolute.push('/');
    absolute.push_str(path);
    Ok(index.ordinal(&absolute))
}

#[derive(Clone, Copy)]
enum Visit {
    New,
    Active,
    Acyclic(usize),
    Cyclic,
}

#[derive(Clone, Copy)]
enum Dependency {
    Instancer(usize),
    Prototype(usize),
}

enum Edges<'a, 'data> {
    Targets(usize, slice::Iter<'a, Value<'data>>),
    Instancers(Range<usize>),
}

impl Edges<'_, '_> {
    fn next(
        &mut self,
        index: &Index<'_, '_>,
        scope: &Range<usize>,
        ctx: &ImportContext<'_>,
    ) -> Result<Option<Dependency>, ImportError> {
        match self {
            Self::Targets(owner, paths) => {
                for path in paths {
                    ctx.check_cancelled()?;
                    if let Value::Path(path) = path
                        && let Some(root) = target(index, *owner, path, ctx)?
                        && scope.contains(&root)
                    {
                        return Ok(Some(Dependency::Prototype(root)));
                    }
                }
                Ok(None)
            }
            Self::Instancers(slots) => Ok(slots.next().map(Dependency::Instancer)),
        }
    }
}

struct Frame<'a, 'data> {
    dependency: Dependency,
    edges: Edges<'a, 'data>,
    descendant_depth: usize,
}

pub(super) struct Cycles<'a, 'data> {
    scope: Range<usize>,
    rows: Vec<usize>,
    state: Vec<Visit>,
    roots: Vec<Visit>,
    stack: Vec<Frame<'a, 'data>>,
}

impl<'a, 'data> Cycles<'a, 'data> {
    pub(super) fn new(
        index: &Index<'_, '_>,
        scope: Range<usize>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut rows = Vec::new();
        let mut row = scope.start;
        while row < scope.end {
            ctx.check_cancelled()?;
            let prim = index.nth(row);
            if disabled(prim) {
                row = index.ends[row];
                continue;
            }
            if prim.specifier == Specifier::Def && prim.type_name == "PointInstancer" {
                push(&mut rows, row, budget)?;
            }
            row += 1;
        }
        let mut state = budget.array(rows.len(), "OpenUSD prototype cycle state")?;
        state.resize(rows.len(), Visit::New);
        let mut roots = budget.array(scope.len(), "OpenUSD prototype root cycle state")?;
        roots.resize(scope.len(), Visit::New);
        Ok(Self {
            scope,
            rows,
            state,
            roots,
            stack: Vec::new(),
        })
    }

    pub(super) fn contains(
        &mut self,
        index: &Index<'a, 'data>,
        row: usize,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<bool, ImportError> {
        let slot = self
            .rows
            .binary_search(&row)
            .map_err(|_| invalid("unknown point instancer"))?;
        match self.state[slot] {
            Visit::Acyclic(_) => return Ok(false),
            Visit::Cyclic | Visit::Active => return Ok(true),
            Visit::New => {}
        }

        let max_depth = ctx.limits().max_depth;
        let check_depth =
            |depth| ImportLimits::check_count("OpenUSD prototype nesting depth", depth, max_depth);
        check_depth(1)?;
        self.enter(index, Dependency::Instancer(slot), budget)?;
        while let Some(frame) = self.stack.last_mut() {
            ctx.check_cancelled()?;
            let Some(edge) = frame.edges.next(index, &self.scope, ctx)? else {
                // Prototype frames represent namespace edges and do not add depth.
                let depth = frame.descendant_depth
                    + usize::from(matches!(frame.dependency, Dependency::Instancer(_)));
                let dependency = frame.dependency;
                self.stack.pop();
                *self.visit(dependency) = Visit::Acyclic(depth);
                self.include_depth(depth);
                continue;
            };
            // Frames alternate between an instancer and a prototype subtree.
            let depth = self.stack.len().div_ceil(2);
            match *self.visit(edge) {
                Visit::New => {
                    if matches!(edge, Dependency::Instancer(_)) {
                        check_depth(depth + 1)?;
                    }
                    self.enter(index, edge, budget)?;
                }
                Visit::Acyclic(remaining) => {
                    // A cached tail still counts toward the configured depth.
                    check_depth(depth + remaining)?;
                    self.include_depth(remaining);
                }
                Visit::Active | Visit::Cyclic => {
                    while let Some(frame) = self.stack.pop() {
                        ctx.check_cancelled()?;
                        *self.visit(frame.dependency) = Visit::Cyclic;
                    }
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn visit(&mut self, dependency: Dependency) -> &mut Visit {
        match dependency {
            Dependency::Instancer(slot) => &mut self.state[slot],
            Dependency::Prototype(row) => &mut self.roots[row - self.scope.start],
        }
    }

    fn include_depth(&mut self, depth: usize) {
        if let Some(parent) = self.stack.last_mut() {
            parent.descendant_depth = parent.descendant_depth.max(depth);
        }
    }

    fn enter(
        &mut self,
        index: &Index<'a, 'data>,
        dependency: Dependency,
        budget: &DecodeBudget,
    ) -> Result<(), ImportError> {
        let edges = match dependency {
            Dependency::Instancer(slot) => {
                let owner = self.rows[slot];
                let targets = index.nth(owner).value("prototypes").and_then(path_items);
                Edges::Targets(owner, targets.unwrap_or_default().iter())
            }
            Dependency::Prototype(root) => {
                // Cache this dependency range across all relationships targeting it.
                let start = self.rows.partition_point(|&row| row < root);
                let end = self.rows.partition_point(|&row| row < index.ends[root]);
                Edges::Instancers(start..end)
            }
        };
        *self.visit(dependency) = Visit::Active;
        push(
            &mut self.stack,
            Frame {
                dependency,
                edges,
                descendant_depth: 0,
            },
            budget,
        )
    }
}
