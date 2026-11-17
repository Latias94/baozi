//! Owned glTF descriptors and borrowed numerical sources after document teardown.

//!
//! Every collection uses the import session's admitted storage. Numerical cursors retain
//! immutable byte views and copied interpretation, with no borrow of the typed document.

use super::{accessor, animation, lights, morph, source_profile, uri};
use baozi_import::authoring::*;
use baozi_import::{DependencySnapshot, MeteredString, MeteredVec};

#[allow(
    clippy::large_enum_variant,
    reason = "each buffer owns its admitted session storage directly, without another allocation per buffer"
)]
pub(super) enum BufferData<'scope> {
    Primary(&'scope [u8]),
    Decoded(MeteredVec<'scope, u8>),
    External {
        identity: uri::ProfileIdentity<'scope>,
        snapshot: DependencySnapshot<'scope>,
        declared_length: usize,
    },
}

impl BufferData<'_> {
    pub(super) fn as_slice(&self) -> &[u8] {
        match self {
            Self::Primary(bytes) => bytes,
            Self::Decoded(bytes) => bytes.as_slice(),
            Self::External {
                snapshot,
                declared_length,
                ..
            } => &snapshot.bytes()[..*declared_length],
        }
    }

    pub(super) fn external_identity(&self) -> Option<&ResourceIdentity> {
        match self {
            Self::Primary(_) | Self::Decoded(_) => None,
            Self::External { identity, .. } => Some(identity.value()),
        }
    }
}

pub(super) struct BufferSet<'scope> {
    pub(super) values: MeteredVec<'scope, Option<BufferData<'scope>>>,
}

impl BufferSet<'_> {
    pub(super) fn as_slice(&self) -> &[Option<BufferData<'_>>] {
        self.values.as_slice()
    }

    pub(super) fn external_resource_count(&self) -> usize {
        self.values
            .as_slice()
            .iter()
            .filter_map(Option::as_ref)
            .filter(|buffer| buffer.external_identity().is_some())
            .count()
    }
}

pub(super) struct NormalizedGltf<'scope, 'bytes> {
    pub(super) sources: source_profile::SelectedSourceProfile<'scope>,
    pub(super) appearance: AppearanceStorage<'scope>,
    pub(super) geometry: GeometryStorage<'scope, 'bytes>,
    pub(super) cameras: CameraStorage<'scope>,
    pub(super) lights: lights::LightStorage<'scope>,
    pub(super) nodes: NodeStorage<'scope>,
    pub(super) skins: SkinStorage<'scope>,
    pub(super) instance_deformations: MeteredVec<'scope, InstanceDeformationStorage<'scope>>,
    pub(super) buffers: BufferResources<'scope, 'bytes>,
    pub(super) external_images: ExternalImageResources<'scope>,
    pub(super) animations: animation::AnimationStorage<'scope>,
    pub(super) morphs: morph::MorphStorage<'scope>,
}

pub(super) struct BufferResource<'bytes> {
    pub(super) source_index: usize,
    pub(super) identity: &'bytes ResourceIdentity,
}

pub(super) struct BufferResources<'scope, 'bytes> {
    pub(super) values: MeteredVec<'scope, BufferResource<'bytes>>,
}

impl BufferResources<'_, '_> {
    pub(super) fn external_resource_count(&self) -> usize {
        self.values.len()
    }

    pub(super) fn external_resources(&self) -> impl Iterator<Item = (usize, &ResourceIdentity)> {
        self.values
            .as_slice()
            .iter()
            .rev()
            .map(|resource| (resource.source_index, resource.identity))
    }
}

pub(super) struct ExternalImageResource<'scope> {
    pub(super) image_index: usize,
    pub(super) identity: uri::ProfileIdentity<'scope>,
    pub(super) snapshot: DependencySnapshot<'scope>,
}

pub(super) struct ExternalImageResources<'scope> {
    pub(super) values: MeteredVec<'scope, ExternalImageResource<'scope>>,
    pub(super) resource_offset: u32,
}

impl ExternalImageResources<'_> {
    pub(super) fn get(
        &self,
        ctx: &mut baozi_import::ParseContext<'_, '_>,
        image_index: usize,
    ) -> super::Result<Option<(u32, &DependencySnapshot<'_>)>> {
        let values = self.values.as_slice();
        // Collection follows source image order, including gaps for unselected/embedded images.
        // Prepay the binary-search comparison bound; one search takes at most usize::BITS + 1.
        let comparisons = u64::from(usize::BITS - values.len().leading_zeros()) + 1;

        let found = {
            ctx.charge_batch([(baozi_import::ImportWorkClass::WorkUnits, comparisons)])?;
            values.binary_search_by_key(&image_index, |resource| resource.image_index)
        };
        let Ok(index) = found else {
            return Ok(None);
        };
        let resource = &values[index];
        Ok(u32::try_from(index)
            .ok()
            .and_then(|index| index.checked_add(self.resource_offset))
            .map(|index| (index, &resource.snapshot)))
    }
}

pub(super) enum ImagePayloadStorage {
    Encoded(usize),
    SessionResource(ResourceIdentityLocalId),
}

pub(super) struct ImageStorage {
    pub(super) payload: ImagePayloadStorage,
    pub(super) media_type: Option<ExtensionMediaType>,
}

