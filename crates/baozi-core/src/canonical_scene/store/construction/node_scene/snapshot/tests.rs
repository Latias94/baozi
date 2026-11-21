use crate::canonical_scene::store::production::CanonicalMetadataOwner;
use baozi_operation::CancellationToken;

mod face_attributes;
mod public_deformation;
mod public_read;
mod tangent_attributes;

use crate::FormatId;
use crate::appearance::{AlphaMode, MaterialFactors, MaterialSemantics, ShadingModel};
use crate::attribute::{AttributeDomain, AttributeSemantic, CustomAttributeSemantic};
use crate::canonical_scene::store::construction::SceneConstructionLimits;
use crate::canonical_scene::store::construction::node_scene::semantic::{
    NodeSceneProfileCursor, NodeSceneProfileMetadataArray, NodeSceneProfileMetadataArrayKind,
    NodeSceneProfileMetadataValue, NodeSceneProfileStep, NodeSceneSemanticError,
};
use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneConstructionTerminal, NodeSceneSuccessParts, NodeSceneTestTransaction, SceneStorage,
};
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, AuthoringRange, CameraLocalId,
    CanonicalProfileOwner, DeformationAuthoringBatch, GeometryAttributeAuthoring,
    GeometryAuthoringBatch, GeometryLogicalMeshAuthoring, GeometryMeshInstanceAuthoring,
    GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, ImageAuthoring, LightLocalId,
    LogicalMeshLocalId, LogicalMorphAuthoring, MaterialAuthoring, MaterialLocalId,
    MeshInstanceDeformationAuthoring, MetadataAuthoringBatch, MetadataAuthoringEntry,
    NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId, NodeParent, ObservedResourceAuthoring,
    Presence, PrimitiveDeformationAuthoring, ProfileAuthoringBatch, ProfileOwner,
    ResourceIdentityLocalId, SamplerAuthoring, SceneAuthoringBatch, SessionOpaqueReason,
    SourceIdentityAuthoring, SourceIdentityLocalId, SourceOriginAuthoring, SpatialAuthoringBatch,
};
use crate::entity::{
    AuthoredTransform, CameraProjection, LightDefinition, LightEmission, LightKind,
};
use crate::extension::{
    ExtensionArrayRef, ExtensionMediaType, ExtensionSchemaId, ExtensionValueRef,
};
use crate::image::SamplerState;
use crate::math::{Color, Mat4, Quat, Vec2, Vec3, Vec4};
use crate::namespaced::NamespacedName;
use crate::provenance::{
    ContentDigest, ResourceIdentity, SourceDisplayName, SourceObjectKind, SourceObjectLocator,
    SourceObjectLocatorRef, StructuralSourceObjectLocator,
};
use crate::scene_space::{Axis, FrontFaceWinding, Handedness, SceneSpace, UvOrigin};
use crate::{
    LocalAxes, SceneValidationLimits, TangentBasisConvention, TangentConventions,
    TangentHandednessEncoding,
};

use super::super::tests::profile_fixture;
use super::{
    MAX_COLLECTION_ITEMS, MAX_PREVIEW_BYTES, MAX_WORK, NodeSceneSnapshot,
    NodeSceneSnapshotAlgorithm, NodeSceneSnapshotError, NodeSceneSnapshotLimit,
    NodeSceneSnapshotLimits, SnapshotWorkMeter, capture_node_scene_with_test_transcript,
};

// The v1 snapshot retains producer-local node identities and primitive-local attribute owners.
// The U32 LE revision at bytes 40..44 is 1. Ordinary fixtures have an empty
// profile; no contributor graph or generated owner rows enter their transcripts.
// SHA-256 expectations are independently derived from the handwritten bytes below.
const KNOWN_SINGLE_TRS_DIGEST: [u8; 32] = [
    0xc6, 0x88, 0x25, 0x0e, 0xc4, 0xb2, 0x58, 0x1a, 0x91, 0x1f, 0xf7, 0x55, 0x0c, 0xe7, 0xa1, 0x57,
    0x2f, 0x41, 0x04, 0x04, 0x02, 0x5d, 0x3d, 0x8d, 0x28, 0x81, 0x38, 0x65, 0xd8, 0xde, 0x64, 0xa3,
];
const KNOWN_GENERIC_METADATA_DIGEST: [u8; 32] = [
    0xb0, 0xa6, 0x6d, 0xdc, 0xf8, 0x13, 0x9e, 0xcf, 0x50, 0x05, 0xe1, 0x0d, 0x72, 0x11, 0x59, 0xd6,
    0x59, 0xb1, 0xbd, 0x17, 0x70, 0x2a, 0xf7, 0x58, 0x19, 0xf9, 0xc3, 0xaa, 0x76, 0xcb, 0x79, 0x97,
];
// Known vectors are factored at canonical domain boundaries, but every
// assertion still compares the complete transcript byte for byte.
const KNOWN_SINGLE_TRS_TRANSCRIPT_PREFIX_HEX: &str = concat!(
    "011e0000000000000062616f7a692e63616e6f6e6963616c2d7363656e652e736e617073686f740201000000030600000000",
    "000000736861323536a60c01a7a800a900aa00ab0c00ac00ad00b30c010b0000000000000000ba0c010b0000000000000000",
    "040c01080d00000000000000000b0100000000000000050c01060d00000000000000000a020e000000000e000000000e0000",
    "00000e000000000e000000000e000000000e0000803f0e0000803f0e0000803f0e0000803f0b0a00000000000000da0c00c4",
    "0c00c50c00070c010b00000000000000000b0100000000000000",
);
const KNOWN_MATRIX_CHILD_DIGEST: [u8; 32] = [
    0x7c, 0x65, 0x67, 0x2b, 0x47, 0x20, 0xb1, 0x51, 0xc1, 0x36, 0xd5, 0x2c, 0x6b, 0x40, 0xd2, 0x4e,
    0xe9, 0x34, 0x26, 0xd2, 0xec, 0x71, 0x72, 0x07, 0x22, 0x67, 0xcf, 0xfc, 0xf7, 0xc0, 0xcc, 0xe6,
];
const KNOWN_SPATIAL_DIGEST: [u8; 32] = [
    0x1d, 0xcc, 0xd9, 0xc2, 0xfa, 0xa7, 0xb4, 0xfd, 0x4d, 0xdd, 0x6a, 0x51, 0x17, 0x76, 0x77, 0x08,
    0x75, 0x40, 0x86, 0x3c, 0x34, 0xd5, 0x7d, 0xb4, 0x0b, 0x46, 0x59, 0xf0, 0x60, 0x0f, 0x09, 0x10,
];
const KNOWN_SPATIAL_TRANSCRIPT_PREFIX_HEX: &str = concat!(
    "011e0000000000000062616f7a692e63616e6f6e6963616c2d7363656e652e736e617073686f740201000000030600000000",
    "000000736861323536a60c01a7a802a904aa05ab0c01c67b14ae47e17a843fac01ad02b30c01b40d0000000000000000c801",
    "c903ca06b500b6c6000000000000f03fb70c01c6000000000000f83fb8c69a9999999999b93fb90c01c60000000000005940",
    "0b0100000000000000ba0c01bb0d0000000000000000c801c903ca06bc02bd0c01c700004842be0c01c70000803ebf0c01c7",
    "0000403fc0c70000803fc1c70000803fc2c70000803fc3c7000020410b0100000000000000040c01080d0000000000000000",
    "0b0100000000000000050c01060d00000000000000000a020e000000000e000000000e000000000e000000000e000000000e",
    "000000000e0000803f0e0000803f0e0000803f0e0000803f0b0a00000000000000da0c00c40c010d0000000000000000c50c",
    "010d0000000000000000070c010b00000000000000000b0100000000000000",
);
const KNOWN_MATRIX_CHILD_TRANSCRIPT_PREFIX_HEX: &str = concat!(
    "011e0000000000000062616f7a692e63616e6f6e6963616c2d7363656e652e736e617073686f740201000000030600000000",
    "000000736861323536a60c01a7a800a900aa00ab0c00ac00ad00b30c010b0000000000000000ba0c010b0000000000000000",
    "040c01080d00000000000000000b0100000000000000050c01060d00000000000000000a010e0000803f0e000000000e0000",
    "00000e000000000e000000000e0000803f0e000000000e000000000e000000000e000000000e0000803f0e000000000e0000",
    "80400e000000000e000000000e0000803f0b1000000000000000da0c00c40c00c50c00070c01090d01000000000000000b01",
    "00000000000000060d01000000000000000a020e000000410e000000000e000000000e000000000e000000000e000000000e",
    "0000803f0e0000803f0e0000803f0e0000803f0b0a00000000000000da0c00c40c00c50c00070c010b00000000000000000b",
    "0200000000000000",
);
const EMPTY_PRE_PROFILE_DOMAINS_TRANSCRIPT_HEX: &str = concat!(
    "330c01340c010b0000000000000000380c010b0000000000000000400c010b000000000000000010",
    "0c010b0000000000000000440c010b00000000000000000f0c01120c010b0000000000000000140c",
    "010b0000000000000000190c010b0000000000000000280c010b00000000000000004a0c014b0c01",
    "0b00000000000000005d0c010b0000000000000000610c010b0000000000000000660c010b000000",
    "00000000006e0c010b0000000000000000710c010b0000000000000000280c010b00000000000000",
    "00780c01790c010b00000000000000007f0c010b0000000000000000",
);
const EMPTY_SCENE_TRANSCRIPT_PREFIX_HEX: &str = concat!(
    "011e0000000000000062616f7a692e63616e6f6e6963616c2d7363656e652e736e617073686f740201000000030600000000",
    "000000736861323536a60c01a7a800a900aa00ab0c00ac00ad00b30c010b0000000000000000ba0c010b0000000000000000",
    "040c010b0000000000000000050c010b0000000000000000",
);
const EMPTY_METADATA_LANES_TRANSCRIPT_HEX: &str = concat!(
    "c8ce01cb00ce00cf0000000000000000cb01ce00cf0000000000000000cb02ce00cf0000000000000000",
    "cb03ce00cf0000000000000000cb04ce00cf0000000000000000cb05ce00cf0000000000000000",
    "cb06ce00cf0000000000000000",
);
// The metadata fixture owns 172 text bytes (keys, string, and media type), four
// bytes, one bool/i64/u64/f64 scalar each, and 29 f32 scalars. The empty Vec3 array
// shares the present f32 lane and retains its explicit zero element count below.
const KNOWN_GENERIC_METADATA_LANES_TRANSCRIPT_HEX: &str = concat!(
    "c8ce01cb00ce01cfac00000000000000cb01ce01cf0400000000000000cb02ce01cf0100000000000000",
    "cb03ce01cf0100000000000000cb04ce01cf0100000000000000cb05ce01cf0100000000000000",
    "cb06ce01cf1d00000000000000",
);
const EMPTY_PROFILE_SOURCES_AND_ORIGINS_TRANSCRIPT_HEX: &str = concat!(
    "c9cc01ce01cf0000000000000000",
    "c9cc02ce01cf0000000000000000",
    "c9cc07ce00cf0000000000000000",
);
const EMPTY_PROFILE_METADATA_TRANSCRIPT_HEX: &str = "c9cc06ce00cf0000000000000000";
// One observed resource, two indexed node declarations, and source-owned metadata.
// Source 0 retains its display name and SHA-256 digest; source 1 has neither.
const KNOWN_DIRECT_SOURCE_PROFILE_PREFIX_HEX: &str = concat!(
    "c8ce01cb00ce01cf1300000000000000cb01ce00cf0000000000000000cb02ce00cf0000000000000000",
    "cb03ce00cf0000000000000000cb04ce00cf0000000000000000cb05ce00cf0000000000000000",
    "cb06ce00cf0000000000000000",
    "c9cc01ce01cf0100000000000000cacc01cd0000000000000000",
    "cb00ce01d61b0000000000000066697874757265732f6469726563742d736f75726365732e676c62",
    "cb01d001cb05d000",
    "c9cc02ce01cf0200000000000000cacc02cd0000000000000000cb00d20000000000000000",
    "cb01ce01d611000000000000006f72672e62616f7a692e66697874757265",
    "cb02d000cb03d002cb04d20700000000000000cb08ce01d604000000000000004d657368",
    "cb09ce01cc00d620000000000000004242424242424242424242424242424242424242424242424242424242424242",
    "cacc02cd0100000000000000cb00d20000000000000000",
    "cb01ce01d611000000000000006f72672e62616f7a692e66697874757265",
    "cb02d000cb03d002cb04d20800000000000000cb08ce00cf0000000000000000cb09ce00cf0000000000000000",
);
const KNOWN_SOURCE_METADATA_TRANSCRIPT_HEX: &str = concat!(
    "c9cc06ce01cf0100000000000000cacc06cd0000000000000000cb00d013cb01d100000000",
    "cb02ce01d60b00000000000000746573743a736f75726365cb03d004cb05d20100000000000000",
    "cb06ce01d60800000000000000617574686f726564",
);
// Explicit rows for the handwritten all-value-kind metadata fixture. The field
// bytes retain scene ownership, sorted keys, scalar bits, media type, and the
// empty dense array's Vec3 element kind and f32 storage kind.
const KNOWN_GENERIC_METADATA_TRANSCRIPT_HEX: &str = concat!(
    "c9cc06ce01cf0c00000000000000",
    "cacc06cd0000000000000000cb00d000cb01d100000000cb02ce01d60b00000000000000746573743a615f626f6f6c",
    "cb03d000cb05d20100000000000000cb06d001",
    "cacc06cd0100000000000000cb00d000cb01d100000000cb02ce01d60a00000000000000746573743a625f693634",
    "cb03d001cb05d20100000000000000cb06d3f9ffffffffffffff",
    "cacc06cd0200000000000000cb00d000cb01d100000000cb02ce01d60a00000000000000746573743a635f753634",
    "cb03d002cb05d20100000000000000cb06d20900000000000000",
    "cacc06cd0300000000000000cb00d000cb01d100000000cb02ce01d60a00000000000000746573743a645f663634",
    "cb03d003cb05d20100000000000000cb06d50000000000000440",
    "cacc06cd0400000000000000cb00d000cb01d100000000cb02ce01d60d00000000000000746573743a655f737472696e67",
    "cb03d004cb05d20100000000000000cb06ce01d608000000000000006d65746164617461",
    "cacc06cd0500000000000000cb00d000cb01d100000000cb02ce01d60c00000000000000746573743a665f6279746573",
    "cb03d005cb05d20100000000000000cb07ce01d618000000000000006170706c69636174696f6e2f6f637465742d73747265616d",
    "cb06ce01d60400000000000000000102ff",
    "cacc06cd0600000000000000cb00d000cb01d100000000cb02ce01d60b00000000000000746573743a675f76656332",
    "cb03d006cb05d20100000000000000cb06ce01cf0200000000000000d40000803fd400000040",
    "cacc06cd0700000000000000cb00d000cb01d100000000cb02ce01d60b00000000000000746573743a685f76656333",
    "cb03d007cb05d20100000000000000cb06ce01cf0300000000000000d400004040d400008040d40000a040",
    "cacc06cd0800000000000000cb00d000cb01d100000000cb02ce01d60b00000000000000746573743a695f76656334",
    "cb03d008cb05d20100000000000000cb06ce01cf0400000000000000d40000c040d40000e040d400000041d400001041",
    "cacc06cd0900000000000000cb00d000cb01d100000000cb02ce01d60c00000000000000746573743a6a5f636f6c6f72",
    "cb03d009cb05d20100000000000000cb06ce01cf0400000000000000d4cdcccc3dd4cdcc4c3ed49a99993ed4cdcccc3e",
    "cacc06cd0a00000000000000cb00d000cb01d100000000cb02ce01d60b00000000000000746573743a6b5f6d617434",
    "cb03d00acb05d20100000000000000cb06ce01cf1000000000000000d40000803fd400000000d400000000d400000000",
    "d400000000d40000803fd400000000d400000000d400000000d400000000d40000803fd400000000",
    "d400000000d400000000d400000000d40000803f",
    "cacc06cd0b00000000000000cb00d000cb01d100000000cb02ce01d61200000000000000746573743a6c5f64656e73655f656d707479",
    "cb03d00bcb04d005cb05d20000000000000000cb08d005cb06ce01cf0000000000000000",
);
const KNOWN_POINT_GEOMETRY_DIGEST: [u8; 32] = [
    0x1e, 0x11, 0x9a, 0xd8, 0x8f, 0xdf, 0x53, 0xe2, 0x4f, 0x6f, 0xc7, 0xc2, 0xbe, 0xe3, 0xa0, 0xac,
    0x37, 0x5a, 0xc6, 0x27, 0x63, 0x7b, 0x52, 0xfd, 0x23, 0xd8, 0x34, 0x58, 0x1d, 0xc7, 0x8e, 0xd9,
];
const KNOWN_POINT_GEOMETRY_TRANSCRIPT_HEX: &str = concat!(
    "011e0000000000000062616f7a692e63616e6f6e6963616c2d7363656e652e736e617073686f74020100000003060000",
    "0000000000736861323536a60c01a7a800a900aa00ab0c00ac00ad00b30c010b0000000000000000ba0c010b00000000",
    "00000000040c01080d00000000000000000b0100000000000000050c01060d00000000000000000a020e000000000e00",
    "0000000e000000000e000000000e000000000e000000000e0000803f0e0000803f0e0000803f0e0000803f0b0a000000",
    "00000000da0c00c40c00c50c00070c010b00000000000000000b0100000000000000330c01340c010b00000000000000",
    "00380c010b0000000000000000400c010b0000000000000000100c01110d00000000000000008e008f0091",
    "00920093009400e500e600e700e800e9004800000000000000000b0000000000000000950000000000000000960b2800",
    "000000000000a500000000a500000000a500000000a500000000a500000000a500000000eb0000000000000000a500000000a500",
    "000000a500000000a500000000a500000000a500000000a500000000a500000000a500000000a500000000a500000000",
    "a500000000a500000000a500000000a500000000a500000000a500000000a500000000a500000000a500000000a50000",
    "0000a500000000a500000000a500000000a500000000a500000000a500000000a500000000a500000000a500000000a5",
    "00000000a500000000a500000000a60c000b0100000000000000440c010b00000000000000000f0c01120c01130d0000",
    "000000000000d80c002c00000000000000000b01000000000000000b0100000000000000140c01150d00000000000000",
    "002e002f0100000030010000003101000000160c000b0000000000000000170c000b0000000000000000180c010d0000",
    "000000000000192d00000000000000000b01000000000000000b0100000000000000190c011a0d00000000000000001b",
    "001c00000000dc0c001d001e001f032000210022010000002301000000240300000000000000250c010e0000803f0e00",
    "0000400e000040400b0300000000000000260c000b0000000000000000270c000b00000000000000000b010000000000",
    "0000280c01290d00000000000000002a00000000000000002b00000000000000000b01000000000000004a0c014b0c01",
    "0b00000000000000005d0c015e0d00000000000000005f00000000000000000b0000000000000000600c010b00000000",
    "000000000b0100000000000000610c010b0000000000000000660c01670d0000000000000000680c000b000000000000",
    "00006e0c000d00000000000000000b00000000000000000b01000000000000006e0c010b0000000000000000710c010b",
    "0000000000000000280c01290d00000000000000004c0c00600c000b00000000000000000b0100000000000000780c01",
    "790c010b00000000000000007f0c010b0000000000000000",
);
// Attribute 1 is a vertex-domain, four-lane dense f32 Tangent. Its declaration
// retains basis schema example:tangent-basis v2 and encoding example:tangent-sign v3,
// followed by the unchanged authored [1, 0, 0, 1] values and absent sparse leaves.
const KNOWN_NAMESPACED_TANGENT_ATTRIBUTE_TRANSCRIPT_HEX: &str = concat!(
    "1a0d01000000000000001b021c00000000dc0c001d001e001f0420002100",
    "22010000002301000000240400000000000000",
    "e0e103e315000000000000006578616d706c653a74616e67656e742d6261736973e402000000",
    "e202e314000000000000006578616d706c653a74616e67656e742d7369676ee403000000",
    "250c010e0000803f0e000000000e000000000e0000803f0b0400000000000000",
    "260c000b0000000000000000270c000b0000000000000000",
);

