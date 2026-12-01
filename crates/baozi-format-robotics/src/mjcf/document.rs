use std::{borrow::Cow, mem, sync::Arc};

use baozi_import::{AssetPath, ImportContext, ImportError, ImportLimits};

use crate::{
    orientation, push,
    xml::{self, Element},
};

use super::{at, location};

pub(super) fn read(ctx: &mut ImportContext<'_>) -> Result<Element, ImportError> {
    let bytes = ctx.read_primary()?;
    let mut model = xml::read(&bytes, ctx.source_path(), ctx)?;
    if model.name != "mujoco" {
        return Err(at(&model, "expected an MJCF <mujoco> root"));
    }
    let limits = *ctx.limits();
    let mut active = Vec::new();
    push(&mut active, Arc::clone(&model.source), ctx)?;
    expand(
        mem::take(&mut model.children),
        &mut model.children,
        &mut active,
        2,
        &limits,
        ctx,
    )?;
    Ok(model)
}

fn expand(
    children: Vec<Element>,
    output: &mut Vec<Element>,
    active: &mut Vec<Arc<AssetPath>>,
    depth: usize,
    limits: &ImportLimits,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    for mut element in children {
        ctx.check_cancelled()?;
        if element.name == "include" {
            ImportLimits::check_count(
                "MJCF include depth",
                active.len(),
                limits.max_depth.min(32),
            )?;
            let file = element
                .attr("file")
                .filter(|file| !file.is_empty())
                .ok_or_else(|| at(&element, "MJCF include requires a file"))?;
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
            expand(included.children, output, active, depth, limits, ctx)?;
            active.pop();
        } else {
            // Includes can assemble a deeper tree than any of its constituent XML files.
            ImportLimits::check_count("XML depth", depth, limits.max_depth.min(256))?;
            expand(
                mem::take(&mut element.children),
                &mut element.children,
                active,
                depth + 1,
                limits,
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
            meshdir: "",
            texturedir: "",
            strippath: false,
        };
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
            compiler.meshdir = element.attr("meshdir").unwrap_or(compiler.meshdir);
            compiler.texturedir = element.attr("texturedir").unwrap_or(compiler.texturedir);
        }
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

pub(super) fn basename(file: &str) -> &str {
    file.rsplit(['/', '\\']).next().unwrap_or(file)
}

fn independent(file: &str) -> bool {
    file.starts_with(['/', '\\'])
        || matches!(file.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
        || (file.contains(':') && AssetPath::new(file).is_ok_and(|path| path.is_uri()))
}
