use std::{borrow::Cow, mem, sync::Arc};

use baozi_import::{AssetPath, ImportContext, ImportError, ImportLimits};

use crate::{
    orientation, push,
    xml::{self, Element},
};

use super::{at, location};

pub(super) struct IncludeRef {
    pub(super) origin: Arc<AssetPath>,
    pub(super) reference: String,
}

struct ExpandState<'a> {
    limits: &'a ImportLimits,
    expansions: usize,
    elements: usize,
    includes: Option<&'a mut Vec<IncludeRef>>,
}

impl ExpandState<'_> {
    fn charge_expansion(&mut self) -> Result<(), ImportError> {
        self.expansions = self.expansions.saturating_add(1);
        let max_expansions = self.limits.max_files.saturating_mul(4).clamp(64, 1_024);
        ImportLimits::check_count("MJCF include expansions", self.expansions, max_expansions)
    }

    fn charge_element(&mut self) -> Result<(), ImportError> {
        self.elements = self.elements.saturating_add(1);
        let max_elements = self.limits.max_nodes.saturating_mul(16).clamp(256, 512_000);
        ImportLimits::check_count("MJCF XML elements", self.elements, max_elements)
    }
}

pub(super) fn read(ctx: &mut ImportContext<'_>) -> Result<Element, ImportError> {
    read_with_includes(ctx, None)
}

pub(super) fn read_with_includes(
    ctx: &mut ImportContext<'_>,
    includes: Option<&mut Vec<IncludeRef>>,
) -> Result<Element, ImportError> {
    let bytes = ctx.read_primary()?;
    let mut model = xml::read(&bytes, ctx.source_path(), ctx)?;
    if model.name != "mujoco" {
        return Err(at(&model, "expected an MJCF <mujoco> root"));
    }
    let limits = *ctx.limits();
    let mut active = Vec::new();
    push(&mut active, Arc::clone(&model.source), ctx)?;
    let mut state = ExpandState {
        limits: &limits,
        expansions: 0,
        elements: 1,
        includes,
    };
    expand(
        mem::take(&mut model.children),
        &mut model.children,
        &mut active,
        2,
        &mut state,
        ctx,
    )?;
    Ok(model)
}

fn expand(
    children: Vec<Element>,
    output: &mut Vec<Element>,
    active: &mut Vec<Arc<AssetPath>>,
    depth: usize,
    state: &mut ExpandState<'_>,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    for mut element in children {
        ctx.check_cancelled()?;
        if element.name == "include" {
            state.charge_expansion()?;
            ImportLimits::check_count(
                "MJCF include depth",
                active.len(),
                state.limits.max_depth.min(32),
            )?;
            let file = element
                .attr("file")
                .filter(|file| !file.is_empty())
                .ok_or_else(|| at(&element, "MJCF include requires a file"))?;
            if let Some(includes) = state.includes.as_deref_mut() {
                push(
                    includes,
                    IncludeRef {
                        origin: Arc::clone(&element.source),
                        reference: crate::copy_text(file, ctx)?,
                    },
                    ctx,
                )?;
            }
            let resolved = ctx.resolve_reference(&element.source, file)?;
            check_cycle(&element, &resolved, active)?;
            let (path, bytes) = ctx.read_relative(&element.source, file)?;
            check_cycle(&element, &path, active)?;
            let included = xml::read(&bytes, &path, ctx)
                .map_err(|error| error.with_asset_path(path.clone()))?;
            if included.name != "mujocoinclude" || included.children.is_empty() {
                return Err(at(&included, "expected a nonempty <mujocoinclude> root"));
            }
            push(active, included.source, ctx)?;
            expand(included.children, output, active, depth, state, ctx)?;
            active.pop();
        } else {
            state.charge_element()?;
            // Includes can assemble a deeper tree than any of its constituent XML files.
            ImportLimits::check_count("XML depth", depth, state.limits.max_depth.min(256))?;
            expand(
                mem::take(&mut element.children),
                &mut element.children,
                active,
                depth + 1,
                state,
                ctx,
            )?;
            push(output, element, ctx)?;
        }
    }
    Ok(())
}

fn check_cycle(
    element: &Element,
    path: &AssetPath,
    active: &[Arc<AssetPath>],
) -> Result<(), ImportError> {
    if active.iter().any(|origin| origin.as_ref() == path) {
        return Err(at(
            element,
            format_args!("MJCF include cycle through {path}"),
        ));
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) struct Compiler<'a> {
    pub(super) degrees: bool,
    pub(super) eulerseq: &'a str,
    pub(super) autolimits: bool,
    pub(super) inertia_groups: [i32; 2],
    pub(super) meshdir: &'a str,
    pub(super) texturedir: &'a str,
    strippath: bool,
}