fn operation_limits() -> SceneConstructionLimits {
    SceneConstructionLimits {
        operation_live_bytes: u64::MAX,
        dimension_live_bytes: u64::MAX,
        attempted_work: u64::MAX,
        consumed_work: u64::MAX,
    }
}

fn snapshot_limits(bytes: usize, items: usize) -> NodeSceneSnapshotLimits {
    NodeSceneSnapshotLimits::try_new(bytes, items, MAX_WORK).expect("valid snapshot limits")
}

fn capture_node_scene(
    scene: &SceneStorage,
    limits: NodeSceneSnapshotLimits,
    cancellation: Option<&CancellationToken>,
) -> Result<NodeSceneSnapshot, NodeSceneSnapshotError> {
    scene.capture_snapshot(limits, cancellation)
}

fn inspect_single_node_profile(
    scene: &SceneStorage,
    inspect: impl FnOnce(&mut NodeSceneProfileCursor<'_>),
) {
    let view = scene.semantic_view().expect("metadata semantic view");
    let mut cursor = view.into_cursor().expect("metadata semantic cursor");
    let mut roots = cursor.take_roots().expect("metadata roots");
    assert_eq!(roots.next().expect("metadata root"), Some(0));
    assert_eq!(roots.next().expect("metadata root end"), None);
    roots.finish().expect("complete metadata roots");
    let node = cursor
        .next_node()
        .expect("metadata node read")
        .expect("metadata node");
    node.into_children()
        .finish()
        .expect("complete metadata node children");
    assert!(cursor.next_node().expect("metadata node end").is_none());

    {
        let appearance = cursor.appearance().expect("metadata appearance");
        assert!(appearance.next_image().expect("image end").is_none());
        assert!(appearance.next_sampler().expect("sampler end").is_none());
        assert!(appearance.next_texture().expect("texture end").is_none());
        assert!(appearance.next_material().expect("material end").is_none());
        assert!(appearance.next_binding().expect("binding end").is_none());
    }
    {
        let geometry = cursor.geometry().expect("metadata geometry");
        while geometry
            .next_logical_mesh()
            .expect("logical mesh")
            .is_some()
        {}
        while geometry.next_primitive().expect("primitive").is_some() {}
        while geometry
            .next_attribute::<NodeSceneSemanticError>(|| Ok(()))
            .expect("attribute")
            .is_some()
        {}
        while geometry
            .next_mesh_instance()
            .expect("mesh instance")
            .is_some()
        {}
    }
    {
        let deformation = cursor.deformation().expect("metadata deformation");
        assert!(deformation.next_skin().expect("skin end").is_none());
        while deformation
            .next_logical_morph()
            .expect("logical morph")
            .is_some()
        {}
        assert!(
            deformation
                .next_morph_definition()
                .expect("morph definition end")
                .is_none()
        );
        while deformation
            .next_primitive()
            .expect("deformation primitive")
            .is_some()
        {}
        assert!(
            deformation
                .next_morph_target()
                .expect("morph target end")
                .is_none()
        );
        assert!(
            deformation
                .next_morph_delta()
                .expect("morph delta end")
                .is_none()
        );
        while deformation
            .next_mesh_instance()
            .expect("deformation mesh instance")
            .is_some()
        {}
    }
    {
        let animation = cursor.animation().expect("metadata animation");
        assert!(animation.next_clip().expect("animation clip end").is_none());
        assert!(
            animation
                .next_channel()
                .expect("animation channel end")
                .is_none()
        );
    }

    inspect(cursor.profile().expect("metadata profile"));
    cursor
        .finish()
        .expect("complete metadata semantic traversal");
}

fn build_scene(roots: &[NodeLocalId], nodes: &[NodeAuthoringNode]) -> NodeSceneSuccessParts {
    build_scene_with_geometry(roots, nodes, GeometryAuthoringBatch::empty())
}

fn build_scene_with_geometry<'rows, 'input>(
    roots: &'input [NodeLocalId],
    nodes: &'input [NodeAuthoringNode],
    geometry: GeometryAuthoringBatch<'rows, 'input>,
) -> NodeSceneSuccessParts {
    build_scene_with_appearance_and_geometry(
        roots,
        nodes,
        AppearanceAuthoringBatch::empty(),
        geometry,
    )
}

fn build_scene_with_appearance_and_geometry<'rows, 'input>(
    roots: &'input [NodeLocalId],
    nodes: &'input [NodeAuthoringNode],
    appearance: AppearanceAuthoringBatch<'input>,
    geometry: GeometryAuthoringBatch<'rows, 'input>,
) -> NodeSceneSuccessParts {
    build_scene_with_spatial_appearance_and_geometry(
        roots,
        nodes,
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        appearance,
        geometry,
    )
}

fn build_scene_with_spatial_appearance_and_geometry<'rows, 'input>(
    roots: &'input [NodeLocalId],
    nodes: &'input [NodeAuthoringNode],
    spatial: SpatialAuthoringBatch<'input>,
    appearance: AppearanceAuthoringBatch<'input>,
    geometry: GeometryAuthoringBatch<'rows, 'input>,
) -> NodeSceneSuccessParts {
    build_scene_with_spatial_appearance_geometry_and_metadata(
        roots,
        nodes,
        spatial,
        appearance,
        geometry,
        MetadataAuthoringBatch::empty(),
    )
}

fn build_scene_with_metadata<'input>(
    roots: &'input [NodeLocalId],
    nodes: &'input [NodeAuthoringNode],
    metadata: MetadataAuthoringBatch<'input>,
) -> NodeSceneSuccessParts {
    build_scene_with_spatial_appearance_geometry_and_metadata(
        roots,
        nodes,
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::empty(),
        metadata,
    )
}

fn build_scene_with_spatial_appearance_geometry_and_metadata<'rows, 'input>(
    roots: &'input [NodeLocalId],
    nodes: &'input [NodeAuthoringNode],
    spatial: SpatialAuthoringBatch<'input>,
    appearance: AppearanceAuthoringBatch<'input>,
    geometry: GeometryAuthoringBatch<'rows, 'input>,
    metadata: MetadataAuthoringBatch<'input>,
) -> NodeSceneSuccessParts {
    let logical_morphs = vec![
        LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[]);
        geometry.logical_meshes().len()
    ];
    let primitive_deformations = vec![
        PrimitiveDeformationAuthoring::new(Presence::Absent, &[]);
        geometry.primitives().len()
    ];
    let mesh_instance_deformations =
        vec![
            MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent);
            geometry.mesh_instances().len()
        ];
    let deformation = DeformationAuthoringBatch::new(
        &[],
        &[],
        &logical_morphs,
        &primitive_deformations,
        &mesh_instance_deformations,
    );
    let node_batch = NodeAuthoringBatch::new(Presence::Present(roots), nodes);
    let animations = AnimationAuthoringBatch::empty();
    let input = SceneAuthoringBatch::new(
        spatial,
        node_batch,
        appearance,
        geometry,
        deformation,
        animations,
        ProfileAuthoringBatch::empty().with_metadata(metadata),
    );
    publish_scene_input(input)
}

fn publish_scene_input(input: SceneAuthoringBatch<'_, '_, '_>) -> NodeSceneSuccessParts {
    let build = NodeSceneTestTransaction::try_new(
        operation_limits(),
        input,
        SceneValidationLimits::default(),
    )
    .expect("snapshot Scene input admission")
    .finish_draft()
    .expect("snapshot Scene construction");
    let terminal = build
        .complete_for_test()
        .expect("snapshot Scene must publish");
    match terminal {
        NodeSceneConstructionTerminal::Success(parts) => parts,
        NodeSceneConstructionTerminal::Rejected(_) => {
            panic!("valid snapshot Scene was rejected")
        }
    }
}

#[test]
fn structural_source_snapshot_encodes_original_location_and_parent_presence() {
    let resource = ResourceIdentity::new("fixtures/source.glb").expect("resource identity");
    let format = FormatId::new("org.baozi.fixture").expect("format identity");
    let resources = [ObservedResourceAuthoring::session_opaque(
        &resource,
        SessionOpaqueReason::CallerLabel,
    )];
    let mut previous_digest = None;
    for (parent, offset, wide, vector) in [
        // Locator kind 2, AnimationSampler kind 23, original index, absent parent, range.
        (
            None,
            20,
            3,
            "cb02d002cb03d017cb04d20807060504030201cb0ace00cb0bd21400000000000000cb0cd21100000000000000",
        ),
        (
            Some(0),
            20,
            4,
            "cb02d002cb03d017cb04d20807060504030201cb0ace01d20000000000000000cb0bd21400000000000000cb0cd21100000000000000",
        ),
        (
            Some(0),
            21,
            4,
            "cb02d002cb03d017cb04d20807060504030201cb0ace01d20000000000000000cb0bd21500000000000000cb0cd21100000000000000",
        ),
    ] {
        let location = StructuralSourceObjectLocator::new(
            SourceObjectKind::AnimationSampler,
            parent,
            0x0102_0304_0506_0708,
            offset,
            17,
        )
        .expect("source location");
        let locator = SourceObjectLocator::Structural(location);
        let sources = [SourceIdentityAuthoring::new(
            ResourceIdentityLocalId::new(0),
            &format,
            &locator,
        )];
        let parts = publish_scene_input(SceneAuthoringBatch::new(
            SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
            NodeAuthoringBatch::new(Presence::Present(&[]), &[]),
            AppearanceAuthoringBatch::empty(),
            GeometryAuthoringBatch::empty(),
            DeformationAuthoringBatch::empty(),
            AnimationAuthoringBatch::empty(),
            ProfileAuthoringBatch::new(&resources, &sources, MetadataAuthoringBatch::empty()),
        ));
        let (snapshot, transcript) =
            capture_node_scene_with_test_transcript(&parts.scene, snapshot_limits(4096, 64), None)
                .expect("structural source snapshot");
        assert_eq!(snapshot.totals.profile_wide_value_count, wide);
        assert_eq!(snapshot.totals.profile_source_text_bytes, 36);
        assert_eq!(snapshot.totals.profile_resource_count, 1);
        assert_eq!(snapshot.totals.profile_source_count, 1);
        assert_eq!(snapshot.totals.profile_origin_count, 0);
        assert!(transcript.complete);
        assert!(encode_hex(&transcript.bytes).contains(vector));
        assert_ne!(Some(snapshot.digest), previous_digest);
        previous_digest = Some(snapshot.digest);
        let scene = crate::ValidatedScene::from_node_scene(parts.scene);
        let source = scene.source_identities().next().expect("retained source");
        assert_eq!(
            source.locator(),
            SourceObjectLocatorRef::Structural(location)
        );
        assert_eq!(source.resource().identity(), "fixtures/source.glb");
    }
}

fn direct_source_scene(
    origins: &[SourceOriginAuthoring],
    digest: ContentDigest,
) -> NodeSceneSuccessParts {
    direct_source_scene_with_geometry(origins, digest, GeometryAuthoringBatch::empty())
}

fn direct_source_scene_with_geometry(
    origins: &[SourceOriginAuthoring],
    digest: ContentDigest,
    geometry: GeometryAuthoringBatch<'_, '_>,
) -> NodeSceneSuccessParts {
    let resource =
        ResourceIdentity::new("fixtures/direct-sources.glb").expect("direct source resource");
    let resources = [ObservedResourceAuthoring::session_opaque(
        &resource,
        SessionOpaqueReason::CallerLabel,
    )];
    let format = FormatId::new("org.baozi.fixture").expect("direct source format");
    let locators = [
        SourceObjectLocator::indexed(SourceObjectKind::Node, 7),
        SourceObjectLocator::indexed(SourceObjectKind::Node, 8),
    ];
    let display_name = SourceDisplayName::new("Mesh").expect("direct source display name");
    let sources = [
        SourceIdentityAuthoring::new(ResourceIdentityLocalId::new(0), &format, &locators[0])
            .with_display_name(&display_name)
            .with_content_digest(digest),
        SourceIdentityAuthoring::new(ResourceIdentityLocalId::new(0), &format, &locators[1]),
    ];
    let key = NamespacedName::new("test:source").expect("source metadata key");
    let metadata = [MetadataAuthoringEntry::for_source(
        SourceIdentityLocalId::new(0),
        &key,
        ExtensionValueRef::String("authored"),
    )];
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Absent,
        Presence::Absent,
    )];
    let logical_morphs = vec![
        LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[]);
        geometry.logical_meshes().len()
    ];
    let primitive_deformations = vec![
        PrimitiveDeformationAuthoring::new(Presence::Absent, &[]);
        geometry.primitives().len()
    ];
    let instance_deformations =
        vec![
            MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent);
            geometry.mesh_instances().len()
        ];
    publish_scene_input(SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        AppearanceAuthoringBatch::empty(),
        geometry,
        DeformationAuthoringBatch::new(
            &[],
            &[],
            &logical_morphs,
            &primitive_deformations,
            &instance_deformations,
        ),
        AnimationAuthoringBatch::empty(),
        ProfileAuthoringBatch::new(&resources, &sources, MetadataAuthoringBatch::new(&metadata))
            .with_source_origins(origins),
    ))
}

#[test]
fn attribute_origins_merge_between_primitive_and_instance_and_resume_after_rejected_read() {
    let mut attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &[0.0; 3],
            Presence::Absent,
        )
        .with_source_origin(SourceIdentityLocalId::new(1)),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            3,
            &[0.0, 0.0, 1.0],
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Texcoord(0),
            AttributeDomain::Vertex,
            2,
            &[0.0; 2],
            Presence::Absent,
        )
        .with_source_origin(SourceIdentityLocalId::new(0)),
        GeometryAttributeAuthoring::u32(
            AttributeSemantic::Custom(CustomAttributeSemantic::new("test:absent-tail").unwrap()),
            AttributeDomain::Vertex,
            1,
            &[7],
        ),
    ];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 4),
    )];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let origins = [
        SourceOriginAuthoring::new(ProfileOwner::MeshInstance(0), SourceIdentityLocalId::new(1)),
        SourceOriginAuthoring::new(ProfileOwner::Primitive(0), SourceIdentityLocalId::new(0)),
    ];
    let parts = direct_source_scene_with_geometry(
        &origins,
        ContentDigest::sha256([0x42; 32]),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
    );
    inspect_single_node_profile(&parts.scene, |cursor| {
        assert_eq!(cursor.count_origins_with(|| Ok::<_, ()>(())).unwrap(), 4);
        let first = cursor.next_origin(|| Ok::<_, ()>(())).unwrap().unwrap();
        assert_eq!(
            (first.owner, first.source),
            (CanonicalProfileOwner::Primitive(0), 0)
        );
        assert_eq!(
            cursor.next_origin(|| Err("attribute read denied")),
            Err("attribute read denied")
        );
        let mut reads = 0;
        for (owner, source) in [
            (
                CanonicalProfileOwner::Attribute {
                    primitive: 0,
                    local: 0,
                },
                1,
            ),
            (
                CanonicalProfileOwner::Attribute {
                    primitive: 0,
                    local: 2,
                },
                0,
            ),
            (CanonicalProfileOwner::MeshInstance(0), 1),
        ] {
            let row = cursor
                .next_origin(|| {
                    reads += 1;
                    Ok::<_, ()>(())
                })
                .unwrap()
                .unwrap();
            assert_eq!((row.owner, row.source), (owner, source));
        }
        assert_eq!(reads, 4);
        assert_eq!(
            cursor.next_origin(|| Err("tail was already exhausted")),
            Ok(None)
        );
        while matches!(
            cursor.step_resource().unwrap(),
            NodeSceneProfileStep::Item(_)
        ) {}
        while matches!(cursor.step_source().unwrap(), NodeSceneProfileStep::Item(_)) {}
        while cursor.next_metadata_entry().unwrap().is_some() {}
    });
    let snapshot = capture_node_scene(&parts.scene, snapshot_limits(8192, 64), None).unwrap();
    assert_eq!(snapshot.totals.profile_origin_count, 4);
    drop(parts);
}

