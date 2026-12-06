use crate::extensions::GltfExtensionHost;

use super::super::{BASISU, NODE_VISIBILITY, WEBP};

#[derive(Clone, Copy)]
pub(super) enum ExtensionHost {
    Entity(GltfExtensionHost),
    Asset,
    Scene,
    Image,
    Buffer,
    BufferView,
    AnimationTarget,
    Other,
}

#[derive(Clone, Copy)]
pub(super) enum SupportedExtension {
    DeclarationOnly,
    PunctualLights,
    TextureTransform,
    TextureSource,
    AnimationPointer,
    Meshopt,
    Node,
    Variants,
    Draco,
    Root,
    Xmp,
    Material(&'static str, &'static [&'static str]),
}

const MATERIAL_EXTENSIONS: &[(&str, &[&str])] = &[
    #[cfg(feature = "vrm")]
    (
        "VRMC_materials_mtoon",
        &[
            "shadeMultiplyTexture",
            "shadingShiftTexture",
            "matcapTexture",
            "rimMultiplyTexture",
            "outlineWidthMultiplyTexture",
            "uvAnimationMaskTexture",
        ],
    ),
    ("KHR_materials_unlit", &[]),
    ("KHR_materials_emissive_strength", &[]),
    ("KHR_materials_ior", &[]),
    ("KHR_materials_dispersion", &[]),
    (
        "KHR_materials_clearcoat",
        &[
            "clearcoatTexture",
            "clearcoatRoughnessTexture",
            "clearcoatNormalTexture",
        ],
    ),
    (
        "KHR_materials_sheen",
        &["sheenColorTexture", "sheenRoughnessTexture"],
    ),
    (
        "KHR_materials_specular",
        &["specularTexture", "specularColorTexture"],
    ),
    ("KHR_materials_transmission", &["transmissionTexture"]),
    (
        "KHR_materials_diffuse_transmission",
        &[
            "diffuseTransmissionTexture",
            "diffuseTransmissionColorTexture",
        ],
    ),
    ("KHR_materials_volume", &["thicknessTexture"]),
    ("KHR_materials_anisotropy", &["anisotropyTexture"]),
    (
        "KHR_materials_iridescence",
        &["iridescenceTexture", "iridescenceThicknessTexture"],
    ),
    (
        "KHR_materials_pbrSpecularGlossiness",
        &["diffuseTexture", "specularGlossinessTexture"],
    ),
];

impl SupportedExtension {
    pub(super) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "KHR_mesh_quantization" => Self::DeclarationOnly,
            "KHR_lights_punctual" => Self::PunctualLights,
            "KHR_texture_transform" => Self::TextureTransform,
            "KHR_animation_pointer" => Self::AnimationPointer,
            BASISU | WEBP => Self::TextureSource,
            "EXT_meshopt_compression" => Self::Meshopt,
            "EXT_mesh_gpu_instancing" | NODE_VISIBILITY => Self::Node,
            "VRMC_node_constraint" if cfg!(feature = "vrm") => Self::Node,
            crate::variants::NAME => Self::Variants,
            crate::draco::EXTENSION => Self::Draco,
            crate::xmp::NAME => Self::Xmp,
            "VRM" | "VRMC_vrm" | "VRMC_springBone" if cfg!(feature = "vrm") => Self::Root,
            _ => {
                let &(name, fields) = MATERIAL_EXTENSIONS.iter().find(|&&(key, _)| key == name)?;
                Self::Material(name, fields)
            }
        })
    }

    pub(super) fn host_problem(&self, host: ExtensionHost) -> Option<&'static str> {
        use ExtensionHost::Entity;
        use GltfExtensionHost::*;
        match (self, host) {
            (Self::PunctualLights, Entity(Document | Node))
            | (Self::TextureTransform, Entity(TextureInfo))
            | (Self::TextureSource, Entity(Texture))
            | (Self::AnimationPointer, ExtensionHost::AnimationTarget)
            | (Self::Meshopt, ExtensionHost::Buffer | ExtensionHost::BufferView)
            | (Self::Node, Entity(Node))
            | (Self::Variants, Entity(Document | Primitive))
            | (Self::Draco, Entity(Primitive))
            | (Self::Root, Entity(Document))
            | (
                Self::Xmp,
                Entity(Document | Node | Mesh | Material | Animation)
                | ExtensionHost::Asset
                | ExtensionHost::Scene
                | ExtensionHost::Image,
            )
            | (Self::Material(..), Entity(Material)) => None,
            (Self::DeclarationOnly, _) => Some("only valid in the extension declaration lists"),
            (Self::PunctualLights, _) => Some("expected the document root or a node"),
            (Self::TextureTransform, _) => Some("expected a textureInfo object"),
            (Self::TextureSource, _) => Some("expected a texture object"),
            (Self::AnimationPointer, _) => Some("expected an animation channel target"),
            (Self::Meshopt, _) => Some("expected a buffer or bufferView"),
            (Self::Node, _) => Some("expected a node"),
            (Self::Variants, _) => Some("expected the document root or a mesh primitive"),
            (Self::Draco, _) => Some("expected a mesh primitive"),
            (Self::Root, _) => Some("expected the document root"),
            (Self::Xmp, _) => Some(
                "expected the document root, asset, scene, node, mesh, material, image, or animation",
            ),
            (Self::Material(..), _) => Some("expected a material"),
        }
    }
}
