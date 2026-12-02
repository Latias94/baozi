//! Resolve Wavefront MTL libraries relative to the OBJ and texture paths relative
//! to the defining MTL. Material IDs follow first geometry use, not library order.
//! Texture discovery and material projection share the map-option parser.

mod maps;
mod parse;

use baozi_core::SharedBytes;
use std::{cmp::Reverse, collections::HashMap, hash::Hash, sync::Arc};

use baozi_core::{LegacyMaterial, Material, MaterialId, Scene, ShadingModel};
use baozi_import::util::alloc::try_reserve;
use baozi_import::util::number::parse_f32;
use baozi_import::{
    AssetPath, Diagnostic, ImportContext, ImportError, ImportErrorKind, ImportLimits, ImportMode,
    IoError, PathError, SourceLocation,
};

use self::{
    maps::{Map, TextureCache, map_target},
    parse::{Definition, scan_mtl},
};
use super::{
    GEOMETRY_CHUNK, MAX_NAME_BYTES, ObjMaterialOptions, check_table, copy_string, not_found,
    path_operand, scan::Location, set_name,
};

#[derive(Default)]
pub(super) struct Materials<'a> {
    libraries: HashMap<AssetPath, Option<PendingLibrary>>,
    library_order: usize,
    missing_library: bool,
    definitions: Definitions,
    used: HashMap<String, MaterialId>,
    order: Vec<(String, Location<'a>)>,
    pending: Option<Location<'a>>,
    name: String,
    active: Option<MaterialId>,
}

struct PendingLibrary {
    order: usize,
    bytes: SharedBytes,
}

impl<'a> Materials<'a> {
    pub(super) fn read_libraries(
        &mut self,
        args: &str,
        at: Location<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        visit_libraries(args, at, ctx, false, |reference, acquired, ctx| {
            self.accept_library(reference, acquired, at, ctx)
        })
    }

    fn accept_library(
        &mut self,
        reference: &str,
        acquired: Result<(AssetPath, SharedBytes), ImportError>,
        at: Location<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        ctx.check_cancelled()?;
        match acquired {
            Ok((origin, bytes)) => {
                let seen = self.libraries.contains_key(&origin);
                if !seen {
                    reserve_map(&mut self.libraries, "OBJ material libraries")?;
                }
                if ObjMaterialOptions::get(ctx).last_definition_wins {
                    self.library_order += 1;
                    self.libraries.insert(
                        origin,
                        Some(PendingLibrary {
                            order: self.library_order,
                            bytes,
                        }),
                    );
                } else if !seen {
                    read_mtl(&bytes, &origin, ctx, &mut self.definitions)?;
                    self.libraries.insert(origin, None);
                }
            }
            Err(error)
                if accepts_missing(ctx, &error)
                    || (ctx.mode() == ImportMode::Lenient
                        && matches!(error.io_error(), Some(IoError::NoBackend))) =>
            {
                self.missing_library = true;
                at.warn(
                    ctx,
                    "obj.mtl_unavailable",
                    format!("could not read OBJ material library '{reference}': {error}"),
                );
            }
            Err(error) => return Err(error.with_location(at.source())),
        }
        Ok(())
    }

    pub(super) fn select(&mut self, name: &str, at: Location<'a>) -> Result<(), ImportError> {
        if self.name != name {
            set_name(&mut self.name, name)?;
            self.active = None;
            self.pending = (!name.is_empty()).then_some(at);
        }
        Ok(())
    }

    pub(super) fn bind(&mut self) -> Result<Option<MaterialId>, ImportError> {
        let Some(location) = self.pending.take() else {
            return Ok(self.active);
        };
        let id = if let Some(&id) = self.used.get(&self.name) {
            id
        } else {
            check_table("OBJ materials", self.order.len(), u32::MAX as usize)?;
            self.used
                .try_reserve(1)
                .map_err(|_| ImportErrorKind::Allocation {
                    resource: "OBJ material bindings",
                    additional: 1,
                })?;
            try_reserve(&mut self.order, 1, "OBJ referenced materials")?;
            let id = MaterialId::new(self.order.len() as u32);
            self.used.insert(copy_string(&self.name)?, id);
            self.order.push((copy_string(&self.name)?, location));
            id
        };
        self.active = Some(id);
        Ok(self.active)
    }