#[test]
fn empty_primitive_origin_reads_remain_cancellable_and_resume_at_the_later_source() {
    fn stop_after_one_visit(visits: &mut usize) -> Result<(), &'static str> {
        *visits += 1;
        if *visits == 2 {
            Err("empty primitive read denied")
        } else {
            Ok(())
        }
    }
    let mut primitives = vec![
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 0),
        );
        129
    ];
    primitives.push(GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    ));
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(
        0,
        primitives.len() as u32,
    ))];
    let mut attributes = [GeometryAttributeAuthoring::f64(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &[-0.0, 1.0, 2.0],
    )
    .with_source_origin(SourceIdentityLocalId::new(0))];
    let parts = direct_source_scene_with_geometry(
        &[],
        ContentDigest::sha256([0x42; 32]),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
    );
    inspect_single_node_profile(&parts.scene, |cursor| {
        let mut visits = 0;
        assert_eq!(
            cursor.count_origins_with(|| stop_after_one_visit(&mut visits)),
            Err("empty primitive read denied")
        );
        assert_eq!(visits, 2);
        assert_eq!(cursor.count_origins_with(|| Ok::<_, ()>(())), Ok(1));
        visits = 0;
        assert_eq!(
            cursor.next_origin(|| stop_after_one_visit(&mut visits)),
            Err("empty primitive read denied")
        );
        assert_eq!(visits, 2);
        let origin = cursor.next_origin(|| Ok::<_, ()>(())).unwrap().unwrap();
        assert_eq!(
            origin.owner,
            CanonicalProfileOwner::Attribute {
                primitive: 129,
                local: 0,
            }
        );
        assert_eq!(origin.source, 0);
        assert_eq!(cursor.next_origin(|| Ok::<_, ()>(())), Ok(None));
        while matches!(
            cursor.step_resource().unwrap(),
            NodeSceneProfileStep::Item(_)
        ) {}
        while matches!(cursor.step_source().unwrap(), NodeSceneProfileStep::Item(_)) {}
        while cursor.next_metadata_entry().unwrap().is_some() {}
    });
}

#[test]
fn attribute_profile_sources_and_snapshots_use_canonical_primitive_rows_across_meshes() {
    let resource = ResourceIdentity::new("fixtures/primitive-local").unwrap();
    let format = FormatId::new("org.baozi.fixture").unwrap();
    let locator = SourceObjectLocator::indexed(SourceObjectKind::Accessor, 37);
    let resources = [ObservedResourceAuthoring::session_opaque(
        &resource,
        SessionOpaqueReason::CallerLabel,
    )];
    let sources = [SourceIdentityAuthoring::new(
        ResourceIdentityLocalId::new(0),
        &format,
        &locator,
    )];
    let meshes = [
        GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2)),
        GeometryLogicalMeshAuthoring::new(AuthoringRange::new(2, 1)),
    ];
    let primitives = [(0, 1), (1, 0), (1, 2)].map(|(start, count)| {
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(start, count),
        )
    });
    let positions = [0.0, -0.0, 1.0];
    let precise = [f64::from_bits(0x3ff0_0000_0000_0001)];
    let mut attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &[],
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        )
        .with_source_origin(SourceIdentityLocalId::new(0)),
        GeometryAttributeAuthoring::f64(
            AttributeSemantic::Custom(CustomAttributeSemantic::new("test:field").unwrap()),
            AttributeDomain::Vertex,
            1,
            &precise,
        )
        .with_source_origin(SourceIdentityLocalId::new(0)),
    ];
    let key = NamespacedName::new("test:field").unwrap();
    let metadata = [
        MetadataAuthoringEntry::new(
            ProfileOwner::Attribute {
                primitive: 0,
                local: 0,
            },
            &key,
            ExtensionValueRef::F64(-0.0),
        ),
        MetadataAuthoringEntry::new(
            ProfileOwner::Attribute {
                primitive: 2,
                local: 1,
            },
            &key,
            ExtensionValueRef::F64(f64::from_bits(0x3ff0_0000_0000_0001)),
        ),
    ];
    let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[]); 2];
    let primitive_deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[]); 3];
    let parts = publish_scene_input(SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        super::super::tests::single_trs_batch(),
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
        DeformationAuthoringBatch::new(&[], &[], &logical_morphs, &primitive_deformations, &[]),
        AnimationAuthoringBatch::empty(),
        ProfileAuthoringBatch::new(&resources, &sources, MetadataAuthoringBatch::new(&metadata)),
    ));
    inspect_single_node_profile(&parts.scene, |cursor| {
        assert_eq!(cursor.count_origins_with(|| Ok::<_, ()>(())).unwrap(), 2);
        for local in 0..2 {
            let row = cursor.next_origin(|| Ok::<_, ()>(())).unwrap().unwrap();
            assert_eq!(
                row.owner,
                CanonicalProfileOwner::Attribute {
                    primitive: 2,
                    local
                }
            );
            assert_eq!(row.source, 0);
        }
        assert_eq!(cursor.next_origin(|| Ok::<_, ()>(())), Ok(None));
        while matches!(
            cursor.step_resource().unwrap(),
            NodeSceneProfileStep::Item(_)
        ) {}
        while matches!(cursor.step_source().unwrap(), NodeSceneProfileStep::Item(_)) {}
        while cursor.next_metadata_entry().unwrap().is_some() {}
    });
    let (snapshot, transcript) =
        capture_node_scene_with_test_transcript(&parts.scene, snapshot_limits(16_384, 64), None)
            .unwrap();
    assert_eq!(snapshot.schema_revision, 1);
    assert!(transcript.complete);
    let encoded = encode_hex(&transcript.bytes);
    assert!(encoded.contains(concat!(
        "c9cc07ce01cf0200000000000000",
        "cacc07cd0000000000000000cb00d00ccb01d102000000cb03d100000000cb02d20000000000000000",
        "cacc07cd0100000000000000cb00d00ccb01d102000000cb03d101000000cb02d20000000000000000",
    )));
    assert!(encoded.contains(concat!(
        "cacc06cd0100000000000000cb00d00ccb01d102000000cb09d101000000",
        "cb02ce01d60a00000000000000746573743a6669656c64",
        "cb03d003cb05d20100000000000000cb06d5010000000000f03f",
    )));
    let scene = crate::ValidatedScene::from_node_scene(parts.scene);
    let primitive = scene.meshes().nth(1).unwrap().primitives().next().unwrap();
    assert_eq!(primitive.id().local(), 0);
    let field = primitive
        .attribute(
            crate::AttributeSemanticRef::Custom("test:field"),
            AttributeDomain::Vertex,
        )
        .unwrap();
    assert_eq!(
        field.metadata_owner().descriptor(),
        crate::SceneProfileOwner::Attribute {
            primitive: 2,
            local: 1
        }
    );
    assert_eq!(scene.attribute(field.id()).unwrap().id(), field.id());
    assert_eq!(
        scene
            .source_origin(field.metadata_owner())
            .unwrap()
            .unwrap()
            .index(),
        0
    );
    let first = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .positions()
        .unwrap();
    assert_eq!(scene.source_origin(first.metadata_owner()), Ok(None));
    let entries: Vec<_> = scene.metadata_entries().collect();
    assert_eq!(entries.len(), 2);
    for (entry, attribute, bits) in [
        (entries[0], first, (-0.0_f64).to_bits()),
        (entries[1], field, 0x3ff0_0000_0000_0001),
    ] {
        assert_eq!(
            entry.owner(),
            crate::MetadataOwnerRef::Entity(attribute.metadata_owner())
        );
        let crate::MetadataValueRef::F64(value) = entry.value() else {
            panic!("retained F64 metadata");
        };
        assert_eq!(value.to_bits(), bits);
    }
}

#[test]
fn direct_source_snapshot_pins_sparse_origins_and_source_metadata() {
    let mut snapshots = Vec::new();
    for (source, expected_origins) in [
        (None, "c9cc07ce00cf0000000000000000"),
        (
            Some(SourceIdentityLocalId::new(0)),
            "c9cc07ce01cf0100000000000000cacc07cd0000000000000000cb00d002cb01d101000000cb02d20000000000000000",
        ),
        (
            Some(SourceIdentityLocalId::new(1)),
            "c9cc07ce01cf0100000000000000cacc07cd0000000000000000cb00d002cb01d101000000cb02d20100000000000000",
        ),
    ] {
        let origins = source.map(|source| {
            SourceOriginAuthoring::new(ProfileOwner::Node(NodeLocalId::new(0)), source)
        });
        let parts = direct_source_scene(origins.as_slice(), ContentDigest::sha256([0x42; 32]));
        let (snapshot, transcript) =
            capture_node_scene_with_test_transcript(&parts.scene, snapshot_limits(8_192, 64), None)
                .expect("direct source snapshot");
        assert!(transcript.complete);
        assert_hex_parts(
            &transcript.bytes,
            &[
                KNOWN_SINGLE_TRS_TRANSCRIPT_PREFIX_HEX,
                EMPTY_PRE_PROFILE_DOMAINS_TRANSCRIPT_HEX,
                KNOWN_DIRECT_SOURCE_PROFILE_PREFIX_HEX,
                expected_origins,
                KNOWN_SOURCE_METADATA_TRANSCRIPT_HEX,
            ],
        );
        assert_eq!(snapshot.totals.profile_resource_count, 1);
        assert_eq!(snapshot.totals.profile_source_count, 2);
        assert_eq!(
            snapshot.totals.profile_origin_count,
            origins.as_slice().len()
        );
        assert_eq!(snapshot.totals.profile_metadata_entry_count, 1);
        assert_eq!(snapshot.totals.profile_wide_value_count, 2);
        assert_eq!(snapshot.totals.profile_source_text_bytes, 65);
        assert_eq!(snapshot.totals.profile_source_digest_bytes, 32);
        assert_eq!(snapshot.totals.profile_metadata_text_bytes, 19);
        snapshots.push(snapshot);
    }
    assert_ne!(snapshots[0].digest, snapshots[1].digest);
    assert_ne!(snapshots[1].digest, snapshots[2].digest);
    assert_eq!(snapshots[1].totals, snapshots[2].totals);
}

#[test]
fn source_content_digest_algorithm_and_bytes_are_snapshot_semantics() {
    let mut digests = Vec::new();
    for content_digest in [
        ContentDigest::sha256([0x42; 32]),
        ContentDigest::blake3([0x42; 32]),
        ContentDigest::sha256([0x43; 32]),
    ] {
        let parts = direct_source_scene(&[], content_digest);
        let snapshot = capture_node_scene(&parts.scene, snapshot_limits(0, 0), None)
            .expect("source content digest snapshot");
        assert_eq!(snapshot.totals.profile_source_digest_bytes, 32);
        digests.push(snapshot.digest);
    }
    assert_ne!(digests[0], digests[1]);
    assert_ne!(digests[0], digests[2]);
}

#[test]
fn implicit_default_sampler_flag_changes_snapshot_with_identical_state() {
    let mut snapshots = Vec::new();
    for (sampler, implicit, expected_row) in [
        (
            SamplerAuthoring::new(SamplerState::CANONICAL_DEFAULT),
            false,
            "ea00390d00000000000000003a013b013c023d003e003f00",
        ),
        (
            SamplerAuthoring::implicit_default(),
            true,
            "ea01390d00000000000000003a013b013c023d003e003f00",
        ),
    ] {
        let samplers = [sampler];
        let parts = build_scene_with_appearance_and_geometry(
            &[],
            &[],
            AppearanceAuthoringBatch::new(&[], &samplers, &[], &[], &[]),
            GeometryAuthoringBatch::empty(),
        );
        let (snapshot, transcript) =
            capture_node_scene_with_test_transcript(&parts.scene, snapshot_limits(8_192, 64), None)
                .expect("default sampler snapshot");
        assert!(transcript.complete);
        // The entire row pins the flag, sampler index, filters, and all three address modes.
        assert_eq!(
            encode_hex(&transcript.bytes).matches(expected_row).count(),
            1
        );
        assert_eq!(snapshot.totals.sampler_count, 1);
        assert_eq!(snapshot.totals.profile_resource_count, 0);
        assert_eq!(snapshot.totals.profile_source_count, 0);
        assert_eq!(snapshot.totals.profile_origin_count, 0);
        assert!(snapshot.preview.text.contains(if implicit {
            "sampler[0] implicit_default=1"
        } else {
            "sampler[0] implicit_default=0"
        }));
        let scene = crate::ValidatedScene::from_node_scene(parts.scene);
        let sampler = scene.samplers().next().expect("retained sampler");
        assert_eq!(sampler.state(), SamplerState::CANONICAL_DEFAULT);
        assert_eq!(sampler.is_implicit_default(), implicit);
        snapshots.push(snapshot);
    }
    assert_eq!(snapshots[0].totals, snapshots[1].totals);
    assert_ne!(snapshots[0].digest, snapshots[1].digest);
}

#[test]
fn profile_cursor_allows_interleaved_direct_source_facts() {
    let origins = [SourceOriginAuthoring::new(
        ProfileOwner::Node(NodeLocalId::new(0)),
        SourceIdentityLocalId::new(0),
    )];
    let parts = direct_source_scene(&origins, ContentDigest::sha256([0x42; 32]));
    inspect_single_node_profile(&parts.scene, |profile| {
        let origin = profile
            .next_origin(|| Ok::<(), std::convert::Infallible>(()))
            .unwrap()
            .expect("origin before source rows");
        assert_eq!(origin.owner, CanonicalProfileOwner::Node(1));
        assert_eq!(origin.source, 0);
        assert_eq!(
            profile
                .next_origin(|| Ok::<(), std::convert::Infallible>(()))
                .unwrap(),
            None
        );
        let metadata = profile
            .next_metadata_entry()
            .expect("source metadata read")
            .expect("metadata before source rows");
        assert_eq!(metadata.owner(), CanonicalMetadataOwner::SourceObject(0));
        assert_eq!(metadata.key(), "test:source");
        assert!(matches!(
            metadata.value(),
            NodeSceneProfileMetadataValue::String("authored")
        ));

        let NodeSceneProfileStep::Item(source) = profile.step_source().expect("source row") else {
            panic!("profile must expose its first source declaration");
        };
        assert_eq!(source.index(), 0);
        assert_eq!(source.resource(), 0);
        assert_eq!(source.display_name(), Some("Mesh"));
        assert_eq!(
            source.content_digest().expect("source digest").bytes(),
            &[0x42; 32]
        );
        let NodeSceneProfileStep::Item(resource) = profile.step_resource().expect("resource row")
        else {
            panic!("profile must expose its observed resource");
        };
        assert_eq!(resource.identity(), "fixtures/direct-sources.glb");
        let NodeSceneProfileStep::Item(source) = profile.step_source().expect("second source row")
        else {
            panic!("profile must expose its second source declaration");
        };
        assert_eq!(source.index(), 1);
        assert_eq!(source.display_name(), None);
        assert_eq!(source.content_digest(), None);
        assert!(matches!(
            profile.step_source().expect("source end"),
            NodeSceneProfileStep::End
        ));
        assert!(matches!(
            profile.step_resource().expect("resource end"),
            NodeSceneProfileStep::End
        ));
        assert!(
            profile
                .next_metadata_entry()
                .expect("metadata end")
                .is_none()
        );
    });
    drop(parts);
}

#[test]
fn profile_cursor_finish_rejects_each_unconsumed_real_table() {
    let origins = [SourceOriginAuthoring::new(
        ProfileOwner::Node(NodeLocalId::new(0)),
        SourceIdentityLocalId::new(0),
    )];
    let parts = direct_source_scene(&origins, ContentDigest::sha256([0x42; 32]));
    for incomplete_table in 0..4 {
        let view = parts.scene.semantic_view().expect("profile semantic view");
        let mut cursor = view.into_cursor().expect("profile semantic cursor");
        let mut roots = cursor.take_roots().expect("profile roots");
        assert_eq!(roots.next().expect("profile root"), Some(0));
        roots.finish().expect("complete profile roots");
        cursor
            .next_node()
            .expect("profile node read")
            .expect("profile node")
            .into_children()
            .finish()
            .expect("complete profile node children");
        let profile = cursor.profile().expect("profile cursor");
        if incomplete_table != 0 {
            assert!(matches!(
                profile.step_resource().expect("resource row"),
                NodeSceneProfileStep::Item(_)
            ));
        }
        assert!(matches!(
            profile.step_source().expect("first source row"),
            NodeSceneProfileStep::Item(_)
        ));
        if incomplete_table != 1 {
            assert!(matches!(
                profile.step_source().expect("second source row"),
                NodeSceneProfileStep::Item(_)
            ));
        }
        if incomplete_table != 2 {
            assert!(
                profile
                    .next_origin(|| Ok::<(), std::convert::Infallible>(()))
                    .unwrap()
                    .is_some()
            );
        }
        if incomplete_table != 3 {
            assert!(
                profile
                    .next_metadata_entry()
                    .expect("metadata row")
                    .is_some()
            );
        }
        assert!(
            cursor.finish().is_err(),
            "table {incomplete_table} was left unread"
        );
    }
    drop(parts);
}

