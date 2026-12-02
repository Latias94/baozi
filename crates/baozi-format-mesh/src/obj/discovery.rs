use std::collections::HashSet;

use baozi_import::util::alloc::{try_reserve, try_reserve_set};
use baozi_import::{AssetDependency, DependencyKind, ImportContext, ImportError};

use super::{mtl, read_source, scan};

pub(super) fn list(ctx: &mut ImportContext<'_>) -> Result<Vec<AssetDependency>, ImportError> {
    let bytes = ctx.read_primary()?;
    let origin = ctx.source_path().clone();
    let source = read_source(&bytes, &origin, ctx)?;
    let (text, recovered) = (&source.text, source.recovered);
    let mut dependencies = Vec::new();
    let mut scanned = HashSet::new();
    scan::scan_statements(text, !recovered, &origin, ctx, |record, at, ctx| {
        let (keyword, args) = scan::statement(record);
        if keyword != "mtllib" {
            return Ok(());
        }
        mtl::visit_libraries(args, at, ctx, true, |reference, library, ctx| {
            let library = match library {
                Ok(library) => Some(library),
                Err(error) if mtl::library_unavailable(&error) => None,
                Err(error) => return Err(error.with_location(at.source())),
            };
            let resolved = library
                .as_ref()
                .map(|(path, _)| path.clone())
                .or_else(|| ctx.resolve_reference(at.origin, reference).ok());
            ctx.check_cancelled()?;
            try_reserve(&mut dependencies, 1, "OBJ dependencies")?;
            dependencies.push(AssetDependency::new(
                reference,
                resolved,
                DependencyKind::MaterialLibrary,
                true,
            ));

            if let Some((path, bytes)) = library
                && !scanned.contains(&path)
            {
                mtl::visit_texture_paths(&bytes, &path, ctx, |reference, ctx| {
                    let resolved = ctx.resolve_reference(&path, &reference).ok();
                    ctx.check_cancelled()?;
                    try_reserve(&mut dependencies, 1, "OBJ dependencies")?;
                    dependencies.push(AssetDependency::new(
                        reference,
                        resolved,
                        DependencyKind::Image,
                        true,
                    ));
                    Ok(())
                })?;
                try_reserve_set(&mut scanned, 1, "OBJ dependency libraries")?;
                scanned.insert(path);
            }
            Ok(())
        })
    })?;
    Ok(dependencies)
}
