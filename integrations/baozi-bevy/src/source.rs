use std::{
    collections::{HashSet, VecDeque},
    io::Error,
    mem::size_of,
    path::{Component, Path},
    sync::{Arc, Weak},
};

use baozi::{
    AssetPath, DependencyKind, ImageLoadPolicy, ImportLimits, ImportOptions, Importer,
    MemoryAssetIo,
};
use bevy::{
    asset::{
        AssetLoader, AssetPath as BevyPath, AssetServerMode, AsyncReadExt, LoadContext,
        ReadAssetBytesError,
        io::{AssetReaderError, Reader},
    },
    prelude::{App, Asset, AssetServer, Resource, TypePath},
};

use crate::BaoziLoadError;

#[derive(Resource)]
struct SidecarAssetServer(Arc<AssetServer>);

pub(crate) fn register_sidecar_loader(app: &mut App) -> Weak<AssetServer> {
    let server = app.world().resource::<AssetServer>().clone();
    let binding = app.world_mut().get_resource_or_insert_with(|| {
        server.register_loader(SidecarLoader);
        // The app owns this clone so the main asset loader can borrow it without a reference cycle.
        SidecarAssetServer(Arc::new(server))
    });
    Arc::downgrade(&binding.0)
}

#[derive(Asset, TypePath)]
struct SidecarBytes(Vec<u8>);

#[derive(TypePath)]
struct SidecarLoader;

impl AssetLoader for SidecarLoader {
    type Asset = SidecarBytes;
    type Settings = u64;
    type Error = Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        maximum: &u64,
        _: &mut LoadContext<'_>,
    ) -> Result<SidecarBytes, Error> {
        read_bounded(reader, *maximum).await.map(SidecarBytes)
    }
}

pub(crate) async fn read_bounded(reader: &mut dyn Reader, maximum: u64) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    reader
        .take(maximum.saturating_add(1))
        .read_to_end(&mut bytes)
        .await?;
    Ok(bytes)
}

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
    server: Option<&AssetServer>,
) -> Result<MemoryAssetIo, BaoziLoadError> {
    let mut total = bytes.len() as u64;
    let limits = options.limits();
    ImportLimits::check_count("model sources", 1, limits.max_files)?;
    let source = context.path().source().clone_owned();
    let skip_external_images = matches!(
        options.image_load_policy(),
        ImageLoadPolicy::Skip | ImageLoadPolicy::ExternalRefOnly
    );
    let mut io = MemoryAssetIo::new();
    io.insert(primary.clone(), bytes);
    let mut observation_bytes = attempt_bytes(primary);
    ImportLimits::check_bytes(
        "asset observation bytes",
        observation_bytes,
        limits.max_asset_observation_bytes,
    )?;
    let mut attempted = HashSet::from([primary.clone()]);
    let mut models = HashSet::from([primary.clone()]);
    let mut pending = VecDeque::from([primary.clone()]);
    while let Some(model) = pending.pop_front() {
        let dependencies = importer.list_dependencies_asset_with(&io, &model, options)?;
        let mut added_library = false;
        for dependency in dependencies {
            if skip_external_images && dependency.kind == DependencyKind::Image {
                continue;
            }
            let Some(path) = dependency.resolved.filter(relative) else {
                continue;
            };
            if !attempted.contains(&path) {
                observation_bytes = observation_bytes.saturating_add(attempt_bytes(&path));
                ImportLimits::check_bytes(
                    "asset observation bytes",
                    observation_bytes,
                    limits.max_asset_observation_bytes,
                )?;
                attempted.insert(path.clone());
                let bevy_path =
                    BevyPath::from_path(Path::new(path.as_str())).with_source(source.clone());
                let server = server.ok_or(BaoziLoadError::SidecarLoaderNotRegistered)?;
                let Some(mut reader) = open_sidecar(server, &bevy_path).await? else {
                    continue;
                };
                ImportLimits::check_count("model sources", io.len() + 1, limits.max_files)?;
                let maximum = limits
                    .max_file_bytes
                    .min(limits.max_total_bytes.saturating_sub(total));
                // The supplied-reader load tracks this path without dispatching to the loader
                // named in its metadata or opening it again.
                let loaded = context
                    .load_builder()
                    .with_settings(move |limit: &mut u64| *limit = maximum)
                    .load_value_from_reader::<SidecarBytes>(bevy_path.clone(), reader.as_mut())
                    .await
                    .map_err(Box::new)?;
                let bytes = loaded.take().0;
                ImportLimits::check_bytes(
                    "model dependency bytes",
                    bytes.len() as u64,
                    limits.max_file_bytes,
                )?;
                total = total.saturating_add(bytes.len() as u64);
                ImportLimits::check_bytes("model source bytes", total, limits.max_total_bytes)?;
                io.insert(path.clone(), bytes);
                added_library |= dependency.kind == DependencyKind::MaterialLibrary;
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

fn attempt_bytes(path: &AssetPath) -> u64 {
    // Charge one owned path and its set entry for every attempted open.
    size_of::<AssetPath>() as u64 + path.as_str().len() as u64
}

async fn open_sidecar<'a>(
    server: &'a AssetServer,
    path: &'a BevyPath<'_>,
) -> Result<Option<Box<dyn Reader + 'a>>, BaoziLoadError> {
    let reader = async {
        let source = server.get_source(path.source())?;
        let reader = match server.mode() {
            AssetServerMode::Unprocessed => source.reader(),
            AssetServerMode::Processed => source.processed_reader()?,
        };
        Ok(reader.read(path.path()).await?)
    }
    .await;
    match reader {
        Ok(reader) => Ok(Some(reader)),
        Err(ReadAssetBytesError::AssetReaderError(AssetReaderError::NotFound(_))) => Ok(None),
        Err(source) => Err(BaoziLoadError::Dependency {
            path: path.path().display().to_string(),
            source: Box::new(source),
        }),
    }
}

fn relative(path: &AssetPath) -> bool {
    let name = path.as_str();
    !path.is_uri()
        && !name.as_bytes().get(1).is_some_and(|byte| *byte == b':')
        && Path::new(name)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}