fn parent(node: u32, ordinal: u32) -> Presence<NodeParent> {
    Presence::Present(NodeParent::new(NodeLocalId::new(node), ordinal))
}

fn trs(translation_x: f32) -> AuthoredTransform {
    AuthoredTransform::try_trs(
        Vec3::new(translation_x, 0.0, 0.0),
        Quat::IDENTITY,
        Vec3::new(1.0, 1.0, 1.0),
    )
    .expect("valid authored TRS")
}

fn matrix(translation_x: f32) -> AuthoredTransform {
    AuthoredTransform::try_matrix(Mat4 {
        cols: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [translation_x, 0.0, 0.0, 1.0],
        ],
    })
    .expect("valid authored matrix")
}

fn encode_hex(actual: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(actual.len().saturating_mul(2));
    for byte in actual.iter().copied() {
        encoded.push(char::from(HEX[usize::from(byte >> 4)]));
        encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    encoded
}

fn assert_hex_parts(actual: &[u8], expected: &[&str]) {
    let encoded = encode_hex(actual);
    let expected = expected.concat();
    assert_eq!(encoded, expected);
}

fn extension_schema(name: &str, version: u32) -> ExtensionSchemaId {
    ExtensionSchemaId::new(name, version).expect("canonical tangent attribute test schema")
}

fn spatial_scene_space() -> SceneSpace {
    SceneSpace {
        handedness: Handedness::Left,
        up_axis: Axis::NegativeY,
        front_axis: Axis::PositiveZ,
        unit_scale_to_meters: Some(0.01),
        front_face_winding: FrontFaceWinding::Clockwise,
        uv_origin: UvOrigin::LowerLeft,
    }
}

fn namespaced_tangent_conventions() -> TangentConventions {
    TangentConventions {
        basis: TangentBasisConvention::Namespaced {
            schema_id: extension_schema("example:tangent-basis", 2),
        },
        encoding: TangentHandednessEncoding::Namespaced {
            schema_id: extension_schema("example:tangent-sign", 3),
        },
    }
}

fn white_emission(intensity: f32) -> LightEmission {
    LightEmission::try_from_scaled_linear_srgb(Color::WHITE, intensity)
        .expect("canonical white spatial test emission")
}

fn capture_spatial_scene(
    roots: &[NodeLocalId],
    nodes: &[NodeAuthoringNode],
    scene_space: &SceneSpace,
    cameras: &[CameraProjection],
    lights: &[LightDefinition],
) -> NodeSceneSnapshot {
    let parts = build_scene_with_spatial_appearance_and_geometry(
        roots,
        nodes,
        SpatialAuthoringBatch::new(scene_space, cameras, lights),
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::empty(),
    );
    capture_node_scene(&parts.scene, snapshot_limits(16_384, 64), None)
        .expect("canonical spatial test snapshot")
}

fn capture_single_spatial_digest(
    scene_space: &SceneSpace,
    projection: CameraProjection,
    light_kind: LightKind,
    emission: LightEmission,
) -> [u8; 32] {
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Present(CameraLocalId::new(0)),
        Presence::Present(LightLocalId::new(0)),
    )];
    let cameras = [projection];
    let lights = [LightDefinition::new(
        light_kind,
        LocalAxes::STANDARD,
        emission,
    )];
    capture_spatial_scene(&roots, &nodes, scene_space, &cameras, &lights).digest
}

fn assert_digest_mutation(label: &str, baseline: [u8; 32], mutation: [u8; 32]) {
    assert_ne!(baseline, mutation, "{label} was absent from the digest");
}

fn single_root_scene(transform: AuthoredTransform) -> NodeSceneSuccessParts {
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        transform,
        Presence::Absent,
        Presence::Absent,
    )];
    build_scene(&roots, &nodes)
}

fn point_geometry_scene(positions: &[f32]) -> NodeSceneSuccessParts {
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Absent,
        Presence::Absent,
    )];
    let mut attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        positions,
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Authored(MaterialLocalId::new(0)),
        AuthoringRange::new(0, 1),
    )];
    let logical_meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let shading_model = ShadingModel::Unlit;
    let alpha_mode = AlphaMode::Opaque;
    let material_semantics =
        MaterialSemantics::new(shading_model, alpha_mode, false, MaterialFactors::empty());
    let materials =
        [
            MaterialAuthoring::try_from_semantics(AuthoringRange::new(0, 0), material_semantics)
                .unwrap(),
        ];
    build_scene_with_appearance_and_geometry(
        &roots,
        &nodes,
        AppearanceAuthoringBatch::new(&[], &[], &[], &[], &materials),
        GeometryAuthoringBatch::new(&logical_meshes, &primitives, &mut attributes, &instances),
    )
}

fn f64_custom_geometry_scene(domain: AttributeDomain, values: &[f64]) -> NodeSceneSuccessParts {
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Absent,
        Presence::Absent,
    )];
    let positions = vec![0.0_f32; values.len() * 3];
    let mut attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f64(
            AttributeSemantic::Custom(CustomAttributeSemantic::new("ply:precise").unwrap()),
            domain,
            1,
            values,
        ),
    ];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    build_scene_with_geometry(
        &roots,
        &nodes,
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
    )
}

fn named_point_geometry_scene(
    node_name: Option<&str>,
    logical_mesh_name: Option<&str>,
    material_name: Option<&str>,
) -> NodeSceneSuccessParts {
    named_point_geometry_scene_with_shading(
        node_name,
        logical_mesh_name,
        material_name,
        ShadingModel::Unlit,
    )
}

fn named_point_geometry_scene_with_shading(
    node_name: Option<&str>,
    logical_mesh_name: Option<&str>,
    material_name: Option<&str>,
    shading_model: ShadingModel,
) -> NodeSceneSuccessParts {
    let roots = [NodeLocalId::new(0)];
    let node = NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Absent,
        Presence::Absent,
    );
    let nodes = [match node_name {
        Some(name) => node.with_name(name),
        None => node,
    }];
    let positions = [0.0_f32, 0.0, 0.0];
    let mut attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &positions,
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Authored(MaterialLocalId::new(0)),
        AuthoringRange::new(0, 1),
    )];
    let logical_mesh = GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1));
    let logical_meshes = [match logical_mesh_name {
        Some(name) => logical_mesh.with_name(name),
        None => logical_mesh,
    }];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let alpha_mode = AlphaMode::Opaque;
    let material_semantics =
        MaterialSemantics::new(shading_model, alpha_mode, false, MaterialFactors::empty());
    let material =
        MaterialAuthoring::try_from_semantics(AuthoringRange::new(0, 0), material_semantics)
            .unwrap();
    let materials = [match material_name {
        Some(name) => material.with_name(name),
        None => material,
    }];

    build_scene_with_appearance_and_geometry(
        &roots,
        &nodes,
        AppearanceAuthoringBatch::new(&[], &[], &[], &[], &materials),
        GeometryAuthoringBatch::new(&logical_meshes, &primitives, &mut attributes, &instances),
    )
}

fn point_index_presence_scene(indices_present: bool) -> NodeSceneSuccessParts {
    let roots = [];
    let nodes = [];
    let positions = [0.0_f32, 0.0, 0.0];
    let empty_indices = [];
    let indices: Presence<&[u32]> = if indices_present {
        Presence::Present(&empty_indices)
    } else {
        Presence::Absent
    };
    let mut attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &positions,
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        indices,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let logical_meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    build_scene_with_geometry(
        &roots,
        &nodes,
        GeometryAuthoringBatch::new(&logical_meshes, &primitives, &mut attributes, &[]),
    )
}

fn corner_normal_scene<'input>(
    normal_values: &'input [f32],
    normal_source_indices: Presence<&'input [u32]>,
) -> NodeSceneSuccessParts {
    let roots = [];
    let nodes = [];
    let positions = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let mut attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Corner,
            3,
            normal_values,
            normal_source_indices,
        ),
    ];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    let logical_meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    build_scene_with_geometry(
        &roots,
        &nodes,
        GeometryAuthoringBatch::new(&logical_meshes, &primitives, &mut attributes, &[]),
    )
}

fn all_attribute_payload_kinds_scene() -> NodeSceneSuccessParts {
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Absent,
        Presence::Absent,
    )];
    let triangle_indices = [0_u32, 1, 2];
    let polygon_boundaries = [3_u32];
    let first_positions = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let second_positions = [0.0_f32, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0];
    let third_positions = [0.0_f32, 0.0, 2.0, 1.0, 0.0, 2.0, 0.0, 1.0, 2.0];
    let sparse_indices = [0_u32];
    let sparse_u32_values = [7_u32];
    let sparse_u32_default = [0_u32];
    let sparse_f32_values = [0.25_f32, 0.5, 0.75];
    let sparse_f32_default = [0.0_f32, 0.0, 0.0];
    let dense_u32_values = [3_u32];
    let dense_i32_values = [i32::MIN, -1, i32::MAX];
    let sparse_i32_values = [i32::MIN];
    let sparse_i32_default = [i32::MAX];
    let dense_i32_semantic =
        CustomAttributeSemantic::new("ply:dense_signed").expect("dense PLY custom semantic");
    let sparse_i32_semantic =
        CustomAttributeSemantic::new("ply:sparse_signed").expect("sparse PLY custom semantic");
    let mut attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &first_positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::sparse_u32(
            AttributeSemantic::SmoothingGroup,
            AttributeDomain::Face,
            1,
            1,
            &sparse_indices,
            &sparse_u32_values,
            &sparse_u32_default,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &second_positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::sparse_f32(
            AttributeSemantic::Color(0),
            AttributeDomain::Face,
            3,
            1,
            &sparse_indices,
            &sparse_f32_values,
            &sparse_f32_default,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &third_positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::u32(
            AttributeSemantic::SmoothingGroup,
            AttributeDomain::Face,
            1,
            &dense_u32_values,
        ),
        GeometryAttributeAuthoring::i32(
            AttributeSemantic::Custom(dense_i32_semantic),
            AttributeDomain::Vertex,
            1,
            &dense_i32_values,
        ),
        GeometryAttributeAuthoring::sparse_i32(
            AttributeSemantic::Custom(sparse_i32_semantic),
            AttributeDomain::Vertex,
            1,
            3,
            &sparse_indices,
            &sparse_i32_values,
            &sparse_i32_default,
        ),
    ];
    let primitives = [
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Present(&triangle_indices),
            crate::MaterialAssignment::Authored(MaterialLocalId::new(0)),
            AuthoringRange::new(0, 2),
        ),
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Polygons(&polygon_boundaries),
            Presence::Present(&triangle_indices),
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(2, 2),
        ),
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(4, 4),
        ),
    ];
    let logical_meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 3))];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let shading_model = ShadingModel::Unlit;
    let alpha_mode = AlphaMode::Opaque;
    let material_semantics =
        MaterialSemantics::new(shading_model, alpha_mode, false, MaterialFactors::empty());
    let materials =
        [
            MaterialAuthoring::try_from_semantics(AuthoringRange::new(0, 0), material_semantics)
                .unwrap(),
        ];
    build_scene_with_appearance_and_geometry(
        &roots,
        &nodes,
        AppearanceAuthoringBatch::new(&[], &[], &[], &[], &materials),
        GeometryAuthoringBatch::new(&logical_meshes, &primitives, &mut attributes, &instances),
    )
}

#[test]
fn known_vector_is_stable_and_human_reviewable() {
    let parts = single_root_scene(AuthoredTransform::identity_trs());

    let (snapshot, transcript) =
        capture_node_scene_with_test_transcript(&parts.scene, snapshot_limits(4_096, 64), None)
            .expect("known Scene snapshot");

    assert_eq!(snapshot.domain, "baozi.canonical-scene.snapshot");
    assert_eq!(snapshot.schema_revision, 1);
    assert_eq!(snapshot.algorithm, NodeSceneSnapshotAlgorithm::Sha256);
    assert_eq!(snapshot.digest, KNOWN_SINGLE_TRS_DIGEST);
    assert!(transcript.complete);
    assert_hex_parts(
        &transcript.bytes,
        &[
            KNOWN_SINGLE_TRS_TRANSCRIPT_PREFIX_HEX,
            EMPTY_PRE_PROFILE_DOMAINS_TRANSCRIPT_HEX,
            EMPTY_METADATA_LANES_TRANSCRIPT_HEX,
            EMPTY_PROFILE_SOURCES_AND_ORIGINS_TRANSCRIPT_HEX,
            EMPTY_PROFILE_METADATA_TRANSCRIPT_HEX,
        ],
    );
    assert_eq!(snapshot.totals.node_count, 1);
    assert_eq!(snapshot.totals.root_count, 1);
    assert_eq!(snapshot.totals.edge_count, 0);
    assert_eq!(snapshot.totals.image_count, 0);
    assert_eq!(snapshot.totals.sampler_count, 0);
    assert_eq!(snapshot.totals.texture_count, 0);
    assert_eq!(snapshot.totals.material_count, 0);
    assert_eq!(snapshot.totals.material_binding_count, 0);
    assert_eq!(snapshot.totals.logical_mesh_count, 0);
    assert_eq!(snapshot.totals.primitive_count, 0);
    assert_eq!(snapshot.totals.attribute_count, 0);
    assert_eq!(snapshot.totals.mesh_instance_count, 0);
    assert_eq!(snapshot.totals.skin_count, 0);
    assert_eq!(snapshot.totals.logical_morph_count, 0);
    assert_eq!(snapshot.totals.morph_definition_count, 0);
    assert_eq!(snapshot.totals.primitive_deformation_count, 0);
    assert_eq!(snapshot.totals.morph_target_count, 0);
    assert_eq!(snapshot.totals.morph_delta_count, 0);
    assert_eq!(snapshot.totals.deformation_mesh_instance_count, 0);
    assert_eq!(snapshot.totals.animation_clip_count, 0);
    assert_eq!(snapshot.totals.animation_channel_count, 0);
    assert_eq!(snapshot.totals.profile_resource_count, 0);
    assert_eq!(snapshot.totals.profile_source_count, 0);
    assert_eq!(snapshot.totals.profile_origin_count, 0);
    assert_eq!(snapshot.totals.profile_metadata_entry_count, 0);
    assert_eq!(snapshot.totals.transcript_bytes, 604);
    assert_eq!(snapshot.totals.work_units, 63);
    assert!(snapshot.preview.text.contains("roots(present,total=1)=[0]"));
    assert!(snapshot.preview.text.contains("transform=trs(total=10)"));
    assert!(
        snapshot
            .preview
            .text
            .contains("children(present)=[];total=0")
    );
    assert!(snapshot.preview.text.contains("geometry(present)"));
    assert!(snapshot.preview.text.contains("profile(present)"));
    assert!(!snapshot.preview.bytes_truncated);
    assert!(!snapshot.preview.items_truncated);

    drop(parts);
}

#[test]
fn node_name_publishes_as_canonical_semantics() {
    let name = "Root\nÉtage\t\"A\"\\\u{1b}";
    let parts = named_point_geometry_scene(Some(name), None, None);
    let snapshot = capture_node_scene(&parts.scene, snapshot_limits(16_384, 64), None)
        .expect("node-name snapshot");
    assert!(
        snapshot
            .preview
            .text
            .contains(r#"name=Root\nÉtage\t\"A\"\\\u{1b}"#)
    );
    assert!(!snapshot.preview.text.contains(name));
}

#[test]
fn logical_mesh_name_publishes_as_canonical_semantics() {
    let parts = named_point_geometry_scene(None, Some("Solid"), None);
    let snapshot = capture_node_scene(&parts.scene, snapshot_limits(16_384, 64), None)
        .expect("logical-mesh-name snapshot");
    assert!(snapshot.preview.text.contains("Solid"));
}

#[test]
fn material_name_publishes_as_canonical_semantics() {
    let parts = named_point_geometry_scene(None, None, Some("STL Default Material"));
    let snapshot = capture_node_scene(&parts.scene, snapshot_limits(16_384, 64), None)
        .expect("material-name snapshot");
    assert!(snapshot.preview.text.contains("STL Default Material"));
}

#[test]
fn stl_unspecified_shading_remains_unspecified_in_canonical_semantics() {
    let parts = named_point_geometry_scene_with_shading(
        None,
        None,
        Some("STL Default Material"),
        ShadingModel::Unspecified,
    );
    let unlit = named_point_geometry_scene_with_shading(
        None,
        None,
        Some("STL Default Material"),
        ShadingModel::Unlit,
    );
    let view = parts.scene.semantic_view().expect("STL semantic view");
    let mut nodes = view.into_cursor().expect("STL semantic cursor");
    let mut roots = nodes.take_roots().expect("STL roots");
    assert_eq!(roots.next().expect("STL root"), Some(0));
    roots.finish().expect("complete STL roots");
    let node = nodes.next_node().expect("STL node read").expect("STL node");
    node.into_children()
        .finish()
        .expect("complete STL children");
    let appearance = nodes.appearance().expect("STL appearance cursor");
    assert!(appearance.next_image().expect("STL image end").is_none());
    assert!(
        appearance
            .next_sampler()
            .expect("STL sampler end")
            .is_none()
    );
    assert!(
        appearance
            .next_texture()
            .expect("STL texture end")
            .is_none()
    );
    let material = appearance
        .next_material()
        .expect("STL material read")
        .expect("STL material");
    assert_eq!(material.shading_model(), &ShadingModel::Unspecified);

    let snapshot = capture_node_scene(&parts.scene, snapshot_limits(16_384, 64), None)
        .expect("STL canonical snapshot");
    let unlit_snapshot = capture_node_scene(&unlit.scene, snapshot_limits(16_384, 64), None)
        .expect("unlit comparison snapshot");
    assert!(snapshot.preview.text.contains("STL Default Material"));
    assert_digest_mutation(
        "STL unspecified shading",
        snapshot.digest,
        unlit_snapshot.digest,
    );
}

fn image_scene<'input>(
    image: ImageAuthoring<'input>,
    resources: &'input [ObservedResourceAuthoring<'input>],
) -> NodeSceneSuccessParts {
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Absent,
        Presence::Absent,
    )];
    let images = [image];
    let appearance = AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]);
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let nodes = NodeAuthoringBatch::new(Presence::Present(&roots), &nodes);
    let geometry = GeometryAuthoringBatch::empty();
    let deformation = DeformationAuthoringBatch::empty();
    let animations = AnimationAuthoringBatch::empty();
    publish_scene_input(SceneAuthoringBatch::new(
        spatial,
        nodes,
        appearance,
        geometry,
        deformation,
        animations,
        ProfileAuthoringBatch::new(resources, &[], MetadataAuthoringBatch::empty()),
    ))
}

