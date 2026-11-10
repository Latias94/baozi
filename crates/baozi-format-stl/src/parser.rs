use crate::detect::exact_binary_facets;
use crate::error::{StlFailure, StlFailureCode};
use crate::{FORMAT_ID, ascii, binary};
use baozi_import::authoring::{
    AlphaMode, AnimationAuthoringBatch, AppearanceAuthoringBatch, AttributeDomain,
    AttributeSemantic, AuthoredTransform, AuthoringRange, Color, DeformationAuthoringBatch,
    FormatId, GeometryAttributeAuthoring, GeometryAuthoringBatch, GeometryLogicalMeshAuthoring,
    GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
    LineageAuthoringBatch, LogicalMeshLocalId, MaterialAuthoring, MaterialFactors, MaterialLocalId,
    MetadataAuthoringBatch, NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId,
    ObservedResourceAuthoring, OwnerProvenanceAuthoring, PbrMetallicRoughnessFactors, Presence,
    ProfileAuthoringBatch, ProfileOwner, ProvenanceLocalId, ProvenanceNodeAuthoring,
    ResourceIdentity, ResourceIdentityLocalId, SceneAuthoringBatch, SceneSpace,
    SessionOpaqueReason, ShadingModel, SourceIdentityAuthoring, SourceIdentityLocalId,
    SourceObjectKind, SourceObjectLocator, SpatialAuthoringBatch,
};
use baozi_import::{
    ImportWorkClass, MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS, MeteredString, MeteredVec, ParseContext,
    ParseFailure, ParseResult,
};

const MATERIAL_NAME: &str = "STL Default Material";
const FALLBACK_RESOURCE_IDENTITY: &str = "session/stl-primary";

pub(crate) struct ParsedStl<'session> {
    pub meshes: MeteredVec<'session, ParsedMesh<'session>>,
    // The active object fallback, carried by either the material or face colors.
    pub material_color: Option<Color>,
}

pub(crate) struct ParsedMesh<'session> {
    pub source_ordinal: u64,
    pub name: Option<MeteredString<'session>>,
    // Fixed arrays keep parser storage metered while allowing a safe flattened scalar view.
    pub positions: MeteredVec<'session, [f32; 3]>,
    pub normals: MeteredVec<'session, [f32; 3]>,
    pub colors: Option<MeteredVec<'session, [f32; 4]>>,
}

pub(crate) fn read_stl(context: &mut ParseContext<'_, '_>) -> ParseResult<()> {
    let bytes = context.primary_bytes();
    context.poll()?;
    let parsed = match exact_binary_facets(bytes) {
        Some(facets) => binary::parse(context, bytes, facets)?,
        None => ascii::parse(context)?,
    };
    scene_from_parsed(context, parsed)
}

struct SceneTables<'session, 'input> {
    materials: MeteredVec<'session, MaterialAuthoring<'static>>,
    roots: MeteredVec<'session, NodeLocalId>,
    nodes: MeteredVec<'session, NodeAuthoringNode<'input>>,
    logical_meshes: MeteredVec<'session, GeometryLogicalMeshAuthoring<'input>>,
    primitives: MeteredVec<'session, GeometryPrimitiveAuthoring<'static>>,
    attributes: MeteredVec<'session, GeometryAttributeAuthoring<'input>>,
    mesh_instances: MeteredVec<'session, GeometryMeshInstanceAuthoring>,
}

