use std::collections::HashSet;

use baozi_import::{
    AssetDependency, DependencyKind, ImportContext, ImportError, try_reserve, try_reserve_set,
};

use super::{geometry, mtl, read_source};

pub(super) fn list(ctx: &mut ImportContext<'_>) -> Result<Vec<AssetDependency>, ImportError> {
    let bytes = ctx.read_primary()?;
    let origin = ctx.source_path().clone();
    let (text, recovered) = read_source(&bytes, &origin, ctx)?;
    let mut dependencies = Vec::new();
    let mut scanned = HashSet::new();
    geometry::scan_statements(&text, !recovered, &origin, ctx, |record, at, ctx| {
        let (keyword, args) = geometry::statement(record);
        if keyword != "mtllib" {
            return Ok(());
        }
        geometry::visit_libraries(args, at, ctx, true, |reference, library, ctx| {
            let library = match library {
                Ok(library) => Some(library),
                Err(error) if geometry::library_unavailable(&error) => None,
                Err(error) => return Err(error.with_location(at.source())),
            };
            let resolved = library
                .as_ref()
                .map(|(path, _)| path.clone())
                .or_else(|| ctx.resolve_reference(at.origin, reference).ok());
            ctx.check_cancelled()?;
            try_reserve(&mut dependencies, 1, "OBJ dependencies")?;
            dependencies.push(AssetDependency {
                reference: reference.to_owned(),
                resolved,
                kind: DependencyKind::MaterialLibrary,
                required: true,
            });

            if let Some((path, bytes)) = library
                && !scanned.contains(&path)
            {
                mtl::visit_texture_paths(&bytes, &path, ctx, |reference, ctx| {
                    let resolved = ctx.resolve_reference(&path, &reference).ok();
                    ctx.check_cancelled()?;
                    try_reserve(&mut dependencies, 1, "OBJ dependencies")?;
                    dependencies.push(AssetDependency {
                        reference,
                        resolved,
                        kind: DependencyKind::Image,
                        required: true,
                    });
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