#[test]
fn session_resource_image_publishes_only_snapshotted_bytes() {
    let first_payload = [0x89, b'P', b'N', b'G', 1];
    let second_payload = [0x89, b'P', b'N', b'G', 2];
    let (first, second, inline) = {
        let identity =
            ResourceIdentity::new("fixtures/image.png").expect("image resource identity");
        let resource =
            ObservedResourceAuthoring::session_opaque(&identity, SessionOpaqueReason::CallerLabel);
        let image =
            ImageAuthoring::session_resource(ResourceIdentityLocalId::new(0), Presence::Absent);
        let first_bytes = first_payload.to_vec();
        let first = image_scene(image, &[resource.with_snapshot_bytes(&first_bytes)]);
        let second = image_scene(image, &[resource.with_snapshot_bytes(&second_payload)]);
        let inline = image_scene(
            ImageAuthoring::encoded(&first_payload, Presence::Absent),
            &[resource],
        );
        (first, second, inline)
    };

    {
        let view = first.scene.semantic_view().expect("resource image view");
        let mut nodes = view.into_cursor().expect("resource image cursor");
        let mut roots = nodes.take_roots().expect("resource image roots");
        assert_eq!(roots.next().expect("resource image root"), Some(0));
        roots.finish().expect("complete resource image roots");
        nodes
            .next_node()
            .expect("resource image node read")
            .expect("resource image node")
            .into_children()
            .finish()
            .expect("complete resource image children");
        let appearance = nodes.appearance().expect("resource image appearance");
        let image = appearance
            .next_image()
            .expect("resource image read")
            .expect("resource image");
        assert_eq!(image.encoded_payload(), first_payload);
        assert_eq!(image.media_type(), None);
    }

    let first_snapshot = capture_node_scene(&first.scene, snapshot_limits(16_384, 64), None)
        .expect("first resource image snapshot");
    let second_snapshot = capture_node_scene(&second.scene, snapshot_limits(16_384, 64), None)
        .expect("second resource image snapshot");
    let inline_snapshot = capture_node_scene(&inline.scene, snapshot_limits(16_384, 64), None)
        .expect("inline image comparison snapshot");
    assert_eq!(first_snapshot.digest, inline_snapshot.digest);
    assert_eq!(first_snapshot.preview.text, inline_snapshot.preview.text);
    assert_eq!(first_snapshot.totals, inline_snapshot.totals);
    assert_digest_mutation(
        "session resource snapshot bytes",
        first_snapshot.digest,
        second_snapshot.digest,
    );
    assert!(first_snapshot.preview.text.contains("payload_bytes=5"));
}

#[test]
fn entity_names_are_canonical_snapshot_semantics() {
    let baseline =
        named_point_geometry_scene(Some("Root"), Some("Solid"), Some("STL Default Material"));
    let node_mutation = named_point_geometry_scene(
        Some("Renamed Root"),
        Some("Solid"),
        Some("STL Default Material"),
    );
    let mesh_mutation = named_point_geometry_scene(
        Some("Root"),
        Some("Renamed Solid"),
        Some("STL Default Material"),
    );
    let material_mutation =
        named_point_geometry_scene(Some("Root"), Some("Solid"), Some("Renamed Material"));

    let baseline = capture_node_scene(&baseline.scene, snapshot_limits(16_384, 64), None)
        .expect("named canonical Scene snapshot");
    let node_mutation = capture_node_scene(&node_mutation.scene, snapshot_limits(16_384, 64), None)
        .expect("node-name mutation snapshot");
    let mesh_mutation = capture_node_scene(&mesh_mutation.scene, snapshot_limits(16_384, 64), None)
        .expect("logical-mesh-name mutation snapshot");
    let material_mutation =
        capture_node_scene(&material_mutation.scene, snapshot_limits(16_384, 64), None)
            .expect("material-name mutation snapshot");

    assert!(baseline.preview.text.contains("Root"));
    assert!(baseline.preview.text.contains("Solid"));
    assert!(baseline.preview.text.contains("STL Default Material"));
    assert_digest_mutation("node name", baseline.digest, node_mutation.digest);
    assert_digest_mutation("logical mesh name", baseline.digest, mesh_mutation.digest);
    assert_digest_mutation("material name", baseline.digest, material_mutation.digest);
}

#[test]
fn generic_metadata_round_trips_every_value_kind_without_source_origins() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Absent,
        Presence::Absent,
    )];
    let keys = [
        "test:a_bool",
        "test:b_i64",
        "test:c_u64",
        "test:d_f64",
        "test:e_string",
        "test:f_bytes",
        "test:g_vec2",
        "test:h_vec3",
        "test:i_vec4",
        "test:j_color",
        "test:k_mat4",
        "test:l_dense_empty",
    ]
    .map(|key| NamespacedName::new(key).expect("canonical metadata key"));
    let media_type =
        ExtensionMediaType::new("application/octet-stream").expect("canonical metadata media type");
    let byte_payload = [0_u8, 1, 2, 255];
    let empty_vec3 = [];
    let metadata = [
        MetadataAuthoringEntry::new(ProfileOwner::Scene, &keys[0], ExtensionValueRef::Bool(true)),
        MetadataAuthoringEntry::new(ProfileOwner::Scene, &keys[1], ExtensionValueRef::I64(-7)),
        MetadataAuthoringEntry::new(ProfileOwner::Scene, &keys[2], ExtensionValueRef::U64(9)),
        MetadataAuthoringEntry::new(ProfileOwner::Scene, &keys[3], ExtensionValueRef::F64(2.5)),
        MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &keys[4],
            ExtensionValueRef::String("metadata"),
        ),
        MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &keys[5],
            ExtensionValueRef::Bytes {
                media_type: &media_type,
                payload: &byte_payload,
            },
        ),
        MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &keys[6],
            ExtensionValueRef::Vec2(Vec2::new(1.0, 2.0)),
        ),
        MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &keys[7],
            ExtensionValueRef::Vec3(Vec3::new(3.0, 4.0, 5.0)),
        ),
        MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &keys[8],
            ExtensionValueRef::Vec4(Vec4::new(6.0, 7.0, 8.0, 9.0)),
        ),
        MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &keys[9],
            ExtensionValueRef::Color(Color::linear_rgba(0.1, 0.2, 0.3, 0.4)),
        ),
        MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &keys[10],
            ExtensionValueRef::Mat4(Mat4::IDENTITY),
        ),
        MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &keys[11],
            ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec3(&empty_vec3)),
        ),
    ];
    let parts = build_scene_with_metadata(&roots, &nodes, MetadataAuthoringBatch::new(&metadata));

    inspect_single_node_profile(&parts.scene, |profile| {
        assert!(matches!(
            profile.step_resource().expect("resource end"),
            NodeSceneProfileStep::End
        ));
        assert!(matches!(
            profile.step_source().expect("source end"),
            NodeSceneProfileStep::End
        ));
        assert_eq!(
            profile
                .next_origin(|| Ok::<(), std::convert::Infallible>(()))
                .unwrap(),
            None
        );

        for (index, key) in keys.iter().enumerate() {
            let entry = profile
                .next_metadata_entry()
                .expect("metadata entry read")
                .expect("metadata entry");
            assert_eq!(
                entry.owner(),
                CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene)
            );
            assert_eq!(entry.key(), key.as_str());
            match (index, entry.value()) {
                (0, NodeSceneProfileMetadataValue::Bool(value)) => assert!(value),
                (1, NodeSceneProfileMetadataValue::I64(value)) => assert_eq!(value, -7),
                (2, NodeSceneProfileMetadataValue::U64(value)) => assert_eq!(value, 9),
                (3, NodeSceneProfileMetadataValue::F64(value)) => assert_eq!(value, 2.5),
                (4, NodeSceneProfileMetadataValue::String(value)) => {
                    assert_eq!(value, "metadata");
                }
                (
                    5,
                    NodeSceneProfileMetadataValue::Bytes {
                        media_type,
                        payload,
                    },
                ) => {
                    assert_eq!(media_type, "application/octet-stream");
                    assert_eq!(payload, &byte_payload);
                }
                (6, NodeSceneProfileMetadataValue::Vec2(values)) => {
                    assert_eq!(values, &[1.0, 2.0]);
                }
                (7, NodeSceneProfileMetadataValue::Vec3(values)) => {
                    assert_eq!(values, &[3.0, 4.0, 5.0]);
                }
                (8, NodeSceneProfileMetadataValue::Vec4(values)) => {
                    assert_eq!(values, &[6.0, 7.0, 8.0, 9.0]);
                }
                (9, NodeSceneProfileMetadataValue::Color(values)) => {
                    assert_eq!(values, &[0.1, 0.2, 0.3, 0.4]);
                }
                (10, NodeSceneProfileMetadataValue::Mat4(values)) => {
                    assert_eq!(
                        values,
                        &[
                            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0,
                            0.0, 1.0,
                        ]
                    );
                }
                (
                    11,
                    NodeSceneProfileMetadataValue::DenseArray {
                        element_kind,
                        logical_element_count,
                        values: NodeSceneProfileMetadataArray::F32(values),
                    },
                ) => {
                    assert_eq!(element_kind, NodeSceneProfileMetadataArrayKind::Vec3);
                    assert_eq!(logical_element_count, 0);
                    assert!(values.is_empty());
                }
                _ => panic!("metadata value kind or canonical ordering changed at {index}"),
            }
        }
        assert!(
            profile
                .next_metadata_entry()
                .expect("metadata entry end")
                .is_none()
        );
    });

    let (snapshot, transcript) =
        capture_node_scene_with_test_transcript(&parts.scene, snapshot_limits(16_384, 128), None)
            .expect("metadata snapshot");
    assert!(transcript.complete);
    assert_eq!(snapshot.totals.profile_metadata_entry_count, metadata.len());
    assert_eq!(snapshot.digest, KNOWN_GENERIC_METADATA_DIGEST);
    assert_hex_parts(
        &transcript.bytes,
        &[
            KNOWN_SINGLE_TRS_TRANSCRIPT_PREFIX_HEX,
            EMPTY_PRE_PROFILE_DOMAINS_TRANSCRIPT_HEX,
            KNOWN_GENERIC_METADATA_LANES_TRANSCRIPT_HEX,
            EMPTY_PROFILE_SOURCES_AND_ORIGINS_TRANSCRIPT_HEX,
            KNOWN_GENERIC_METADATA_TRANSCRIPT_HEX,
        ],
    );
    assert_eq!(snapshot.totals.transcript_bytes, 1_699);
    assert!(
        snapshot
            .preview
            .text
            .contains("profile_metadata(present,total=12)")
    );
    assert!(!snapshot.preview.bytes_truncated);
    assert!(!snapshot.preview.items_truncated);

    drop(parts);
}

#[test]
fn spatial_known_vector_pins_scene_space_cameras_lights_and_attachments() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Present(CameraLocalId::new(0)),
        Presence::Present(LightLocalId::new(0)),
    )];
    let scene_space = spatial_scene_space();
    let projection =
        CameraProjection::perspective(LocalAxes::STANDARD, 1.0, Some(1.5), 0.1, Some(100.0))
            .expect("spatial known-vector camera");
    let cameras = [projection];
    let light_kind =
        LightKind::spot(Some(50.0), 0.25, 0.75).expect("spatial known-vector spot light");
    let emission = white_emission(10.0);
    let lights = [LightDefinition::new(
        light_kind,
        LocalAxes::STANDARD,
        emission,
    )];
    let parts = build_scene_with_spatial_appearance_and_geometry(
        &roots,
        &nodes,
        SpatialAuthoringBatch::new(&scene_space, &cameras, &lights),
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::empty(),
    );

    let view = parts.scene.semantic_view().expect("spatial semantic view");
    assert_eq!(
        view.scene_space().expect("SceneSpace view").up_axis(),
        Axis::NegativeY
    );
    assert_eq!(
        view.camera_at(0)
            .expect("camera view")
            .expect("camera zero")
            .projection(),
        projection
    );
    assert_eq!(
        view.light_at(0)
            .expect("light view")
            .expect("light zero")
            .definition()
            .kind(),
        light_kind
    );
    let mut cursor = view.into_cursor().expect("spatial node cursor");
    let mut root_cursor = cursor.take_roots().expect("spatial roots");
    assert_eq!(root_cursor.next().expect("spatial root"), Some(0));
    assert_eq!(root_cursor.next().expect("spatial root end"), None);
    root_cursor.finish().expect("complete spatial root scan");
    let node = cursor
        .next_node()
        .expect("spatial node")
        .expect("source node zero");
    assert_eq!(node.camera(), Some(0));
    assert_eq!(node.light(), Some(0));

    let (snapshot, transcript) =
        capture_node_scene_with_test_transcript(&parts.scene, snapshot_limits(16_384, 64), None)
            .expect("spatial known-vector snapshot");
    assert_eq!(snapshot.digest, KNOWN_SPATIAL_DIGEST);
    assert!(transcript.complete);
    assert_hex_parts(
        &transcript.bytes,
        &[
            KNOWN_SPATIAL_TRANSCRIPT_PREFIX_HEX,
            EMPTY_PRE_PROFILE_DOMAINS_TRANSCRIPT_HEX,
            EMPTY_METADATA_LANES_TRANSCRIPT_HEX,
            EMPTY_PROFILE_SOURCES_AND_ORIGINS_TRANSCRIPT_HEX,
            EMPTY_PROFILE_METADATA_TRANSCRIPT_HEX,
        ],
    );
    assert_eq!(snapshot.totals.transcript_bytes, 759);
    assert_eq!(snapshot.totals.work_units, 82);
    assert_eq!(snapshot.totals.camera_count, 1);
    assert_eq!(snapshot.totals.light_count, 1);
    assert_eq!(snapshot.totals.camera_attachment_count, 1);
    assert_eq!(snapshot.totals.light_attachment_count, 1);
    assert!(snapshot.preview.text.contains(concat!(
        "scene_space handedness=left up_axis=negative_y front_axis=positive_z ",
        "unit_scale_to_meters_bits=0x3f847ae147ae147b ",
        "front_face_winding=clockwise uv_origin=lower_left\n",
    )));
    assert!(snapshot.preview.text.contains(concat!(
        "camera[0] right_axis=positive_x up_axis=positive_y forward_axis=negative_z ",
        "projection=perspective vertical_fov=0x3ff0000000000000 ",
        "aspect_ratio=0x3ff8000000000000 near_plane=0x3fb999999999999a ",
        "far_plane=0x4059000000000000",
    )));
    assert!(snapshot.preview.text.contains(concat!(
        "light[0] right_axis=positive_x up_axis=positive_y forward_axis=negative_z ",
        "kind=spot range=0x42480000 inner_cone=0x3e800000 ",
        "outer_cone=0x3f400000 tint_r=0x3f800000 tint_g=0x3f800000 ",
        "tint_b=0x3f800000 intensity=0x41200000",
    )));
    assert!(snapshot.preview.text.contains("camera=0 light=0"));
    assert!(!snapshot.preview.bytes_truncated);
    assert!(!snapshot.preview.items_truncated);
}

#[test]
fn scene_space_field_mutation_vectors_are_digest_visible() {
    let baseline = spatial_scene_space();
    let projection =
        CameraProjection::perspective(LocalAxes::STANDARD, 1.0, Some(1.5), 0.1, Some(100.0))
            .expect("SceneSpace mutation camera");
    let light_kind = LightKind::spot(Some(50.0), 0.25, 0.75).expect("SceneSpace mutation light");
    let emission = white_emission(10.0);
    let digest = |scene_space: &SceneSpace| {
        capture_single_spatial_digest(scene_space, projection, light_kind, emission)
    };
    let baseline_digest = digest(&baseline);
    let mutations = [
        (
            "SceneSpace handedness",
            SceneSpace {
                handedness: Handedness::Right,
                ..baseline.clone()
            },
        ),
        (
            "SceneSpace up axis",
            SceneSpace {
                up_axis: Axis::PositiveX,
                ..baseline.clone()
            },
        ),
        (
            "SceneSpace front axis",
            SceneSpace {
                front_axis: Axis::NegativeX,
                ..baseline.clone()
            },
        ),
        (
            "SceneSpace unit-scale bits",
            SceneSpace {
                unit_scale_to_meters: Some(0.02),
                ..baseline.clone()
            },
        ),
        (
            "SceneSpace unit-scale presence",
            SceneSpace {
                unit_scale_to_meters: None,
                ..baseline.clone()
            },
        ),
        (
            "SceneSpace front-face winding",
            SceneSpace {
                front_face_winding: FrontFaceWinding::CounterClockwise,
                ..baseline.clone()
            },
        ),
        (
            "SceneSpace UV origin",
            SceneSpace {
                uv_origin: UvOrigin::UpperLeft,
                ..baseline.clone()
            },
        ),
    ];

    for (label, mutation) in mutations {
        assert_digest_mutation(label, baseline_digest, digest(&mutation));
    }
}