pub(super) struct BindingStorage {
    pub(super) texture: TextureLocalId,
    pub(super) role: TextureRole,
    pub(super) uv_set: u16,
    pub(super) channel_mapping: TextureChannelSwizzle,
    pub(super) color_interpretation: ColorInterpretation,
    pub(super) transform: TextureTransform,
    pub(super) strength: TextureStrength,
    pub(super) blend: TextureBlendOperation,
    pub(super) source_key: TextureSourceKey,
}

pub(super) struct MaterialStorage<'scope> {
    pub(super) shading_model: ShadingModel,
    pub(super) name: Option<MeteredString<'scope>>,
    pub(super) bindings: AuthoringRange,
    pub(super) alpha_mode: AlphaMode,
    pub(super) double_sided: bool,
    pub(super) factors: MaterialFactors,
}

pub(super) struct AppearanceStorage<'scope> {
    pub(super) images: MeteredVec<'scope, ImageStorage>,
    pub(super) image_names: MeteredVec<'scope, Option<MeteredString<'scope>>>,
    pub(super) encoded_image_payloads: MeteredVec<'scope, MeteredVec<'scope, u8>>,
    pub(super) samplers: MeteredVec<'scope, SamplerAuthoring>,
    pub(super) sampler_names: MeteredVec<'scope, Option<MeteredString<'scope>>>,
    pub(super) textures: MeteredVec<'scope, TextureAuthoring>,
    pub(super) texture_names: MeteredVec<'scope, Option<MeteredString<'scope>>>,
    pub(super) bindings: MeteredVec<'scope, BindingStorage>,
    pub(super) materials: MeteredVec<'scope, MaterialStorage<'scope>>,
    pub(super) image_ids: MeteredVec<'scope, Option<ImageLocalId>>,
    pub(super) sampler_ids: MeteredVec<'scope, Option<SamplerLocalId>>,
    pub(super) texture_ids: MeteredVec<'scope, Option<TextureLocalId>>,
    pub(super) default_sampler: Option<SamplerLocalId>,
    pub(super) default_material: Option<MaterialLocalId>,
    pub(super) material_ids: MeteredVec<'scope, Option<MaterialLocalId>>,
}

pub(super) struct AttributeStorage {
    pub(super) semantic: AttributeSemantic,
    pub(super) lanes: u8,
    pub(super) logical_count: u32,
    pub(super) source: usize,
    /// Original accessor ordinal; resolved against the retained source inventory at submission.
    pub(super) source_origin: Option<u32>,
}

pub(super) struct PrimitiveStorage<'scope> {
    pub(super) topology: GeometryTopologyAuthoring<'static>,
    pub(super) indices: Option<(u32, usize)>,
    pub(super) material_assignment: MaterialAssignment<MaterialLocalId>,
    pub(super) attributes: std::ops::Range<usize>,
    pub(super) influence_offsets: MeteredVec<'scope, u32>,
    pub(super) influences: MeteredVec<'scope, InfluenceAuthoring>,
}

pub(super) struct LogicalMeshStorage<'scope> {
    pub(super) name: Option<MeteredString<'scope>>,
    pub(super) primitives: std::ops::Range<usize>,
}

pub(super) struct GeometryStorage<'scope, 'bytes> {
    pub(super) logical_meshes: MeteredVec<'scope, LogicalMeshStorage<'scope>>,
    pub(super) primitives: MeteredVec<'scope, PrimitiveStorage<'scope>>,
    pub(super) attributes: MeteredVec<'scope, AttributeStorage>,
    pub(super) logical_mesh_ids: MeteredVec<'scope, Option<LogicalMeshLocalId>>,
    pub(super) bindings: accessor::BindingSet<'scope, 'bytes>,
}

pub(super) struct MeshInstanceStorage {
    pub(super) authored: GeometryMeshInstanceAuthoring,
    pub(super) skin_index: Option<usize>,
    pub(super) source_node_index: usize,
}

pub(super) struct NodeStorage<'scope> {
    pub(super) roots: MeteredVec<'scope, NodeLocalId>,
    pub(super) nodes: MeteredVec<'scope, NodeAuthoringNode<'static>>,
    pub(super) names: MeteredVec<'scope, Option<MeteredString<'scope>>>,
    pub(super) node_ids: MeteredVec<'scope, Option<NodeLocalId>>,
    pub(super) mesh_instances: MeteredVec<'scope, MeshInstanceStorage>,
}

pub(super) struct SkinStorageRow<'scope> {
    pub(super) name: Option<MeteredString<'scope>>,
    pub(super) joints: MeteredVec<'scope, NodeLocalId>,
    pub(super) inverse_bind_matrices: MeteredVec<'scope, Mat4>,
    pub(super) skeleton_root: Option<NodeLocalId>,
}

pub(super) struct SkinStorage<'scope> {
    pub(super) skins: MeteredVec<'scope, SkinStorageRow<'scope>>,
    pub(super) skin_ids: MeteredVec<'scope, Option<SkinLocalId>>,
}

pub(super) struct InstanceDeformationStorage<'scope> {
    pub(super) skin: Presence<SkinLocalId>,
    pub(super) weights: Option<MeteredVec<'scope, f32>>,
}

pub(super) struct CameraStorage<'scope> {
    pub(super) authored: MeteredVec<'scope, CameraProjection>,
    pub(super) names: MeteredVec<'scope, Option<MeteredString<'scope>>>,
    pub(super) camera_ids: MeteredVec<'scope, Option<CameraLocalId>>,
}