    pub(super) fn finish(
        mut self,
        scene: &mut Scene,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let options = ObjMaterialOptions::get(ctx);
        let allow_undefined_materials = self.missing_library || options.allow_undefined_materials;
        if options.last_definition_wins {
            let mut pending = Vec::new();
            try_reserve(&mut pending, self.libraries.len(), "OBJ library order")?;
            pending.extend(
                self.libraries
                    .into_iter()
                    .filter_map(|(origin, library)| library.map(|library| (origin, library))),
            );
            // The merge keeps the first definition it sees.
            pending.sort_unstable_by_key(|(_, library)| Reverse(library.order));
            for (origin, library) in pending {
                read_mtl(&library.bytes, &origin, ctx, &mut self.definitions)?;
            }
        }
        let mut textures = TextureCache::new(ctx);
        try_reserve(&mut scene.materials, self.order.len(), "OBJ materials")?;
        for (index, (name, location)) in self.order.into_iter().enumerate() {
            if index.is_multiple_of(GEOMETRY_CHUNK) {
                ctx.check_cancelled()?;
            }
            let material = if let Some((origin, definition)) = self.definitions.remove(&name) {
                definition.finish(name, &origin, ctx, scene, &mut textures)?
            } else {
                let message = format!("undefined OBJ material '{name}'");
                if ctx.mode() == ImportMode::Strict && !allow_undefined_materials {
                    return Err(location.error(message));
                }
                location.warn(ctx, "obj.material_missing", message);
                let mut material = Material::default();
                material.name = Some(name);
                material.shading_model = ShadingModel::LegacyPhong;
                material.legacy = Some(LegacyMaterial::default());
                material
            };
            scene.materials.push(material);
        }
        Ok(())
    }
}

type Library = Result<(AssetPath, SharedBytes), ImportError>;

pub(super) fn visit_libraries(
    args: &str,
    at: Location<'_>,
    ctx: &mut ImportContext<'_>,
    discovery: bool,
    mut visit: impl FnMut(&str, Library, &mut ImportContext<'_>) -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    if args.is_empty() {
        return Ok(());
    }
    let read = |reference: &str, ctx: &mut ImportContext<'_>| {
        ImportLimits::check_count("OBJ library path bytes", reference.len(), MAX_NAME_BYTES)?;
        ctx.read_relative(at.origin, reference)
    };
    if ObjMaterialOptions::get(ctx).tokenize_mtllib {
        let mut remaining = args;
        while !remaining.is_empty() {
            let (reference, rest) = library_token(remaining)
                .ok_or_else(|| at.error("invalid quoted OBJ material library path"))?;
            let acquired = read(reference, ctx);
            visit(reference, acquired, ctx)?;
            remaining = rest;
        }
        return Ok(());
    }
    let reference =
        path_operand(args).ok_or_else(|| at.error("invalid quoted OBJ material library path"))?;
    let acquired = read(reference, ctx);
    if !args.starts_with('"')
        && acquired.as_ref().is_err_and(|error| match error.kind() {
            ImportErrorKind::Reference {
                source: IoError::Path(PathError::InvalidUri),
                ..
            } => at.origin.is_uri(),
            _ if discovery => library_unavailable(error),
            _ => not_found(error),
        })
        && reference.split_ascii_whitespace().nth(1).is_some()
    {
        for reference in reference.split_ascii_whitespace() {
            let acquired = read(reference, ctx);
            visit(reference, acquired, ctx)?;
        }
        Ok(())
    } else {
        visit(reference, acquired, ctx)
    }
}

fn library_token(args: &str) -> Option<(&str, &str)> {
    if let Some(quoted) = args.strip_prefix('"') {
        let (path, rest) = quoted.split_once('"')?;
        let trimmed = rest.trim_ascii_start();
        (!path.is_empty() && (rest.is_empty() || trimmed.len() < rest.len()))
            .then_some((path, trimmed))
    } else {
        let (path, rest) = word(args);
        (!path.contains('"')).then_some((path, rest))
    }
}

pub(super) fn library_unavailable(error: &ImportError) -> bool {
    matches!(error.io_error(), Some(IoError::NoBackend)) || not_found(error)
}

fn accepts_missing(ctx: &ImportContext<'_>, error: &ImportError) -> bool {
    not_found(error)
        && (ctx.mode() == ImportMode::Lenient
            || ObjMaterialOptions::get(ctx).allow_missing_companions)
}