#[test]
fn tangent_attribute_convention_mutation_vectors_are_digest_visible() {
    let baseline = namespaced_tangent_conventions();
    let positions = [0.0_f32, 0.0, 0.0];
    let tangents = [1.0_f32, 0.0, 0.0, 1.0];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    let snapshot = |conventions: &TangentConventions| {
        let mut attributes = [
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &positions,
                Presence::Absent,
            ),
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Tangent,
                AttributeDomain::Vertex,
                4,
                &tangents,
                Presence::Absent,
            )
            .with_tangent_conventions(conventions.clone()),
        ];
        let parts = build_scene_with_geometry(
            &[],
            &[],
            GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
        );
        capture_node_scene_with_test_transcript(&parts.scene, snapshot_limits(16_384, 64), None)
            .expect("tangent attribute convention snapshot")
    };
    let (baseline_snapshot, baseline_transcript) = snapshot(&baseline);
    assert!(baseline_transcript.complete);
    assert_eq!(
        encode_hex(&baseline_transcript.bytes)
            .matches(KNOWN_NAMESPACED_TANGENT_ATTRIBUTE_TRANSCRIPT_HEX)
            .count(),
        1,
    );
    assert_eq!(baseline_snapshot.totals.attribute_count, 2);
    assert_eq!(baseline_snapshot.totals.tangent_schema_name_bytes, 41);
    assert_eq!(baseline_snapshot.totals.attribute_semantic_name_bytes, 0);
    assert!(
        baseline_snapshot
            .preview
            .text
            .contains("example:tangent-basis")
    );
    assert!(
        baseline_snapshot
            .preview
            .text
            .contains("example:tangent-sign")
    );
    let mutations = [
        (
            "tangent-basis schema name",
            TangentConventions {
                basis: TangentBasisConvention::Namespaced {
                    schema_id: extension_schema("example:tangent-basis-v2", 2),
                },
                ..baseline.clone()
            },
        ),
        (
            "tangent-basis schema version",
            TangentConventions {
                basis: TangentBasisConvention::Namespaced {
                    schema_id: extension_schema("example:tangent-basis", 4),
                },
                ..baseline.clone()
            },
        ),
        (
            "tangent-encoding schema name",
            TangentConventions {
                encoding: TangentHandednessEncoding::Namespaced {
                    schema_id: extension_schema("example:tangent-sign-v2", 3),
                },
                ..baseline.clone()
            },
        ),
        (
            "tangent-encoding schema version",
            TangentConventions {
                encoding: TangentHandednessEncoding::Namespaced {
                    schema_id: extension_schema("example:tangent-sign", 5),
                },
                ..baseline.clone()
            },
        ),
    ];

    for (label, mutation) in mutations {
        assert_digest_mutation(
            label,
            baseline_snapshot.digest,
            snapshot(&mutation).0.digest,
        );
    }

    let basis_category_baseline = TangentConventions {
        encoding: TangentHandednessEncoding::SignInW,
        ..baseline.clone()
    };
    let basis_category_mutation = TangentConventions {
        basis: TangentBasisConvention::MikkTspace,
        ..basis_category_baseline.clone()
    };
    assert_digest_mutation(
        "tangent-basis category",
        snapshot(&basis_category_baseline).0.digest,
        snapshot(&basis_category_mutation).0.digest,
    );
    let encoding_category_mutation = TangentConventions {
        encoding: TangentHandednessEncoding::SignInW,
        ..baseline.clone()
    };
    assert_digest_mutation(
        "tangent-handedness encoding category",
        baseline_snapshot.digest,
        snapshot(&encoding_category_mutation).0.digest,
    );
}

#[test]
fn camera_and_light_field_mutation_vectors_are_digest_visible() {
    let scene_space = spatial_scene_space();
    let baseline_projection =
        CameraProjection::perspective(LocalAxes::STANDARD, 1.0, Some(1.5), 0.1, Some(100.0))
            .expect("camera mutation baseline");
    let baseline_kind = LightKind::spot(Some(50.0), 0.25, 0.75).expect("light mutation baseline");
    let baseline_emission = white_emission(10.0);
    let camera_digest = |projection| {
        capture_single_spatial_digest(&scene_space, projection, baseline_kind, baseline_emission)
    };
    let camera_baseline_digest = camera_digest(baseline_projection);
    let axis_mutations = [
        (
            "right axis",
            LocalAxes::try_new(Axis::NegativeX, Axis::PositiveY, Axis::NegativeZ).unwrap(),
        ),
        (
            "up axis",
            LocalAxes::try_new(Axis::PositiveX, Axis::NegativeY, Axis::NegativeZ).unwrap(),
        ),
        (
            "forward axis",
            LocalAxes::try_new(Axis::PositiveX, Axis::PositiveY, Axis::PositiveZ).unwrap(),
        ),
    ];
    for (label, axes) in axis_mutations {
        let projection = CameraProjection::perspective(axes, 1.0, Some(1.5), 0.1, Some(100.0))
            .expect("camera-axis mutation keeps projection parameters unchanged");
        assert_digest_mutation(label, camera_baseline_digest, camera_digest(projection));
    }
    let adjacent_far = 100.0_f64.next_up();
    assert_eq!(adjacent_far as f32, 100.0);
    let camera_mutations = [
        (
            "camera projection kind",
            CameraProjection::orthographic(LocalAxes::STANDARD, 1.0, 1.5, 0.1, 100.0)
                .expect("orthographic projection-kind mutation"),
        ),
        (
            "camera vertical field of view",
            CameraProjection::perspective(LocalAxes::STANDARD, 1.1, Some(1.5), 0.1, Some(100.0))
                .expect("vertical-field-of-view mutation"),
        ),
        (
            "camera aspect-ratio bits",
            CameraProjection::perspective(LocalAxes::STANDARD, 1.0, Some(1.6), 0.1, Some(100.0))
                .expect("aspect-ratio bits mutation"),
        ),
        (
            "camera aspect-ratio presence",
            CameraProjection::perspective(LocalAxes::STANDARD, 1.0, None, 0.1, Some(100.0))
                .expect("aspect-ratio presence mutation"),
        ),
        (
            "camera near plane",
            CameraProjection::perspective(LocalAxes::STANDARD, 1.0, Some(1.5), 0.2, Some(100.0))
                .expect("near-plane mutation"),
        ),
        (
            "camera far-plane bits",
            CameraProjection::perspective(
                LocalAxes::STANDARD,
                1.0,
                Some(1.5),
                0.1,
                Some(adjacent_far),
            )
            .expect("far-plane bits mutation"),
        ),
        (
            "camera far-plane presence",
            CameraProjection::perspective(LocalAxes::STANDARD, 1.0, Some(1.5), 0.1, None)
                .expect("far-plane presence mutation"),
        ),
    ];
    for (label, mutation) in camera_mutations {
        assert_digest_mutation(label, camera_baseline_digest, camera_digest(mutation));
    }

    let orthographic = CameraProjection::orthographic(LocalAxes::STANDARD, 2.0, 3.0, 0.0, 100.0)
        .expect("orthographic preview camera");
    let orthographic_baseline_digest = camera_digest(orthographic);
    for (label, axes) in axis_mutations {
        let projection = CameraProjection::orthographic(axes, 2.0, 3.0, 0.0, 100.0)
            .expect("camera-axis mutation keeps orthographic parameters unchanged");
        assert_digest_mutation(
            label,
            orthographic_baseline_digest,
            camera_digest(projection),
        );
    }
    for (label, mutation) in [
        (
            "camera horizontal half extent",
            CameraProjection::orthographic(LocalAxes::STANDARD, 2.5, 3.0, 0.0, 100.0)
                .expect("horizontal-half-extent mutation"),
        ),
        (
            "camera vertical half extent",
            CameraProjection::orthographic(LocalAxes::STANDARD, 2.0, 3.5, 0.0, 100.0)
                .expect("vertical-half-extent mutation"),
        ),
        (
            "orthographic camera near plane",
            CameraProjection::orthographic(LocalAxes::STANDARD, 2.0, 3.0, 0.1, 100.0)
                .expect("orthographic near-plane mutation"),
        ),
        (
            "orthographic camera far plane",
            CameraProjection::orthographic(LocalAxes::STANDARD, 2.0, 3.0, 0.0, adjacent_far)
                .expect("orthographic far-plane mutation"),
        ),
    ] {
        assert_digest_mutation(label, orthographic_baseline_digest, camera_digest(mutation));
    }
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Present(CameraLocalId::new(0)),
        Presence::Present(LightLocalId::new(0)),
    )];
    let cameras = [orthographic];
    let lights = [LightDefinition::new(
        baseline_kind,
        LocalAxes::STANDARD,
        baseline_emission,
    )];
    let orthographic_snapshot =
        capture_spatial_scene(&roots, &nodes, &scene_space, &cameras, &lights);
    assert!(orthographic_snapshot.preview.text.contains(concat!(
        "camera[0] right_axis=positive_x up_axis=positive_y forward_axis=negative_z ",
        "projection=orthographic horizontal_half_extent=0x4000000000000000 ",
        "vertical_half_extent=0x4008000000000000 near_plane=0x0000000000000000 ",
        "far_plane=0x4059000000000000",
    )));

    let light_digest = |kind, emission| {
        capture_single_spatial_digest(&scene_space, baseline_projection, kind, emission)
    };
    let light_baseline_digest = light_digest(baseline_kind, baseline_emission);
    let cameras = [baseline_projection];
    for (label, axes) in axis_mutations {
        let lights = [LightDefinition::new(baseline_kind, axes, baseline_emission)];
        let snapshot = capture_spatial_scene(&roots, &nodes, &scene_space, &cameras, &lights);
        assert_digest_mutation(label, light_baseline_digest, snapshot.digest);
    }
    for (label, mutation) in [
        (
            "light range bits",
            LightKind::spot(Some(51.0), 0.25, 0.75).expect("light range-bits mutation"),
        ),
        (
            "light range presence",
            LightKind::spot(None, 0.25, 0.75).expect("light range-presence mutation"),
        ),
        (
            "light inner cone",
            LightKind::spot(Some(50.0), 0.3, 0.75).expect("light inner-cone mutation"),
        ),
        (
            "light outer cone",
            LightKind::spot(Some(50.0), 0.25, 0.8).expect("light outer-cone mutation"),
        ),
    ] {
        assert_digest_mutation(
            label,
            light_baseline_digest,
            light_digest(mutation, baseline_emission),
        );
    }
    assert_digest_mutation(
        "light kind category",
        light_digest(LightKind::directional(), baseline_emission),
        light_digest(
            LightKind::point(None).expect("point category mutation"),
            baseline_emission,
        ),
    );

    let tinted_emission = LightEmission::try_from_scaled_linear_srgb(
        Color::linear_rgba(2.0, 1.0, 0.5, 1.0),
        f32::from_bits(0x4107_ff21),
    )
    .expect("isolated light-tint mutation");
    assert_eq!(
        tinted_emission.intensity().to_bits(),
        baseline_emission.intensity().to_bits(),
        "tint vector must hold canonical intensity constant",
    );
    assert_ne!(tinted_emission.tint(), baseline_emission.tint());
    assert_digest_mutation(
        "light tint",
        light_baseline_digest,
        light_digest(baseline_kind, tinted_emission),
    );

    let stronger_emission = white_emission(11.0);
    assert_eq!(stronger_emission.tint(), baseline_emission.tint());
    assert_digest_mutation(
        "light intensity",
        light_baseline_digest,
        light_digest(baseline_kind, stronger_emission),
    );
}

#[test]
fn spatial_attachment_presence_and_reference_mutations_are_digest_visible() {
    let scene_space = spatial_scene_space();
    let projection =
        CameraProjection::perspective(LocalAxes::STANDARD, 1.0, Some(1.5), 0.1, Some(100.0))
            .expect("attachment mutation camera");
    let light_kind = LightKind::spot(Some(50.0), 0.25, 0.75).expect("attachment mutation light");
    let emission = white_emission(10.0);
    let roots = [NodeLocalId::new(0), NodeLocalId::new(1)];
    let cameras = [projection];
    let lights = [LightDefinition::new(
        light_kind,
        LocalAxes::STANDARD,
        emission,
    )];
    let both_attached = [
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Present(CameraLocalId::new(0)),
            Presence::Present(LightLocalId::new(0)),
        ),
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Present(CameraLocalId::new(0)),
            Presence::Present(LightLocalId::new(0)),
        ),
    ];
    let presence_baseline =
        capture_spatial_scene(&roots, &both_attached, &scene_space, &cameras, &lights).digest;
    let camera_absent = [
        both_attached[0],
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Present(LightLocalId::new(0)),
        ),
    ];
    assert_digest_mutation(
        "camera attachment presence",
        presence_baseline,
        capture_spatial_scene(&roots, &camera_absent, &scene_space, &cameras, &lights).digest,
    );
    let light_absent = [
        both_attached[0],
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Present(CameraLocalId::new(0)),
            Presence::Absent,
        ),
    ];
    assert_digest_mutation(
        "light attachment presence",
        presence_baseline,
        capture_spatial_scene(&roots, &light_absent, &scene_space, &cameras, &lights).digest,
    );

    let two_cameras = [projection, projection];
    let two_lights = [
        LightDefinition::new(light_kind, LocalAxes::STANDARD, emission),
        LightDefinition::new(light_kind, LocalAxes::STANDARD, emission),
    ];
    let reference_baseline_nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Present(CameraLocalId::new(0)),
            Presence::Present(LightLocalId::new(0)),
        ),
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Present(CameraLocalId::new(1)),
            Presence::Present(LightLocalId::new(1)),
        ),
    ];
    let reference_baseline = capture_spatial_scene(
        &roots,
        &reference_baseline_nodes,
        &scene_space,
        &two_cameras,
        &two_lights,
    )
    .digest;
    let swapped_camera_references = [
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Present(CameraLocalId::new(1)),
            Presence::Present(LightLocalId::new(0)),
        ),
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Present(CameraLocalId::new(0)),
            Presence::Present(LightLocalId::new(1)),
        ),
    ];
    assert_digest_mutation(
        "camera attachment reference",
        reference_baseline,
        capture_spatial_scene(
            &roots,
            &swapped_camera_references,
            &scene_space,
            &two_cameras,
            &two_lights,
        )
        .digest,
    );
    let swapped_light_references = [
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Present(CameraLocalId::new(0)),
            Presence::Present(LightLocalId::new(1)),
        ),
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Present(CameraLocalId::new(1)),
            Presence::Present(LightLocalId::new(0)),
        ),
    ];
    assert_digest_mutation(
        "light attachment reference",
        reference_baseline,
        capture_spatial_scene(
            &roots,
            &swapped_light_references,
            &scene_space,
            &two_cameras,
            &two_lights,
        )
        .digest,
    );
}

#[test]
fn matrix_and_child_known_vector_pins_node_framing_and_empty_domains() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            matrix(4.0),
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(parent(0, 0), trs(8.0), Presence::Absent, Presence::Absent),
    ];
    let parts = build_scene(&roots, &nodes);

    let (snapshot, transcript) =
        capture_node_scene_with_test_transcript(&parts.scene, snapshot_limits(8_192, 64), None)
            .expect("matrix-child known Scene snapshot");

    assert_eq!(snapshot.digest, KNOWN_MATRIX_CHILD_DIGEST);
    assert!(transcript.complete);
    assert_hex_parts(
        &transcript.bytes,
        &[
            KNOWN_MATRIX_CHILD_TRANSCRIPT_PREFIX_HEX,
            EMPTY_PRE_PROFILE_DOMAINS_TRANSCRIPT_HEX,
            EMPTY_METADATA_LANES_TRANSCRIPT_HEX,
            EMPTY_PROFILE_SOURCES_AND_ORIGINS_TRANSCRIPT_HEX,
            EMPTY_PROFILE_METADATA_TRANSCRIPT_HEX,
        ],
    );
    assert_eq!(snapshot.totals.node_count, 2);
    assert_eq!(snapshot.totals.root_count, 1);
    assert_eq!(snapshot.totals.edge_count, 1);
    assert_eq!(snapshot.totals.transcript_bytes, 736);
    assert_eq!(snapshot.totals.work_units, 85);
}

