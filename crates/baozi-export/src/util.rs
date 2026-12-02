//! Shared scene traversal, loss reporting, and filenames for format plugins.

mod animation;

pub use animation::lower_euler_rotation;

#[cfg(any(feature = "format-obj", feature = "format-ply", feature = "format-stl"))]
use baozi_core::{FrontFaceWinding, Handedness, SceneSpace};
use baozi_core::{Image, ImageData, LogicalMesh, MetadataValue, Scene, WorldTransforms};
#[cfg(any(feature = "format-obj", feature = "format-stl"))]
use baozi_core::{MeshId, NodeId};

use crate::{ExportContext, ExportError};

#[cfg(any(feature = "format-obj", feature = "format-ply", feature = "format-stl"))]
pub(crate) fn reverse_winding_for_ccw_cross(space: SceneSpace, reflected: bool) -> bool {
    (space.handedness == Some(Handedness::LeftHanded))
        ^ (space.front_face_winding == Some(FrontFaceWinding::Clockwise))
        ^ reflected
}

/// A mesh placement resolved into world space for a flattening exporter.
pub use baozi_core::ScenePlacement as Placement;

#[cfg(any(feature = "format-obj", feature = "format-stl"))]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PlacementName {
    Node(NodeId),
    Mesh(MeshId),
}

#[cfg(any(feature = "format-obj", feature = "format-stl"))]
impl PlacementName {
    pub(crate) fn source(placement: Placement, node_name: Option<&str>) -> Self {
        placement
            .node
            .filter(|_| node_name.is_some())
            .map_or(Self::Mesh(placement.mesh), Self::Node)
    }
}

/// Iterates explicit placements, then unreferenced meshes at identity in arena order.
///
/// Supply the scene's [`WorldTransforms`] from [`Scene::compute_world_transforms`].
/// An explicitly empty instance placement list does not place its mesh.
pub fn placements<'a>(
    scene: &'a Scene,
    worlds: &'a WorldTransforms,
) -> impl Iterator<Item = Placement> + 'a {
    scene.placements_with_unplaced(worlds)
}

/// Reports a loss for authored invisible nodes when a format omits node visibility.
pub fn warn_node_visibility_loss(
    scene: &Scene,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    ctx.check_cancelled()?;
    if scene.nodes.iter().any(|node| !node.visible) {
        ctx.warn_loss("export.visibility", "the format omits node visibility")?;
    }
    Ok(())
}

/// Reports common losses when a format exports only the base-pose scene geometry.
///
/// The predicate identifies logical mesh metadata the encoder can represent. Scene, node,
/// mesh instance, and primitive metadata are reported independently of that predicate.
pub fn warn_flattened_scene(
    scene: &Scene,
    ctx: &mut ExportContext<'_>,
    mesh_metadata_is_represented: impl Fn(&LogicalMesh, &str, &MetadataValue) -> bool,
) -> Result<(), ExportError> {
    warn_node_visibility_loss(scene, ctx)?;
    if !scene.animations.is_empty()
        || !scene.skins.is_empty()
        || scene.meshes.iter().any(|mesh| {
            !mesh.morph_targets.is_empty()
                || mesh
                    .primitives
                    .iter()
                    .any(|primitive| primitive.influences.is_some())
        })
    {
        ctx.warn_loss(
            "export.deformation",
            "the format exports base-pose geometry without skinning, morph targets, or animation",
        )?;
    }
    if !scene.cameras.is_empty() || !scene.lights.is_empty() {
        ctx.warn_loss("export.attachments", "the format omits cameras and lights")?;
    }
    if !scene.material_variants.is_empty() {
        ctx.warn_loss("export.variants", "the format omits material variants")?;
    }
    if scene.vrm.as_deref().is_some_and(|vrm| !vrm.is_empty()) {
        ctx.warn_loss(
            "export.metadata",
            "the format omits VRM avatar and simulation data",
        )?;
    }
    if !scene.metadata.is_empty()
        || scene.nodes.iter().any(|node| !node.metadata.is_empty())
        || scene
            .mesh_instances
            .iter()
            .any(|instance| !instance.metadata.is_empty())
        || scene.meshes.iter().any(|mesh| {
            mesh.metadata
                .iter()
                .any(|(key, value)| !mesh_metadata_is_represented(mesh, key, value))
                || mesh
                    .primitives
                    .iter()
                    .any(|primitive| !primitive.metadata.is_empty())
        })
    {
        ctx.warn_loss(
            "export.metadata",
            "the format omits scene and geometry metadata",
        )?;
    }
    Ok(())
}

