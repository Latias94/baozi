use std::{
    collections::{HashSet, VecDeque},
    path::{Component, Path},
};

use baozi::{AssetPath, DependencyKind, ImportLimits, ImportOptions, Importer, MemoryAssetIo};
use bevy::asset::{AssetPath as BevyPath, LoadContext, ReadAssetBytesError, io::AssetReaderError};

use crate::BaoziLoadError;

pub(crate) fn primary_path(context: &LoadContext<'_>) -> Result<AssetPath, BaoziLoadError> {
    let path = context.path().path();
    path.to_str()
        .and_then(|name| AssetPath::new(name).ok())
        .filter(relative)
        .ok_or_else(|| BaoziLoadError::Path(path.display().to_string()))
}

pub(crate) async fn preload(
    importer: &Importer,
    options: &ImportOptions,
    primary: &AssetPath,
    bytes: Vec<u8>,
    context: &mut LoadContext<'_>,
) -> Result<MemoryAssetIo, BaoziLoadError> {
    let mut total = bytes.len() as u64;
    let limits = options.limits();
    let source = context.path().source().clone_owned();
    let mut io = MemoryAssetIo::new();
    io.insert(primary.clone(), bytes);
    let mut attempted = HashSet::from([primary.clone()]);
    let mut models = HashSet::from([primary.clone()]);
    let mut pending = VecDeque::from([primary.clone()]);
    while let Some(model) = pending.pop_front() {
        let dependencies = importer.list_dependencies_asset_with(&io, &model, options)?;
        let mut added_library = false;
        for dependency in dependencies {
            let Some(path) = dependency.resolved.filter(relative) else {
                continue;
            };
            if !attempted.contains(&path) {
                ImportLimits::check_count("model sources", attempted.len() + 1, limits.max_files)?;
                attempted.insert(path.clone());
                let bevy_path =
                    BevyPath::from_path(Path::new(path.as_str())).with_source(source.clone());
                match context.read_asset_bytes(bevy_path).await {
                    Ok(bytes) => {
                        ImportLimits::check_bytes(
                            "model dependency bytes",
                            bytes.len() as u64,
                            limits.max_file_bytes,
                        )?;
                        total = total.saturating_add(bytes.len() as u64);
                        ImportLimits::check_bytes(
                            "model source bytes",
                            total,
                            limits.max_total_bytes,
                        )?;
                        io.insert(path.clone(), bytes);
                        added_library |= dependency.kind == DependencyKind::MaterialLibrary;
                    }
                    Err(ReadAssetBytesError::AssetReaderError(AssetReaderError::NotFound(_))) => {}
                    Err(source) => {
                        return Err(BaoziLoadError::Dependency {
                            path: path.to_string(),
                            source: Box::new(source),
                        });
                    }
                }
            }
            if dependency.kind == DependencyKind::ModelPart
                && io.get(&path).is_some()
                && models.insert(path.clone())
            {
                pending.push_back(path);
            }
        }
        if added_library {
            pending.push_front(model);
        }
    }
    Ok(io)
}

fn relative(path: &AssetPath) -> bool {
    let name = path.as_str();
    !path.is_uri()
        && !name.as_bytes().get(1).is_some_and(|byte| *byte == b':')
        && Path::new(name)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}
