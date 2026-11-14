use crate::detect::exact_binary_facets;
use crate::error::{StlFailure, StlFailureCode};
use crate::{FORMAT_ID, ascii, binary};
use baozi_import::authoring::{
    AlphaMode, AnimationAuthoringBatch, AppearanceAuthoringBatch, AttributeDomain,
    AttributeSemantic, AuthoredTransform, AuthoringRange, Color, DeformationAuthoringBatch,
    FormatId, GeometryAttributeAuthoring, GeometryAuthoringBatch, GeometryLogicalMeshAuthoring,
    GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
    LogicalMeshLocalId, MaterialAuthoring, MaterialFactors, MaterialLocalId,
    MetadataAuthoringBatch, NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId,
    ObservedResourceAuthoring, PbrMetallicRoughnessFactors, Presence, ProfileAuthoringBatch,
    ProfileOwner, ResourceIdentity, ResourceIdentityLocalId, SceneAuthoringBatch, SceneSpace,
    SessionOpaqueReason, ShadingModel, SourceIdentityAuthoring, SourceIdentityLocalId,
    SourceObjectKind, SourceObjectLocator, SourceOriginAuthoring, SpatialAuthoringBatch,
};
use baozi_import::{
    ImportWorkClass, MeteredString, MeteredVec, ParseContext, ParseFailure, ParseResult,
};

const MATERIAL_NAME: &str = "STL Default Material";
const FALLBACK_RESOURCE_IDENTITY: &str = "session/stl-primary";

pub(crate) struct ParsedMesh<'session> {
    pub source_ordinal: u64,
    pub name: Option<MeteredString<'session>>,
    // Fixed arrays keep parser storage metered while allowing a safe flattened scalar view.
    pub positions: MeteredVec<'session, [f32; 3]>,
    pub normals: MeteredVec<'session, [f32; 3]>,
}

pub(crate) fn read_stl(context: &mut ParseContext<'_, '_>) -> ParseResult<()> {
    let bytes = context.primary_bytes();
    context.poll()?;
    if let Some(facets) = exact_binary_facets(bytes) {
        let parsed = binary::parse(context, bytes, facets)?;
        scene_from_one_mesh(
            context,
            parsed.material_color,
            MeshInput::from_binary(&parsed),
        )
    } else {
        let meshes = ascii::parse(context)?;
        match meshes.as_slice() {
            [mesh] => scene_from_one_mesh(context, None, MeshInput::from_parsed(mesh)),
            meshes => scene_from_parsed_meshes(context, meshes),
        }
    }
}

struct MeshInput<'input> {
    source_ordinal: u64,
    name: Option<&'input str>,
    positions: GeometryAttributeAuthoring<'input>,
    normals: GeometryAttributeAuthoring<'input>,
    colors: Option<GeometryAttributeAuthoring<'input>>,
}

impl<'input> MeshInput<'input> {
    fn from_parsed(mesh: &'input ParsedMesh<'_>) -> Self {
        Self {
            source_ordinal: mesh.source_ordinal,
            name: mesh.name.as_ref().map(MeteredString::as_str),
            positions: GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                mesh.positions.as_slice().as_flattened(),
                Presence::Absent,
            ),
            normals: GeometryAttributeAuthoring::f32(
                AttributeSemantic::Normal,
                AttributeDomain::Face,
                3,
                mesh.normals.as_slice().as_flattened(),
                Presence::Absent,
            ),
            colors: None,
        }
    }

    fn from_binary(mesh: &'input binary::BinaryStl<'_>) -> Self {
        Self {
            source_ordinal: 0,
            name: Some(binary::MESH_NAME),
            positions: GeometryAttributeAuthoring::f32_source(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                mesh.positions.logical_count(),
                &mesh.positions,
            ),
            normals: GeometryAttributeAuthoring::f32_source(
                AttributeSemantic::Normal,
                AttributeDomain::Face,
                3,
                mesh.normals.logical_count(),
                &mesh.normals,
            ),
            colors: mesh.colors.as_ref().map(|colors| {
                GeometryAttributeAuthoring::f32_source(
                    AttributeSemantic::Color(0),
                    AttributeDomain::Face,
                    4,
                    colors.logical_count(),
                    colors,
                )
            }),
        }
    }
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