type Definitions = HashMap<String, (Arc<AssetPath>, Definition)>;

fn read_mtl(
    bytes: &[u8],
    origin: &AssetPath,
    ctx: &mut ImportContext<'_>,
    definitions: &mut Definitions,
) -> Result<(), ImportError> {
    let last_definition_wins = ObjMaterialOptions::get(ctx).last_definition_wins;
    let mut parsed = HashMap::new();
    let mut current: Option<(String, Definition)> = None;
    scan_mtl(bytes, origin, ctx, |source, keyword, value, ctx| {
        if keyword != "newmtl" {
            if let Some((_, definition)) = &mut current {
                definition.read(keyword, value, source, ctx)?;
            } else {
                source.issue(ctx, "obj.mtl_missing_name", "MTL property precedes newmtl")?;
            }
            return Ok(());
        }
        if let Some((name, definition)) = current.take() {
            parsed.insert(name, definition);
        }
        if value.is_empty() || value.contains('\0') {
            return source.issue(ctx, "obj.mtl_bad_name", "invalid MTL material name");
        }
        if parsed.contains_key(value) {
            if !last_definition_wins {
                source.issue(
                    ctx,
                    "obj.mtl_duplicate_material",
                    format!("redefined MTL material {value:?}"),
                )?;
            }
        } else {
            reserve_map(&mut parsed, "MTL definitions")?;
        }
        current = Some((value.to_owned(), Definition::default()));
        Ok(())
    })?;
    if let Some((name, definition)) = current {
        parsed.insert(name, definition);
    }

    let origin = Arc::new(origin.clone());
    for (name, definition) in parsed {
        ctx.check_cancelled()?;
        if !definitions.contains_key(&name) {
            reserve_map(definitions, "OBJ material definitions")?;
            definitions.insert(name, (Arc::clone(&origin), definition));
        }
    }
    Ok(())
}

pub(super) fn visit_texture_paths(
    bytes: &[u8],
    origin: &AssetPath,
    ctx: &mut ImportContext<'_>,
    mut visit: impl FnMut(String, &mut ImportContext<'_>) -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    scan_mtl(bytes, origin, ctx, |source, keyword, value, ctx| {
        if let Some(target) = map_target(keyword)
            && let Some(map) = Map::parse(target, value, source, ctx)?
        {
            visit(map.path, ctx)?;
        }
        Ok(())
    })
}

#[derive(Clone, Copy)]
struct Statement<'a> {
    origin: &'a AssetPath,
    line: usize,
}

impl Statement<'_> {
    fn issue(
        self,
        ctx: &mut ImportContext<'_>,
        code: &'static str,
        message: impl Into<String>,
    ) -> Result<(), ImportError> {
        if ctx.mode() == ImportMode::Strict {
            Err(ImportError::invalid_at(
                message,
                source_location(self.origin, Some(self.line)),
            ))
        } else {
            self.warn(ctx, code, message);
            Ok(())
        }
    }

    fn warn(self, ctx: &mut ImportContext<'_>, code: &'static str, message: impl Into<String>) {
        ctx.warn(
            Diagnostic::warning(code, message).at(source_location(self.origin, Some(self.line))),
        );
    }

    fn bad_map(
        self,
        ctx: &mut ImportContext<'_>,
        message: &'static str,
    ) -> Result<Option<Map>, ImportError> {
        self.issue(ctx, "obj.mtl_bad_map", message).map(|()| None)
    }
}

fn source_location(origin: &AssetPath, line: Option<usize>) -> SourceLocation {
    SourceLocation::default()
        .with_path(Some(origin.clone()))
        .with_line(line)
}

fn word(text: &str) -> (&str, &str) {
    text.split_once(|ch: char| ch.is_ascii_whitespace())
        .map_or((text, ""), |(word, rest)| (word, rest.trim_ascii_start()))
}

fn finite(value: &str) -> Option<f32> {
    parse_f32(value).ok().filter(|value| value.is_finite())
}

fn reserve_map<K: Eq + Hash, V>(
    values: &mut HashMap<K, V>,
    resource: &'static str,
) -> Result<(), ImportError> {
    values.try_reserve(1).map_err(|_| allocation(resource, 1))
}

fn allocation(resource: &'static str, additional: usize) -> ImportError {
    ImportErrorKind::Allocation {
        resource,
        additional,
    }
    .into()
}