fn authoring_tables<'session, 'input>(
    context: &mut ParseContext<'session, '_>,
    parsed: &'input ParsedStl<'session>,
) -> ParseResult<SceneTables<'session, 'input>> {
    if parsed.meshes.is_empty() {
        return Err(context.format_failure(StlFailure::content(
            StlFailureCode::EmptyGeometry,
            "document",
            "no-non-empty-solids-or-facets",
        )));
    }
    let mut has_face_colors = false;
    for (index, mesh) in parsed.meshes.as_slice().iter().enumerate() {
        if index % MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS == 0 {
            context.poll()?;
        }
        validate_mesh_shape(context, mesh)?;
        has_face_colors |= mesh.colors.is_some();
    }

    let shading_model = ShadingModel::Unspecified;
    let alpha_mode = if parsed.material_color.is_some_and(|color| color.a < 1.0) {
        AlphaMode::Blend
    } else {
        AlphaMode::Opaque
    };
    // Facet colors already contain the object fallback, including its alpha.
    let base_color = if has_face_colors {
        Color::WHITE
    } else {
        parsed.material_color.unwrap_or(Color::WHITE)
    };
    let pbr_factors = PbrMetallicRoughnessFactors::try_new(base_color, 0.0, 1.0)
        .map_err(|_| canonical_contract_failure(context, "stl-default-material-factors"))?;
    let material_factors = MaterialFactors::empty().with_pbr_metallic_roughness(Some(pbr_factors));
    let material = MaterialAuthoring::try_from_parts(
        AuthoringRange::new(0, 0),
        shading_model,
        alpha_mode,
        false,
        material_factors,
    )
    .map_err(|_| canonical_contract_failure(context, "stl-default-material"))?
    .with_name(MATERIAL_NAME);
    let mut materials = context.vec("stl-authoring-materials");
    context.charge(
        ImportWorkClass::CanonicalStringBytes,
        usize_amount(context, MATERIAL_NAME.len(), "stl-material-name")?,
    )?;
    context.push(&mut materials, material)?;

    let mut roots = context.vec("stl-authoring-roots");
    let mut nodes = context.vec("stl-authoring-nodes");
    let mut logical_meshes = context.vec("stl-authoring-logical-meshes");
    let mut primitives = context.vec("stl-authoring-primitives");
    let mut attributes = context.vec("stl-authoring-attributes");
    let mut mesh_instances = context.vec("stl-authoring-mesh-instances");

    for (mesh_index, parsed_mesh) in parsed.meshes.as_slice().iter().enumerate() {
        let mesh_name_bytes = parsed_mesh.name.as_ref().map_or(0, MeteredString::len);
        let canonical_name_bytes = mesh_name_bytes
            .checked_mul(2)
            .ok_or_else(|| context.allocation_failure("stl-string-byte-counter"))?;
        let attribute_stream_count = 2 + u64::from(parsed_mesh.colors.is_some());
        let local_id = u32::try_from(mesh_index)
            .map_err(|_| context.allocation_failure("stl-authoring-local-id"))?;
        context.charge_batch([
            (
                ImportWorkClass::CanonicalStringBytes,
                usize_amount(context, canonical_name_bytes, "stl-canonical-string-bytes")?,
            ),
            (ImportWorkClass::Primitives, 1),
            (ImportWorkClass::AttributeStreams, attribute_stream_count),
            (ImportWorkClass::GraphNodes, 1),
            (ImportWorkClass::GraphEdges, 1),
        ])?;
        let attribute_offset = u32::try_from(attributes.len())
            .map_err(|_| context.allocation_failure("stl-authoring-attribute-offset"))?;
        let attribute_count = u32::try_from(attribute_stream_count)
            .map_err(|_| context.allocation_failure("stl-authoring-attribute-count"))?;
        let attribute_range = AuthoringRange::new(attribute_offset, attribute_count);
        context.push(
            &mut attributes,
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                parsed_mesh.positions.as_slice().as_flattened(),
                Presence::Absent,
            ),
        )?;
        context.push(
            &mut attributes,
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Normal,
                AttributeDomain::Face,
                3,
                parsed_mesh.normals.as_slice().as_flattened(),
                Presence::Absent,
            ),
        )?;
        if let Some(colors) = &parsed_mesh.colors {
            context.push(
                &mut attributes,
                GeometryAttributeAuthoring::f32(
                    AttributeSemantic::Color(0),
                    AttributeDomain::Face,
                    4,
                    colors.as_slice().as_flattened(),
                    Presence::Absent,
                ),
            )?;
        }
        let primitive_offset = u32::try_from(primitives.len())
            .map_err(|_| context.allocation_failure("stl-authoring-primitive-offset"))?;
        let mut logical_mesh =
            GeometryLogicalMeshAuthoring::new(AuthoringRange::new(primitive_offset, 1));
        if let Some(name) = &parsed_mesh.name {
            logical_mesh = logical_mesh.with_name(name.as_str());
        }
        context.push(&mut logical_meshes, logical_mesh)?;
        context.push(
            &mut primitives,
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleList,
                Presence::Absent,
                baozi_import::authoring::MaterialAssignment::ImplicitDefault(MaterialLocalId::new(
                    0,
                )),
                attribute_range,
            ),
        )?;
        let node_id = NodeLocalId::new(local_id);
        let mut node = NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        );
        if let Some(name) = &parsed_mesh.name {
            node = node.with_name(name.as_str());
        }
        context.push(&mut roots, node_id)?;
        context.push(&mut nodes, node)?;
        context.push(
            &mut mesh_instances,
            GeometryMeshInstanceAuthoring::new(node_id, LogicalMeshLocalId::new(local_id)),
        )?;
    }

    Ok(SceneTables {
        materials,
        roots,
        nodes,
        logical_meshes,
        primitives,
        attributes,
        mesh_instances,
    })
}