#[test]
fn point_geometry_known_vector_pins_complete_scene_framing() {
    let positions = [1.0_f32, 2.0, 3.0];
    let parts = point_geometry_scene(&positions);

    let (snapshot, transcript) =
        capture_node_scene_with_test_transcript(&parts.scene, snapshot_limits(8_192, 64), None)
            .expect("point-geometry known Scene snapshot");

    assert_eq!(snapshot.digest, KNOWN_POINT_GEOMETRY_DIGEST);
    assert!(transcript.complete);
    assert_hex_parts(
        &transcript.bytes,
        &[
            KNOWN_POINT_GEOMETRY_TRANSCRIPT_HEX,
            EMPTY_METADATA_LANES_TRANSCRIPT_HEX,
            EMPTY_PROFILE_SOURCES_AND_ORIGINS_TRANSCRIPT_HEX,
            EMPTY_PROFILE_METADATA_TRANSCRIPT_HEX,
        ],
    );
    assert_eq!(snapshot.totals.node_count, 1);
    assert_eq!(snapshot.totals.material_count, 1);
    assert_eq!(snapshot.totals.logical_mesh_count, 1);
    assert_eq!(snapshot.totals.primitive_count, 1);
    assert_eq!(snapshot.totals.attribute_count, 1);
    assert_eq!(snapshot.totals.mesh_instance_count, 1);
    assert_eq!(snapshot.totals.logical_morph_count, 1);
    assert_eq!(snapshot.totals.primitive_deformation_count, 1);
    assert_eq!(snapshot.totals.deformation_mesh_instance_count, 1);
    assert_eq!(snapshot.totals.skin_count, 0);
    assert_eq!(snapshot.totals.morph_definition_count, 0);
    assert_eq!(snapshot.totals.morph_target_count, 0);
    assert_eq!(snapshot.totals.morph_delta_count, 0);
    assert_eq!(snapshot.totals.polygon_boundary_count, 0);
    assert_eq!(snapshot.totals.primitive_index_count, 0);
    assert_eq!(snapshot.totals.sparse_index_count, 0);
    assert_eq!(snapshot.totals.canonical_scalar_count, 3);
    assert_eq!(snapshot.totals.f32_scalar_count, 3);
    assert_eq!(snapshot.totals.u32_scalar_count, 0);
    assert_eq!(snapshot.totals.transcript_bytes, 1_229);
    assert_eq!(snapshot.totals.work_units, 121);
    assert!(snapshot.preview.text.contains("material[0]"));
    assert!(
        snapshot
            .preview
            .text
            .contains("primitive[0] topology=points")
    );
    assert!(snapshot.preview.text.contains("values(present,total=3)"));
    assert!(
        snapshot
            .preview
            .text
            .contains("mesh_instance[0] owner_node=0")
    );
}

#[test]
fn f64_custom_geometry_retains_exact_bits_in_every_primitive_domain() {
    use crate::canonical_scene::store::construction::node_scene::semantic::{
        NodeSceneGeometryAttributePayload, NodeSceneGeometryScalarKind,
    };

    for domain in [
        AttributeDomain::Vertex,
        AttributeDomain::Corner,
        AttributeDomain::Face,
    ] {
        let mut authored = [16_777_217.0_f64, f64::MAX, -0.0, f64::from_bits(1)];
        let parts = f64_custom_geometry_scene(domain, &authored);
        authored.fill(42.0);

        let view = parts.scene.semantic_view().expect("F64 semantic view");
        let mut scene_cursor = view.into_cursor().expect("F64 scene cursor");
        let mut roots = scene_cursor.take_roots().expect("F64 scene roots");
        while roots.next().expect("root").is_some() {}
        roots.finish().expect("complete root traversal");
        while let Some(node) = scene_cursor.next_node().expect("node") {
            let mut children = node.into_children();
            while children.next().expect("child").is_some() {}
            children.finish().expect("complete child traversal");
        }
        let geometry = scene_cursor.geometry().expect("F64 geometry cursor");
        while geometry
            .next_logical_mesh()
            .expect("logical mesh")
            .is_some()
        {}
        while geometry.next_primitive().expect("primitive").is_some() {}
        let position = geometry
            .next_attribute::<NodeSceneSemanticError>(|| Ok(()))
            .expect("position")
            .unwrap();
        assert_eq!(position.scalar_kind(), NodeSceneGeometryScalarKind::F32);
        let attribute = geometry
            .next_attribute::<NodeSceneSemanticError>(|| Ok(()))
            .expect("custom attribute")
            .unwrap();
        assert_eq!(attribute.scalar_kind(), NodeSceneGeometryScalarKind::F64);
        assert_eq!(attribute.domain(), domain);
        let NodeSceneGeometryAttributePayload::DenseF64 { mut values } = attribute.into_payload()
        else {
            panic!("custom geometry must retain a typed F64 leaf");
        };
        assert_eq!(values.declared_count(), 4);
        for bits in [
            0x4170_0000_1000_0000_u64,
            0x7fef_ffff_ffff_ffff,
            0x8000_0000_0000_0000,
            1,
        ] {
            assert_eq!(values.next().expect("F64 scalar").unwrap().to_bits(), bits);
        }
        assert_eq!(values.next().expect("F64 exhaustion"), None);
        values.finish().expect("complete F64 leaf");

        let snapshot = capture_node_scene(&parts.scene, snapshot_limits(32_768, 64), None)
            .expect("F64 snapshot");
        assert_eq!(snapshot.totals.f64_scalar_count, 4);
        assert_eq!(snapshot.totals.f32_scalar_count, 12);
        assert_eq!(snapshot.totals.canonical_scalar_count, 16);
        let line = snapshot
            .preview
            .text
            .lines()
            .find(|line| line.contains("semantic=ply:precise "))
            .unwrap();
        assert!(line.contains("scalar=f64 lanes=1"));
        assert!(line.contains("values(present,total=4)=[0x4170000010000000,0x7fefffffffffffff,0x8000000000000000,0x0000000000000001]"));
        assert!(snapshot.preview.text.contains("f64_scalars=4"));
    }
}

#[test]
fn f64_geometry_snapshot_pins_eight_byte_bits_and_distinguishes_f32_collisions() {
    let parts = f64_custom_geometry_scene(AttributeDomain::Vertex, &[16_777_217.0]);
    let (snapshot, transcript) =
        capture_node_scene_with_test_transcript(&parts.scene, snapshot_limits(32_768, 64), None)
            .expect("complete F64 transcript");
    assert!(transcript.complete);
    // VALUES, PRESENT, FLOAT_BITS, eight hand-derived little-endian F64 bytes, TOTAL=1.
    let expected = [
        37_u8, 12, 1, 14, 0, 0, 0, 16, 0, 0, 112, 65, 11, 1, 0, 0, 0, 0, 0, 0, 0,
    ];
    assert!(
        transcript
            .bytes
            .windows(expected.len())
            .any(|window| window == expected)
    );

    let rounded = f64_custom_geometry_scene(AttributeDomain::Vertex, &[16_777_216.0]);
    assert_eq!(16_777_216.0_f64 as f32, 16_777_217.0_f64 as f32);
    let rounded_snapshot =
        capture_node_scene(&rounded.scene, snapshot_limits(32_768, 64), None).unwrap();
    assert_ne!(snapshot.digest, rounded_snapshot.digest);

    let positive_zero = f64_custom_geometry_scene(AttributeDomain::Vertex, &[0.0]);
    let negative_zero = f64_custom_geometry_scene(AttributeDomain::Vertex, &[-0.0]);
    let positive = capture_node_scene(&positive_zero.scene, snapshot_limits(1, 0), None).unwrap();
    let negative = capture_node_scene(&negative_zero.scene, snapshot_limits(1, 0), None).unwrap();
    assert_ne!(positive.digest, negative.digest);
}

#[test]
fn f64_geometry_snapshot_honors_exact_work_limit_and_empty_payloads() {
    let parts = f64_custom_geometry_scene(AttributeDomain::Vertex, &[1.0, 2.0, 3.0]);
    let snapshot = capture_node_scene(&parts.scene, snapshot_limits(32_768, 64), None).unwrap();
    let exact = NodeSceneSnapshotLimits::try_new(32_768, 64, snapshot.totals.work_units).unwrap();
    assert_eq!(
        capture_node_scene(&parts.scene, exact, None)
            .unwrap()
            .digest,
        snapshot.digest
    );
    assert!(matches!(
        capture_node_scene(
            &parts.scene,
            NodeSceneSnapshotLimits::try_new(32_768, 64, snapshot.totals.work_units - 1).unwrap(),
            None,
        ),
        Err(NodeSceneSnapshotError::WorkBudgetExceeded { .. })
    ));

    let empty = f64_custom_geometry_scene(AttributeDomain::Vertex, &[]);
    let snapshot = capture_node_scene(&empty.scene, snapshot_limits(32_768, 64), None).unwrap();
    assert_eq!(snapshot.totals.f64_scalar_count, 0);
    assert!(snapshot.preview.text.contains("scalar=f64 lanes=1"));
    assert!(snapshot.preview.text.contains("values(present,total=0)=[]"));
}

#[test]
fn collection_framing_distinguishes_root_child_partitions() {
    let first_roots = [NodeLocalId::new(0)];
    let first_nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            trs(0.0),
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(parent(0, 0), trs(1.0), Presence::Absent, Presence::Absent),
        NodeAuthoringNode::new(parent(0, 1), trs(2.0), Presence::Absent, Presence::Absent),
        NodeAuthoringNode::new(parent(1, 0), trs(3.0), Presence::Absent, Presence::Absent),
    ];
    let second_roots = [NodeLocalId::new(0)];
    let second_nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            trs(0.0),
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(parent(0, 0), trs(1.0), Presence::Absent, Presence::Absent),
        NodeAuthoringNode::new(parent(1, 0), trs(2.0), Presence::Absent, Presence::Absent),
        NodeAuthoringNode::new(parent(1, 1), trs(3.0), Presence::Absent, Presence::Absent),
    ];
    let first = build_scene(&first_roots, &first_nodes);
    let second = build_scene(&second_roots, &second_nodes);
    let limits = snapshot_limits(16_384, 64);

    let first_snapshot =
        capture_node_scene(&first.scene, limits, None).expect("first partition snapshot");
    let second_snapshot =
        capture_node_scene(&second.scene, limits, None).expect("second partition snapshot");

    assert_eq!(first_snapshot.totals.node_count, 4);
    assert_eq!(first_snapshot.totals.root_count, 1);
    assert_eq!(first_snapshot.totals.edge_count, 3);
    assert_eq!(first_snapshot.totals, second_snapshot.totals);
    assert_ne!(first_snapshot.digest, second_snapshot.digest);
}

#[test]
fn empty_scene_snapshot_is_complete_and_deterministic() {
    let first = build_scene(&[], &[]);
    let second = build_scene(&[], &[]);
    let limits = snapshot_limits(4_096, 64);

    let (first_snapshot, transcript) =
        capture_node_scene_with_test_transcript(&first.scene, limits, None)
            .expect("first empty snapshot");
    let second_snapshot =
        capture_node_scene(&second.scene, limits, None).expect("second empty snapshot");

    assert_eq!(first_snapshot.digest, second_snapshot.digest);
    assert_eq!(first_snapshot.preview, second_snapshot.preview);
    assert_eq!(first_snapshot.totals, second_snapshot.totals);
    assert_eq!(first_snapshot.totals.node_count, 0);
    assert_eq!(first_snapshot.totals.root_count, 0);
    assert_eq!(first_snapshot.totals.edge_count, 0);
    assert_eq!(first_snapshot.totals.image_count, 0);
    assert_eq!(first_snapshot.totals.sampler_count, 0);
    assert_eq!(first_snapshot.totals.texture_count, 0);
    assert_eq!(first_snapshot.totals.material_count, 0);
    assert_eq!(first_snapshot.totals.material_binding_count, 0);
    assert_eq!(first_snapshot.totals.logical_mesh_count, 0);
    assert_eq!(first_snapshot.totals.primitive_count, 0);
    assert_eq!(first_snapshot.totals.attribute_count, 0);
    assert_eq!(first_snapshot.totals.mesh_instance_count, 0);
    assert_eq!(first_snapshot.totals.polygon_boundary_count, 0);
    assert_eq!(first_snapshot.totals.primitive_index_count, 0);
    assert_eq!(first_snapshot.totals.sparse_index_count, 0);
    assert_eq!(first_snapshot.totals.canonical_scalar_count, 0);
    assert_eq!(first_snapshot.totals.skin_count, 0);
    assert_eq!(first_snapshot.totals.logical_morph_count, 0);
    assert_eq!(first_snapshot.totals.primitive_deformation_count, 0);
    assert_eq!(first_snapshot.totals.deformation_mesh_instance_count, 0);
    assert_eq!(first_snapshot.totals.animation_clip_count, 0);
    assert_eq!(first_snapshot.totals.animation_channel_count, 0);
    assert_eq!(first_snapshot.totals.profile_resource_count, 0);
    assert_eq!(first_snapshot.totals.profile_source_count, 0);
    assert_eq!(first_snapshot.totals.profile_origin_count, 0);
    assert_eq!(first_snapshot.totals.transcript_bytes, 502);
    assert_eq!(first_snapshot.totals.work_units, 47);
    assert!(transcript.complete);
    assert_hex_parts(
        &transcript.bytes,
        &[
            EMPTY_SCENE_TRANSCRIPT_PREFIX_HEX,
            EMPTY_PRE_PROFILE_DOMAINS_TRANSCRIPT_HEX,
            EMPTY_METADATA_LANES_TRANSCRIPT_HEX,
            EMPTY_PROFILE_SOURCES_AND_ORIGINS_TRANSCRIPT_HEX,
            EMPTY_PROFILE_METADATA_TRANSCRIPT_HEX,
        ],
    );
}

#[test]
fn smoothing_vertex_and_same_named_custom_have_distinct_v1_snapshots() {
    let name = "obj:smoothing_vertex";
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    let snapshot = |semantic, lanes, rows: &[u32]| {
        let mut attributes = [
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                Presence::Absent,
            ),
            GeometryAttributeAuthoring::u32(semantic, AttributeDomain::Vertex, lanes, rows),
        ];
        let parts = build_scene_with_geometry(
            &[],
            &[],
            GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
        );
        capture_node_scene(&parts.scene, snapshot_limits(16_384, 64), None).unwrap()
    };

    let builtin = snapshot(AttributeSemantic::SmoothingVertex, 2, &[0, 0, 1, 0, 2, 0]);
    let custom = snapshot(
        AttributeSemantic::Custom(CustomAttributeSemantic::new(name).unwrap()),
        3,
        &[0, 0, 1, 1, 0, 1, 2, 0, 1],
    );
    assert_eq!(builtin.schema_revision, 1);
    assert_eq!(custom.schema_revision, 1);
    assert_ne!(builtin.digest, custom.digest);
    assert_eq!(builtin.totals.u32_scalar_count, 6);
    assert_eq!(builtin.totals.attribute_semantic_name_bytes, 0);
    assert_eq!(
        custom.totals.attribute_semantic_name_bytes,
        name.len() as u64
    );
    assert!(builtin.preview.text.contains("semantic=smoothing_vertex"));
    assert!(
        custom
            .preview
            .text
            .contains("semantic=obj:smoothing_vertex")
    );
}

#[test]
fn geometry_tables_payload_kinds_and_totals_are_complete() {
    let parts = all_attribute_payload_kinds_scene();

    let snapshot = capture_node_scene(&parts.scene, snapshot_limits(32_768, 64), None)
        .expect("complete geometry snapshot");

    assert_eq!(snapshot.totals.material_count, 1);
    assert_eq!(snapshot.totals.logical_mesh_count, 1);
    assert_eq!(snapshot.totals.primitive_count, 3);
    assert_eq!(snapshot.totals.attribute_count, 8);
    assert_eq!(snapshot.totals.mesh_instance_count, 1);
    assert_eq!(snapshot.totals.polygon_boundary_count, 1);
    assert_eq!(snapshot.totals.primitive_index_count, 6);
    assert_eq!(snapshot.totals.sparse_index_count, 3);
    assert_eq!(snapshot.totals.attribute_semantic_name_bytes, 33);
    assert_eq!(snapshot.totals.canonical_scalar_count, 41);
    assert_eq!(snapshot.totals.f32_scalar_count, 33);
    assert_eq!(snapshot.totals.i32_scalar_count, 5);
    assert_eq!(snapshot.totals.u32_scalar_count, 3);
    assert_eq!(snapshot.totals.work_units, 221);
    assert!(snapshot.preview.text.contains("payload=dense"));
    assert!(snapshot.preview.text.contains("payload=sparse"));
    assert!(snapshot.preview.text.contains("semantic=ply:dense_signed"));
    assert!(snapshot.preview.text.contains("semantic=ply:sparse_signed"));
    assert!(
        snapshot
            .preview
            .text
            .contains("values(present,total=3)=[-2147483648,-1,2147483647]")
    );
    assert!(
        snapshot
            .preview
            .text
            .contains("sparse_default(present,total=1)=[2147483647]")
    );
    assert!(snapshot.preview.text.contains("sparse_default(present"));
    assert!(snapshot.preview.text.contains("polygon_boundaries(present"));
    assert!(
        snapshot
            .preview
            .text
            .contains("summary(nodes=1,roots=1,edges=0")
    );
    assert!(!snapshot.preview.bytes_truncated);
    assert!(!snapshot.preview.items_truncated);
}

#[test]
fn absent_and_present_empty_geometry_leaves_remain_distinct() {
    let absent = point_index_presence_scene(false);
    let present_empty = point_index_presence_scene(true);
    let limits = snapshot_limits(16_384, 64);

    let absent_snapshot =
        capture_node_scene(&absent.scene, limits, None).expect("absent-index snapshot");
    let present_empty_snapshot = capture_node_scene(&present_empty.scene, limits, None)
        .expect("present-empty-index snapshot");

    assert_ne!(absent_snapshot.digest, present_empty_snapshot.digest);
    assert_eq!(absent_snapshot.totals, present_empty_snapshot.totals);
    assert!(
        absent_snapshot
            .preview
            .text
            .contains("indices(absent,total=0)=[]")
    );
    assert!(
        present_empty_snapshot
            .preview
            .text
            .contains("indices(present,total=0)=[]")
    );
}