impl<'a> Compiler<'a> {
    pub(super) fn read(model: &'a Element, ctx: &ImportContext<'_>) -> Result<Self, ImportError> {
        let mut compiler = Self {
            degrees: true,
            eulerseq: "xyz",
            autolimits: true,
            inertia_groups: [0, 5],
            meshdir: "",
            texturedir: "",
            strippath: false,
        };
        let mut assetdir: Option<&'a str> = None;
        let mut meshdir: Option<&'a str> = None;
        let mut texturedir: Option<&'a str> = None;
        for element in model.named("compiler") {
            ctx.check_cancelled()?;
            if let Some(angle) = element.attr("angle") {
                compiler.degrees = match angle {
                    "degree" => true,
                    "radian" => false,
                    _ => return Err(at(element, "MJCF compiler angle must be degree or radian")),
                };
            }
            if let Some(sequence) = element.attr("eulerseq") {
                orientation::euler([0.0; 3], sequence, compiler.degrees)
                    .map_err(|error| error.with_location(location(element)))?;
                compiler.eulerseq = sequence;
            }
            if let Some(value) = element.attr("strippath") {
                compiler.strippath =
                    boolean(value).map_err(|error| error.with_location(location(element)))?;
            }
            if let Some(value) = element.attr("autolimits") {
                compiler.autolimits =
                    boolean(value).map_err(|error| error.with_location(location(element)))?;
            }
            if let Some(value) = element.attr("inertiagrouprange") {
                compiler.inertia_groups = inertia_groups(value)
                    .map_err(|error| error.with_location(location(element)))?;
            }
            if let Some(dir) = element.attr("assetdir") {
                assetdir = Some(dir);
            }
            if let Some(dir) = element.attr("meshdir") {
                meshdir = Some(dir);
            }
            if let Some(dir) = element.attr("texturedir") {
                texturedir = Some(dir);
            }
        }
        compiler.meshdir = meshdir.or(assetdir).unwrap_or("");
        compiler.texturedir = texturedir.or(assetdir).unwrap_or("");
        Ok(compiler)
    }

    pub(super) fn reference(
        self,
        directory: &str,
        file: &'a str,
        ctx: &ImportContext<'_>,
    ) -> Result<Cow<'a, str>, ImportError> {
        let file = if self.strippath { basename(file) } else { file };
        if file.is_empty() {
            return Err(crate::invalid("MJCF asset file is empty"));
        }
        if directory.is_empty() || independent(file) {
            return Ok(Cow::Borrowed(file));
        }
        let separator = if directory.ends_with(['/', '\\']) {
            ""
        } else {
            "/"
        };
        let length = directory.len() + separator.len() + file.len();
        let reservation = ctx.reserve_bytes("MJCF asset reference", length as u64)?;
        let mut joined = String::new();
        joined
            .try_reserve_exact(length)
            .map_err(|_| ImportError::allocation("MJCF asset reference", length))?;
        joined.push_str(directory);
        joined.push_str(separator);
        joined.push_str(file);
        reservation.commit();
        Ok(Cow::Owned(joined))
    }
}

pub(super) fn boolean(value: &str) -> Result<bool, ImportError> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(crate::invalid("expected an MJCF boolean (true or false)")),
    }
}

pub(super) fn integer(value: &str) -> Result<i32, ImportError> {
    value
        .trim()
        .parse()
        .map_err(|_| crate::invalid("expected an MJCF integer"))
}

fn inertia_groups(value: &str) -> Result<[i32; 2], ImportError> {
    let mut parts = value.split_ascii_whitespace();
    if let (Some(lower), Some(upper), None) = (parts.next(), parts.next(), parts.next()) {
        let bounds = [integer(lower)?, integer(upper)?];
        if bounds[0] <= bounds[1] {
            return Ok(bounds);
        }
    }
    Err(crate::invalid(
        "MJCF inertiagrouprange requires two ordered integers",
    ))
}

pub(super) fn basename(file: &str) -> &str {
    file.rsplit(['/', '\\']).next().unwrap_or(file)
}

fn independent(file: &str) -> bool {
    file.starts_with(['/', '\\'])
        || matches!(file.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
        || (file.contains(':') && AssetPath::new(file).is_ok_and(|path| path.is_uri()))
}
