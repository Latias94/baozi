//! The built-in format plugins enabled by Cargo features.

#[cfg(feature = "format-3mf")]
pub use baozi_format_3mf as threemf;
#[cfg(feature = "format-bvh")]
pub use baozi_format_bvh as bvh;
#[cfg(feature = "format-collada")]
pub use baozi_format_collada as collada;
#[cfg(feature = "format-fbx")]
pub use baozi_format_fbx as fbx;
/// glTF and GLB import, including [`gltf::GltfStrictPreset`] for Strict validation.
#[cfg(feature = "format-gltf")]
pub use baozi_format_gltf as gltf;
#[cfg(feature = "format-obj")]
pub use baozi_format_mesh::obj;
#[cfg(feature = "format-ply")]
pub use baozi_format_mesh::ply;
#[cfg(feature = "format-stl")]
pub use baozi_format_mesh::stl;
#[cfg(feature = "format-mjcf")]
pub use baozi_format_robotics::mjcf;
#[cfg(feature = "format-urdf")]
pub use baozi_format_robotics::urdf;
#[cfg(feature = "format-usd")]
pub use baozi_format_usd as usd;

pub(crate) fn register(registry: &mut baozi_import::FormatRegistry) {
    let _ = &mut *registry;
    #[cfg(feature = "format-stl")]
    registry
        .register(stl::StlImporter)
        .expect("unique built-in format ID");
    #[cfg(feature = "format-obj")]
    registry
        .register(obj::ObjImporter)
        .expect("unique built-in format ID");
    #[cfg(feature = "format-ply")]
    registry
        .register(ply::PlyImporter)
        .expect("unique built-in format ID");
    #[cfg(feature = "format-gltf")]
    let gltf = {
        #[cfg(feature = "draco")]
        let importer = gltf::GltfImporter::with_default_draco(default_draco);
        #[cfg(not(feature = "draco"))]
        let importer = gltf::GltfImporter::default();
        importer
    };
    #[cfg(feature = "format-gltf")]
    registry.register(gltf).expect("unique built-in format ID");
    #[cfg(feature = "format-3mf")]
    registry
        .register(threemf::ThreeMfImporter)
        .expect("unique built-in format ID");
    #[cfg(feature = "format-fbx")]
    registry
        .register(fbx::FbxImporter)
        .expect("unique built-in format ID");
    #[cfg(feature = "format-collada")]
    registry
        .register(collada::ColladaImporter)
        .expect("unique built-in format ID");
    #[cfg(feature = "format-usd")]
    registry
        .register(usd::UsdImporter)
        .expect("unique built-in format ID");
    #[cfg(feature = "format-bvh")]
    registry
        .register(bvh::BvhImporter)
        .expect("unique built-in format ID");
    #[cfg(feature = "format-urdf")]
    registry
        .register(urdf::UrdfImporter)
        .expect("unique built-in format ID");
    #[cfg(feature = "format-mjcf")]
    registry
        .register(mjcf::MjcfImporter)
        .expect("unique built-in format ID");
}

#[cfg(feature = "draco")]
pub(crate) fn default_draco(
    limits: &baozi_import::ImportLimits,
) -> std::sync::Arc<dyn gltf::DracoDecoder> {
    std::sync::Arc::new(baozi_draco::DracoMeshDecoder::for_import(*limits))
}