#[test]
fn projected_and_expanded_attributes_have_the_same_canonical_snapshot() {
    let projected_values = [0.0_f32, 0.0, 1.0, 0.0, 1.0, 0.0];
    let projection = [0_u32, 1, 0];
    let expanded_values = [0.0_f32, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let projected = corner_normal_scene(&projected_values, Presence::Present(&projection));
    let expanded = corner_normal_scene(&expanded_values, Presence::Absent);
    let limits = snapshot_limits(16_384, 64);

    let projected_snapshot =
        capture_node_scene(&projected.scene, limits, None).expect("projected snapshot");
    let expanded_snapshot =
        capture_node_scene(&expanded.scene, limits, None).expect("expanded snapshot");

    assert_eq!(projected_snapshot.digest, expanded_snapshot.digest);
    assert_eq!(projected_snapshot.preview, expanded_snapshot.preview);
    assert_eq!(projected_snapshot.totals, expanded_snapshot.totals);
    assert_eq!(projected_snapshot.totals.canonical_scalar_count, 18);
    assert_eq!(projected_snapshot.totals.f32_scalar_count, 18);
}

#[test]
fn geometry_mutation_after_preview_boundary_changes_complete_digest() {
    let left_positions = [1.0_f32, 2.0, 3.0];
    let right_positions = [1.0_f32, 2.0, 4.0];
    let left = point_geometry_scene(&left_positions);
    let right = point_geometry_scene(&right_positions);
    let limits = snapshot_limits(8_192, 1);

    let left_snapshot =
        capture_node_scene(&left.scene, limits, None).expect("left geometry snapshot");
    let right_snapshot =
        capture_node_scene(&right.scene, limits, None).expect("right geometry snapshot");

    assert_eq!(left_snapshot.preview, right_snapshot.preview);
    assert!(left_snapshot.preview.items_truncated);
    assert_ne!(left_snapshot.digest, right_snapshot.digest);
    assert_eq!(left_snapshot.totals, right_snapshot.totals);
}

#[test]
fn geometry_capture_honors_cancellation_and_exact_work_bounds() {
    let parts = all_attribute_payload_kinds_scene();

    let cancellation = CancellationToken::new();
    cancellation.cancel();

    assert!(matches!(
        capture_node_scene(
            &parts.scene,
            snapshot_limits(32_768, 64),
            Some(&cancellation)
        ),
        Err(NodeSceneSnapshotError::Cancelled)
    ));

    let full = capture_node_scene(&parts.scene, snapshot_limits(32_768, 64), None)
        .expect("full geometry work measurement");
    let exact = NodeSceneSnapshotLimits::try_new(32_768, 64, full.totals.work_units)
        .expect("exact geometry work limit");
    assert!(capture_node_scene(&parts.scene, exact, None).is_ok());
    let one_short = NodeSceneSnapshotLimits::try_new(
        32_768,
        64,
        full.totals
            .work_units
            .checked_sub(1)
            .expect("nonzero geometry snapshot work"),
    )
    .expect("one-short geometry work limit");
    assert!(matches!(
        capture_node_scene(&parts.scene, one_short, None),
        Err(NodeSceneSnapshotError::WorkBudgetExceeded { .. })
    ));
}

#[test]
fn geometry_collection_fault_fails_before_a_snapshot_can_be_published() {
    let positions = [1.0_f32, 2.0, 3.0];
    let parts = point_geometry_scene(&positions);

    let source = parts.scene.semantic_view().expect("point semantic view");
    let mut nodes = source.into_cursor().expect("point semantic cursor");
    let mut roots = nodes.take_roots().expect("point roots");
    assert_eq!(roots.next().expect("point root"), Some(0));
    roots.finish().expect("complete point roots");
    let node = nodes
        .next_node()
        .expect("point node read")
        .expect("point node");
    node.into_children()
        .finish()
        .expect("complete point children");
    let appearance = nodes.appearance().expect("point appearance cursor");
    assert!(
        appearance
            .next_image()
            .expect("point image exhaustion")
            .is_none()
    );
    assert!(
        appearance
            .next_sampler()
            .expect("point sampler exhaustion")
            .is_none()
    );
    assert!(
        appearance
            .next_texture()
            .expect("point texture exhaustion")
            .is_none()
    );
    let material = appearance
        .next_material()
        .expect("point material read")
        .expect("point material");
    assert_eq!(material.source_index(), 0);
    assert!(
        appearance
            .next_material()
            .expect("point material exhaustion")
            .is_none()
    );
    assert!(
        appearance
            .next_binding()
            .expect("point binding exhaustion")
            .is_none()
    );
    let geometry = nodes.geometry().expect("point geometry cursor");
    let wrong_counts = super::GeometryCollectionCounts {
        logical_meshes: 2,
        primitives: 1,
        attributes: 1,
        mesh_instances: 1,
    };
    let mut transcript = super::CanonicalDigestEncoder::new();
    let mut preview = super::PreviewSink::new(4_096, 64).expect("fault preview");
    let mut work = SnapshotWorkMeter::new(MAX_WORK, None);

    let failure = super::write_geometry(
        geometry,
        wrong_counts,
        &mut transcript,
        &mut preview,
        &mut work,
    );
    assert!(matches!(
        failure,
        Err(NodeSceneSnapshotError::InconsistentView {
            reason: "logical-mesh collection ended before declared total"
        })
    ));
}

#[test]
fn mutation_after_preview_boundary_changes_only_the_complete_digest() {
    let roots = [NodeLocalId::new(0), NodeLocalId::new(1)];
    let left_nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            trs(1.0),
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(
            Presence::Absent,
            trs(2.0),
            Presence::Absent,
            Presence::Absent,
        ),
    ];
    let right_nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            trs(1.0),
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(
            Presence::Absent,
            trs(3.0),
            Presence::Absent,
            Presence::Absent,
        ),
    ];
    let left = build_scene(&roots, &left_nodes);
    let right = build_scene(&roots, &right_nodes);
    let limits = snapshot_limits(4_096, 1);

    let left_snapshot =
        capture_node_scene(&left.scene, limits, None).expect("left bounded snapshot");
    let right_snapshot =
        capture_node_scene(&right.scene, limits, None).expect("right bounded snapshot");

    assert_eq!(left_snapshot.preview.text, right_snapshot.preview.text);
    assert_eq!(
        left_snapshot.preview.items_omitted_by_limit,
        right_snapshot.preview.items_omitted_by_limit
    );
    assert!(left_snapshot.preview.items_truncated);
    assert_ne!(left_snapshot.digest, right_snapshot.digest);
    assert_eq!(left_snapshot.totals, right_snapshot.totals);
}

#[test]
fn snapshots_retain_final_local_order_but_ignore_generation() {
    let first_roots = [NodeLocalId::new(0)];
    let first_nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            matrix(4.0),
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(parent(0, 0), trs(8.0), Presence::Absent, Presence::Absent),
    ];
    let second_roots = [NodeLocalId::new(1)];
    let second_nodes = [
        NodeAuthoringNode::new(parent(1, 0), trs(8.0), Presence::Absent, Presence::Absent),
        NodeAuthoringNode::new(
            Presence::Absent,
            matrix(4.0),
            Presence::Absent,
            Presence::Absent,
        ),
    ];
    let first = build_scene(&first_roots, &first_nodes);
    let second = build_scene(&second_roots, &second_nodes);
    let repeated = build_scene(&first_roots, &first_nodes);

    assert_ne!(first.scene.generation(), second.scene.generation());
    let first_snapshot = capture_node_scene(&first.scene, snapshot_limits(8_192, 64), None)
        .expect("first equivalent snapshot");
    let second_snapshot = capture_node_scene(&second.scene, snapshot_limits(8_192, 64), None)
        .expect("second equivalent snapshot");

    let repeated_snapshot = capture_node_scene(&repeated.scene, snapshot_limits(8_192, 64), None)
        .expect("same local identities, different generation");
    assert_ne!(first.scene.generation(), repeated.scene.generation());
    assert_eq!(first_snapshot.digest, repeated_snapshot.digest);
    assert_eq!(first_snapshot.preview, repeated_snapshot.preview);
    assert_ne!(first_snapshot.digest, second_snapshot.digest);
    assert_ne!(first_snapshot.preview, second_snapshot.preview);
    assert_eq!(first_snapshot.totals, second_snapshot.totals);
}

#[test]
fn sibling_order_representation_and_signed_zero_are_semantic() {
    let roots = [NodeLocalId::new(0)];
    let ordered_nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            trs(0.0),
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(parent(0, 0), trs(1.0), Presence::Absent, Presence::Absent),
        NodeAuthoringNode::new(parent(0, 1), trs(2.0), Presence::Absent, Presence::Absent),
    ];
    let swapped_nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            trs(0.0),
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(parent(0, 1), trs(1.0), Presence::Absent, Presence::Absent),
        NodeAuthoringNode::new(parent(0, 0), trs(2.0), Presence::Absent, Presence::Absent),
    ];
    let ordered = build_scene(&roots, &ordered_nodes);
    let swapped = build_scene(&roots, &swapped_nodes);
    let positive_zero = single_root_scene(trs(0.0));
    let negative_zero = single_root_scene(trs(-0.0));
    let matrix_identity = single_root_scene(matrix(0.0));
    let trs_identity = single_root_scene(AuthoredTransform::identity_trs());
    let limits = snapshot_limits(16_384, 64);

    let digest = |parts: &NodeSceneSuccessParts| {
        capture_node_scene(&parts.scene, limits, None)
            .expect("semantic discriminator snapshot")
            .digest
    };
    assert_ne!(digest(&ordered), digest(&swapped));
    assert_ne!(digest(&positive_zero), digest(&negative_zero));
    assert_ne!(digest(&matrix_identity), digest(&trs_identity));
}

#[test]
fn mid_traversal_read_failures_do_not_publish_partial_snapshots() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            trs(0.0),
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(parent(0, 0), trs(1.0), Presence::Absent, Presence::Absent),
    ];
    let mut child_read_failure = build_scene(&roots, &nodes);
    child_read_failure
        .scene
        .install_child_reference_read_fault_for_test(1);
    let mut transform_read_failure = build_scene(&roots, &nodes);
    transform_read_failure
        .scene
        .install_authored_transform_read_fault_for_test(1);

    assert!(matches!(
        capture_node_scene(&child_read_failure.scene, snapshot_limits(4_096, 64), None),
        Err(NodeSceneSnapshotError::InconsistentView {
            reason: "injected child-reference read failure"
        })
    ));
    assert!(matches!(
        capture_node_scene(
            &transform_read_failure.scene,
            snapshot_limits(4_096, 64),
            None
        ),
        Err(NodeSceneSnapshotError::InconsistentView {
            reason: "injected authored-transform read failure"
        })
    ));
}

#[test]
fn limits_cancellation_and_capture_preserve_the_source() {
    assert!(matches!(
        NodeSceneSnapshotLimits::try_new(MAX_PREVIEW_BYTES + 1, 1, 1),
        Err(NodeSceneSnapshotError::InvalidLimit {
            limit: NodeSceneSnapshotLimit::PreviewBytes,
            ..
        })
    ));
    assert!(matches!(
        NodeSceneSnapshotLimits::try_new(1, MAX_COLLECTION_ITEMS + 1, 1),
        Err(NodeSceneSnapshotError::InvalidLimit {
            limit: NodeSceneSnapshotLimit::CollectionItems,
            ..
        })
    ));
    assert!(matches!(
        NodeSceneSnapshotLimits::try_new(1, 1, MAX_WORK + 1),
        Err(NodeSceneSnapshotError::InvalidLimit {
            limit: NodeSceneSnapshotLimit::Work,
            ..
        })
    ));

    let parts = single_root_scene(AuthoredTransform::identity_trs());

    let cancellation = CancellationToken::new();
    cancellation.cancel();
    assert!(matches!(
        capture_node_scene(&parts.scene, snapshot_limits(256, 4), Some(&cancellation)),
        Err(NodeSceneSnapshotError::Cancelled)
    ));
    let insufficient_work =
        NodeSceneSnapshotLimits::try_new(256, 4, 1).expect("bounded work configuration");
    assert!(matches!(
        capture_node_scene(&parts.scene, insufficient_work, None),
        Err(NodeSceneSnapshotError::WorkBudgetExceeded { .. })
    ));
    let mut zero_work_result = None;
    let zero_work_allocations = allocation_counter::measure(|| {
        zero_work_result = Some(capture_node_scene(
            &parts.scene,
            NodeSceneSnapshotLimits::try_new(1, 1, 0).expect("zero work configuration"),
            None,
        ));
    });
    assert!(matches!(
        zero_work_result,
        Some(Err(NodeSceneSnapshotError::WorkBudgetExceeded { .. }))
    ));
    assert_eq!(zero_work_allocations.count_total, 0);
    assert_eq!(zero_work_allocations.bytes_total, 0);

    for byte_limit in 1..=7 {
        let tiny = capture_node_scene(&parts.scene, snapshot_limits(byte_limit, 64), None)
            .expect("tiny preview limit remains a valid output bound");
        assert!(tiny.preview.text.len() <= byte_limit);
        assert!(tiny.preview.bytes_truncated);
        assert!(tiny.preview.text.capacity() >= byte_limit);
        assert!(tiny.preview.text.capacity() <= byte_limit.next_power_of_two());
    }
    let zero_preview = capture_node_scene(
        &parts.scene,
        NodeSceneSnapshotLimits::try_new(0, 0, MAX_WORK).expect("zero preview bounds"),
        None,
    )
    .expect("zero preview still captures complete digest");
    assert_eq!(zero_preview.digest, KNOWN_SINGLE_TRS_DIGEST);
    assert!(zero_preview.preview.text.is_empty());
    assert!(zero_preview.preview.bytes_truncated);
    assert!(zero_preview.preview.items_truncated);

    let full =
        capture_node_scene(&parts.scene, snapshot_limits(4_096, 64), None).expect("full snapshot");
    assert_eq!(full.digest, KNOWN_SINGLE_TRS_DIGEST);

    let exact_work = NodeSceneSnapshotLimits::try_new(4_096, 64, full.totals.work_units)
        .expect("exact work configuration");
    assert!(capture_node_scene(&parts.scene, exact_work, None).is_ok());
    let one_short = NodeSceneSnapshotLimits::try_new(
        4_096,
        64,
        full.totals
            .work_units
            .checked_sub(1)
            .expect("nonzero snapshot work"),
    )
    .expect("one-short work configuration");
    assert!(matches!(
        capture_node_scene(&parts.scene, one_short, None),
        Err(NodeSceneSnapshotError::WorkBudgetExceeded { .. })
    ));
}

#[test]
fn work_meter_observes_cancellation_at_the_bounded_poll_interval() {
    let cancellation = CancellationToken::new();
    let mut work = SnapshotWorkMeter::new(MAX_WORK, Some(&cancellation));
    for _ in 1..super::NODE_SCENE_SNAPSHOT_POLL_INTERVAL {
        work.observe().expect("work before the poll boundary");
    }
    cancellation.cancel();
    assert!(matches!(
        work.observe(),
        Err(NodeSceneSnapshotError::Cancelled)
    ));
}

#[test]
fn traversal_scales_linearly_while_preview_stays_bounded() {
    let mut observed = Vec::new();

    for node_count in [1_usize, 10, 100, 1_000] {
        let roots = [NodeLocalId::new(0)];
        let nodes = (0..node_count)
            .map(|index| {
                let parent_ref = if index == 0 {
                    Presence::Absent
                } else {
                    parent(0, u32::try_from(index - 1).expect("test child ordinal"))
                };
                NodeAuthoringNode::new(
                    parent_ref,
                    AuthoredTransform::identity_trs(),
                    Presence::Absent,
                    Presence::Absent,
                )
            })
            .collect::<Vec<_>>();
        let parts = build_scene(&roots, &nodes);
        let mut captured = None;
        let allocations = allocation_counter::measure(|| {
            captured = Some(capture_node_scene(
                &parts.scene,
                snapshot_limits(64, 1),
                None,
            ));
        });
        let snapshot = captured
            .expect("scale capture result")
            .expect("scale snapshot");

        assert!(snapshot.preview.text.len() <= 64);
        assert_eq!(
            snapshot.totals.transcript_bytes,
            502 + 102 * node_count as u64
        );
        assert_eq!(snapshot.totals.work_units, 47 + 16 * node_count as u64);
        assert_eq!(snapshot.totals.node_count, node_count);
        assert_eq!(snapshot.totals.root_count, 1);
        assert_eq!(snapshot.totals.edge_count, node_count - 1);
        assert_eq!(snapshot.totals.profile_resource_count, 0);
        assert_eq!(snapshot.totals.profile_source_count, 0);
        assert_eq!(snapshot.totals.profile_origin_count, 0);
        observed.push((
            snapshot.totals.transcript_bytes,
            snapshot.totals.work_units,
            allocations.count_total,
            allocations.bytes_total,
        ));
    }

    assert_eq!(observed[1].0 - observed[0].0, 9 * 102);
    assert_eq!(observed[2].0 - observed[0].0, 99 * 102);
    assert_eq!(observed[1].1 - observed[0].1, 9 * 16);
    assert_eq!(observed[2].1 - observed[0].1, 99 * 16);
    assert_eq!(observed[3].0 - observed[0].0, 999 * 102);
    assert_eq!(observed[3].1 - observed[0].1, 999 * 16);
    assert_eq!(observed[1].2, observed[0].2);
    assert_eq!(observed[2].2, observed[0].2);
    assert_eq!(observed[3].2, observed[0].2);
    assert_eq!(observed[1].3, observed[0].3);
    assert_eq!(observed[2].3, observed[0].3);
    assert_eq!(observed[3].3, observed[0].3);
}