pub(crate) fn is_output_filename(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', '\0', ':'])
}

/// Returns whether `name` is a portable ASCII sibling filename.
///
/// Directory separators, trailing dots, and Windows device names are rejected.
pub fn is_portable_sidecar(name: &str) -> bool {
    if !is_output_filename(name)
        || name.ends_with('.')
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem
                .as_bytes()
                .get(3..)
                .is_some_and(|suffix| matches!(suffix, [b'0'..=b'9'])))
}

/// Derives a portable sidecar stem from an output filename, removing its last extension.
pub fn sanitize_sidecar_stem(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    sanitize_stem(stem, 120)
}

pub(crate) fn sanitize_stem(stem: &str, limit: usize) -> String {
    let mut stem = sanitize_component(stem, limit);
    if !is_portable_sidecar(&stem) {
        stem.insert_str(0, "asset_");
    }
    stem
}

pub(crate) fn sanitize_component(value: &str, limit: usize) -> String {
    value
        .chars()
        .take(limit)
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

const IMAGE_FORMATS: &[(&str, &[&str], &[&str])] = &[
    ("png", &["png"], &["image/png"]),
    ("jpg", &["jpg", "jpeg"], &["image/jpeg", "image/jpg"]),
    ("webp", &["webp"], &["image/webp"]),
    ("gif", &["gif"], &["image/gif"]),
    ("bmp", &["bmp"], &["image/bmp"]),
    ("tiff", &["tif", "tiff"], &["image/tiff"]),
    ("tga", &["tga"], &["image/x-tga", "image/x-targa"]),
    ("dds", &["dds"], &["image/vnd-ms.dds", "image/x-dds"]),
    ("ktx", &["ktx"], &["image/ktx"]),
    ("ktx2", &["ktx2"], &["image/ktx2"]),
];

/// Infers a canonical extension for an owned encoded image, without a leading dot.
///
/// Uses a declared media type first. With no specific type, checks known byte signatures,
/// then the source URI and image name. This only infers an extension from the available hints.
pub fn infer_image_extension(image: &Image) -> Option<&'static str> {
    let ImageData::Encoded {
        bytes,
        media_type,
        uri,
    } = &image.data
    else {
        return None;
    };
    if let Some(media_type) = media_type
        .as_deref()
        .filter(|mime| !mime.eq_ignore_ascii_case("application/octet-stream"))
    {
        return IMAGE_FORMATS
            .iter()
            .find_map(|&(extension, _, media_types)| {
                media_types
                    .iter()
                    .any(|mime| mime.eq_ignore_ascii_case(media_type))
                    .then_some(extension)
            });
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("png");
    }
    if bytes.starts_with(b"\xff\xd8\xff") {
        return Some("jpg");
    }
    if bytes.starts_with(b"\xabKTX 20\xbb\r\n\x1a\n") {
        return Some("ktx2");
    }
    if bytes.starts_with(b"\xabKTX 11\xbb\r\n\x1a\n") {
        return Some("ktx");
    }
    if matches!(
        bytes.as_ref(),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..
        ]
    ) {
        return Some("webp");
    }
    [uri.as_deref(), image.name.as_deref()]
        .into_iter()
        .flatten()
        .find_map(|name| {
            let (_, extension) = name.split(['?', '#']).next()?.rsplit_once('.')?;
            IMAGE_FORMATS
                .iter()
                .find_map(|&(canonical, extensions, _)| {
                    extensions
                        .iter()
                        .any(|candidate| candidate.eq_ignore_ascii_case(extension))
                        .then_some(canonical)
                })
        })
}

#[cfg(test)]
mod tests {
    use super::{is_portable_sidecar, sanitize_sidecar_stem};

    #[test]
    fn sidecar_names_reject_windows_devices() {
        for name in ["COM0", "cOm0.color.bin", "LPT0", "lPt0.bin", "COM1", "LPT9"] {
            assert!(!is_portable_sidecar(name), "{name}");
        }
        for name in ["COM00", "LPT10.bin", "asset_COM0.bin"] {
            assert!(is_portable_sidecar(name), "{name}");
        }
        assert_eq!(sanitize_sidecar_stem("LPT0.gltf"), "asset_LPT0");
    }
}