fn default_material(
    context: &mut ParseContext<'_, '_>,
    material_color: Option<Color>,
    has_face_colors: bool,
) -> ParseResult<MaterialAuthoring<'static>> {
    let shading_model = ShadingModel::Unspecified;
    let alpha_mode = if material_color.is_some_and(|color| color.a < 1.0) {
        AlphaMode::Blend
    } else {
        AlphaMode::Opaque
    };
    let base_color = if has_face_colors {
        Color::WHITE
    } else {
        material_color.unwrap_or(Color::WHITE)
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
    context.charge(
        ImportWorkClass::CanonicalStringBytes,
        usize_amount(context, MATERIAL_NAME.len(), "stl-material-name")?,
    )?;
    Ok(material)
}

fn declare_mesh(
    context: &mut ParseContext<'_, '_>,
    name: Option<&str>,
    attribute_stream_count: u64,
) -> ParseResult<()> {
    let canonical_name_bytes = name
        .map_or(0, str::len)
        .checked_mul(2)
        .ok_or_else(|| context.allocation_failure("stl-string-byte-counter"))?;
    context.charge_batch([
        (
            ImportWorkClass::CanonicalStringBytes,
            usize_amount(context, canonical_name_bytes, "stl-canonical-string-bytes")?,
        ),
        (ImportWorkClass::Primitives, 1),
        (ImportWorkClass::AttributeStreams, attribute_stream_count),
        (ImportWorkClass::GraphNodes, 1),
        (ImportWorkClass::GraphEdges, 1),
    ])
}

fn scene_from_one_mesh<'input>(
    context: &mut ParseContext<'_, '_>,
    material_color: Option<Color>,
    mesh: MeshInput<'input>,
) -> ParseResult<()> {
    context.poll()?;
    let materials = [default_material(
        context,
        material_color,
        mesh.colors.is_some(),
    )?];
    let attribute_count: u32 = if mesh.colors.is_some() { 3 } else { 2 };
    declare_mesh(context, mesh.name, u64::from(attribute_count))?;
    let node_id = NodeLocalId::new(0);
    let mut node = NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Absent,
        Presence::Absent,
    );
    let mut logical_mesh = GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1));
    if let Some(name) = mesh.name {
        node = node.with_name(name);
        logical_mesh = logical_mesh.with_name(name);
    }
    let roots = [node_id];
    let nodes = [node];
    let logical_meshes = [logical_mesh];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        baozi_import::authoring::MaterialAssignment::ImplicitDefault(MaterialLocalId::new(0)),
        AuthoringRange::new(0, attribute_count),
    )];
    let mesh_instances = [GeometryMeshInstanceAuthoring::new(
        node_id,
        LogicalMeshLocalId::new(0),
    )];
    let scene_space = SceneSpace::UNKNOWN;
    let spatial = SpatialAuthoringBatch::new(&scene_space, &[], &[]);
    let node_batch = NodeAuthoringBatch::new(Presence::Present(&roots), &nodes);
    let appearance = AppearanceAuthoringBatch::new(&[], &[], &[], &[], &materials);
    let (resource_identity, resource_stability) = profile_resource_identity(context)?;
    let resources = [ObservedResourceAuthoring::session_opaque(
        &resource_identity,
        resource_stability,
    )];
    let format = FormatId::new(FORMAT_ID)
        .map_err(|_| context.allocation_failure("stl-profile-format-id"))?;
    let locator = SourceObjectLocator::indexed(SourceObjectKind::Mesh, mesh.source_ordinal);
    let source_identities = [SourceIdentityAuthoring::new(
        ResourceIdentityLocalId::new(0),
        &format,
        &locator,
    )];
    let source = SourceIdentityLocalId::new(0);
    let source_origins = [
        SourceOriginAuthoring::new(ProfileOwner::LogicalMesh(0), source),
        SourceOriginAuthoring::new(ProfileOwner::Primitive(0), source),
    ];
    let profile = ProfileAuthoringBatch::new(
        &resources,
        &source_identities,
        MetadataAuthoringBatch::empty(),
    )
    .with_source_origins(&source_origins);
    let mut submit = |attributes: &[GeometryAttributeAuthoring<'input>]| {
        context.submit_complete(SceneAuthoringBatch::new(
            spatial,
            node_batch,
            appearance,
            GeometryAuthoringBatch::new(&logical_meshes, &primitives, attributes, &mesh_instances),
            DeformationAuthoringBatch::empty(),
            AnimationAuthoringBatch::empty(),
            profile,
        ))
    };
    match mesh.colors {
        Some(colors) => submit(&[mesh.positions, mesh.normals, colors]),
        None => submit(&[mesh.positions, mesh.normals]),
    }
}