fn scene_from_parsed<'session>(
    context: &mut ParseContext<'session, '_>,
    parsed: ParsedStl<'session>,
) -> ParseResult<()> {
    let SceneTables {
        materials,
        roots,
        nodes,
        logical_meshes,
        primitives,
        attributes,
        mesh_instances,
    } = authoring_tables(context, &parsed)?;

    let appearance = AppearanceAuthoringBatch::new(&[], &[], &[], &[], materials.as_slice());
    let geometry = GeometryAuthoringBatch::new(
        logical_meshes.as_slice(),
        primitives.as_slice(),
        attributes.as_slice(),
        mesh_instances.as_slice(),
    );
    let node_batch = NodeAuthoringBatch::new(Presence::Present(roots.as_slice()), nodes.as_slice());
    let scene_space = SceneSpace::UNKNOWN;
    let spatial = SpatialAuthoringBatch::new(&scene_space, &[], &[]);
    let animations = AnimationAuthoringBatch::empty();
    let (resource_identity, resource_stability) = profile_resource_identity(context)?;
    let resources = [ObservedResourceAuthoring::session_opaque(
        &resource_identity,
        resource_stability,
    )];
    let format = FormatId::new(FORMAT_ID)
        .map_err(|_| context.allocation_failure("stl-profile-format-id"))?;
    let mut locators = context.vec("stl-source-locators");
    for mesh in parsed.meshes.as_slice() {
        context.push(
            &mut locators,
            SourceObjectLocator::indexed(SourceObjectKind::Mesh, mesh.source_ordinal),
        )?;
    }
    let mut source_identities = context.vec("stl-source-identities");
    let mut provenance_nodes = context.vec("stl-provenance-nodes");
    let mut mesh_provenance = context.vec("stl-mesh-provenance");
    for (index, locator) in locators.as_slice().iter().enumerate() {
        let source_index = profile_index(context, index)?;
        context.push(
            &mut source_identities,
            SourceIdentityAuthoring::new(ResourceIdentityLocalId::new(0), &format, locator),
        )?;
        context.push(
            &mut provenance_nodes,
            ProvenanceNodeAuthoring::source(SourceIdentityLocalId::new(source_index)),
        )?;
        context.push(&mut mesh_provenance, [ProvenanceLocalId::new(source_index)])?;
    }
    let mut owner_provenance = context.vec("stl-authoring-owner-provenance");
    let mut attribute_index = 0;
    for (index, mesh) in parsed.meshes.as_slice().iter().enumerate() {
        let local_id = profile_index(context, index)?;
        let source = &mesh_provenance.as_slice()[index];
        for owner in [
            ProfileOwner::LogicalMesh(local_id),
            ProfileOwner::Primitive(local_id),
        ] {
            push_owner(context, &mut owner_provenance, owner, source)?;
        }
        for _ in 0..2 + usize::from(mesh.colors.is_some()) {
            let owner = ProfileOwner::Attribute(profile_index(context, attribute_index)?);
            push_owner(context, &mut owner_provenance, owner, source)?;
            attribute_index += 1;
        }
    }
    let profile = ProfileAuthoringBatch::new(
        LineageAuthoringBatch::new(
            &resources,
            source_identities.as_slice(),
            provenance_nodes.as_slice(),
            owner_provenance.as_slice(),
        ),
        MetadataAuthoringBatch::empty(),
    );

    context.submit_complete(SceneAuthoringBatch::new(
        spatial,
        node_batch,
        appearance,
        geometry,
        DeformationAuthoringBatch::empty(),
        animations,
        profile,
    ))
}

fn validate_mesh_shape(
    context: &mut ParseContext<'_, '_>,
    mesh: &ParsedMesh<'_>,
) -> ParseResult<()> {
    if mesh.normals.len().checked_mul(3) != Some(mesh.positions.len())
        || mesh
            .colors
            .as_ref()
            .is_some_and(|colors| colors.len() != mesh.normals.len())
    {
        return Err(canonical_contract_failure(
            context,
            "stl-attribute-cardinality",
        ));
    }
    Ok(())
}

fn push_owner<'session, 'input>(
    context: &mut ParseContext<'session, '_>,
    owners: &mut MeteredVec<'session, OwnerProvenanceAuthoring<'input>>,
    owner: ProfileOwner,
    provenance: &'input [ProvenanceLocalId],
) -> ParseResult<()> {
    context.push(owners, OwnerProvenanceAuthoring::new(owner, provenance))
}

fn profile_resource_identity(
    context: &mut ParseContext<'_, '_>,
) -> ParseResult<(ResourceIdentity, SessionOpaqueReason)> {
    match ResourceIdentity::new(context.source().as_str()) {
        Ok(identity) => Ok((identity, SessionOpaqueReason::CallerLabel)),
        Err(_) => ResourceIdentity::new(FALLBACK_RESOURCE_IDENTITY)
            .map(|identity| (identity, SessionOpaqueReason::SessionFallback))
            .map_err(|_| context.allocation_failure("stl-profile-resource-identity")),
    }
}

fn profile_index(context: &ParseContext<'_, '_>, index: usize) -> Result<u32, ParseFailure> {
    u32::try_from(index).map_err(|_| context.allocation_failure("stl-profile-owner-index"))
}

fn usize_amount(
    context: &ParseContext<'_, '_>,
    value: usize,
    resource: &'static str,
) -> Result<u64, ParseFailure> {
    u64::try_from(value).map_err(|_| context.allocation_failure(resource))
}

fn canonical_contract_failure(
    context: &mut ParseContext<'_, '_>,
    subject: &'static str,
) -> ParseFailure {
    context.format_failure(StlFailure::content(
        StlFailureCode::InternalInvariant,
        subject,
        "canonical-authoring-contract",
    ))
}