fn authoring_tables<'session, 'input>(
    context: &mut ParseContext<'session, '_>,
    meshes: &'input [ParsedMesh<'session>],
) -> ParseResult<SceneTables<'session, 'input>> {
    if meshes.is_empty() {
        return Err(context.format_failure(StlFailure::content(
            StlFailureCode::EmptyGeometry,
            "document",
            "no-non-empty-solids-or-facets",
        )));
    }
    context.poll()?;
    let material = default_material(context, None, false)?;
    let mut materials = context.vec("stl-authoring-materials");
    context.push(&mut materials, material)?;

    let mut roots = context.vec("stl-authoring-roots");
    let mut nodes = context.vec("stl-authoring-nodes");
    let mut logical_meshes = context.vec("stl-authoring-logical-meshes");
    let mut primitives = context.vec("stl-authoring-primitives");
    let mut attributes = context.vec("stl-authoring-attributes");
    let mut mesh_instances = context.vec("stl-authoring-mesh-instances");

    for (mesh_index, parsed) in meshes.iter().enumerate() {
        let mesh = MeshInput::from_parsed(parsed);
        let local_id = u32::try_from(mesh_index)
            .map_err(|_| context.allocation_failure("stl-authoring-local-id"))?;
        declare_mesh(context, mesh.name, 2)?;
        let attribute_offset = u32::try_from(attributes.len())
            .map_err(|_| context.allocation_failure("stl-authoring-attribute-offset"))?;
        let attribute_range = AuthoringRange::new(attribute_offset, 2);
        context.push(&mut attributes, mesh.positions)?;
        context.push(&mut attributes, mesh.normals)?;
        let primitive_offset = u32::try_from(primitives.len())
            .map_err(|_| context.allocation_failure("stl-authoring-primitive-offset"))?;
        let mut logical_mesh =
            GeometryLogicalMeshAuthoring::new(AuthoringRange::new(primitive_offset, 1));
        if let Some(name) = mesh.name {
            logical_mesh = logical_mesh.with_name(name);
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
        if let Some(name) = mesh.name {
            node = node.with_name(name);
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

fn scene_from_parsed_meshes<'session>(
    context: &mut ParseContext<'session, '_>,
    meshes: &[ParsedMesh<'session>],
) -> ParseResult<()> {
    let SceneTables {
        materials,
        roots,
        nodes,
        logical_meshes,
        primitives,
        attributes,
        mesh_instances,
    } = authoring_tables(context, meshes)?;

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
    for mesh in meshes {
        context.push(
            &mut locators,
            SourceObjectLocator::indexed(SourceObjectKind::Mesh, mesh.source_ordinal),
        )?;
    }
    let mut source_identities = context.vec("stl-source-identities");
    let mut source_origins = context.vec("stl-source-origins");
    for (index, locator) in locators.as_slice().iter().enumerate() {
        let source_index = profile_index(context, index)?;
        context.push(
            &mut source_identities,
            SourceIdentityAuthoring::new(ResourceIdentityLocalId::new(0), &format, locator),
        )?;
        let source = SourceIdentityLocalId::new(source_index);
        for owner in [
            ProfileOwner::LogicalMesh(source_index),
            ProfileOwner::Primitive(source_index),
        ] {
            context.push(
                &mut source_origins,
                SourceOriginAuthoring::new(owner, source),
            )?;
        }
    }
    let profile = ProfileAuthoringBatch::new(
        &resources,
        source_identities.as_slice(),
        MetadataAuthoringBatch::empty(),
    )
    .with_source_origins(source_origins.as_slice());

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
