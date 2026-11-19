use crate::detect::exact_binary_facets;
use crate::error::{StlFailure, StlFailureCode};
use crate::{ascii, binary};
use baozi_import::authoring::{
    AlphaMode, AttributeDomain, AttributeSemantic, AuthoredTransform, AuthoringRange, Color,
    GeometryAttributeAuthoring, GeometryLogicalMeshAuthoring, GeometryMeshInstanceAuthoring,
    GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, LogicalMeshLocalId, MaterialAuthoring,
    MaterialFactors, MaterialLocalId, MetadataAuthoringBatch, NodeAuthoringNode, NodeLocalId,
    PbrMetallicRoughnessFactors, Presence, ProfileAuthoringBatch, ProfileOwner,
    ResourceIdentityLocalId, ShadingModel, SourceIdentityAuthoring, SourceIdentityLocalId,
    SourceObjectKind, SourceObjectLocator, SourceOriginAuthoring, StaticSceneBuilder,
};
use baozi_import::{
    ImportWorkClass, MeteredString, MeteredVec, ParseContext, ParseFailure, ParseResult,
};

const MATERIAL_NAME: &str = "STL Default Material";

pub(crate) struct ParsedMesh<'session> {
    pub source_ordinal: u64,
    pub name: Option<MeteredString<'session>>,
    // Completed arrays move into owned attributes at the geometry handoff.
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
        let mut meshes = ascii::parse(context)?;
        match meshes.as_mut_slice() {
            [mesh] => {
                let input = MeshInput::from_parsed(context, mesh)?;
                scene_from_one_mesh(context, None, input)
            }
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
    fn from_parsed<'session>(
        context: &mut ParseContext<'session, '_>,
        mesh: &'input mut ParsedMesh<'session>,
    ) -> ParseResult<Self> {
        let ParsedMesh {
            source_ordinal,
            name,
            positions,
            normals,
        } = mesh;
        #[cfg(test)]
        crate::control_tests::ascii_buffers_finished(positions.as_slice(), normals.as_slice());
        // Leave only zero-capacity scratch while names remain borrowed through submission.
        let positions = std::mem::replace(positions, context.vec("stl-ascii-positions"));
        let normals = std::mem::replace(normals, context.vec("stl-ascii-normals"));
        Ok(Self {
            source_ordinal: *source_ordinal,
            name: name.as_ref().map(MeteredString::as_str),
            positions: GeometryAttributeAuthoring::owned_f32x3(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                context.bind_geometry_f32x3(positions)?,
            ),
            normals: GeometryAttributeAuthoring::owned_f32x3(
                AttributeSemantic::Normal,
                AttributeDomain::Face,
                context.bind_geometry_f32x3(normals)?,
            ),
            colors: None,
        })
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
    Ok(material)
}

fn declare_mesh(
    context: &mut ParseContext<'_, '_>,
    attribute_stream_count: u64,
) -> ParseResult<()> {
    context.charge_batch([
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
    declare_mesh(context, u64::from(attribute_count))?;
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
    let format = context.selected_format_id();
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
    let profile =
        ProfileAuthoringBatch::new(&[], &source_identities, MetadataAuthoringBatch::empty())
            .with_source_origins(&source_origins);
    let builder = StaticSceneBuilder::new(Presence::Present(&roots), &nodes)
        .with_appearance(&[], &[], &[], &[], &materials)
        .with_profile(profile);
    match mesh.colors {
        Some(colors) => {
            let mut attributes = [mesh.positions, mesh.normals, colors];
            context.submit(builder.with_geometry(
                &logical_meshes,
                &primitives,
                &mut attributes,
                &mesh_instances,
            ))
        }
        None => {
            let mut attributes = [mesh.positions, mesh.normals];
            context.submit(builder.with_geometry(
                &logical_meshes,
                &primitives,
                &mut attributes,
                &mesh_instances,
            ))
        }
    }
}

fn authoring_tables<'session, 'input>(
    context: &mut ParseContext<'session, '_>,
    meshes: &'input mut [ParsedMesh<'session>],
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

    for (mesh_index, parsed) in meshes.iter_mut().enumerate() {
        let mesh = MeshInput::from_parsed(context, parsed)?;
        let local_id = u32::try_from(mesh_index)
            .map_err(|_| context.allocation_failure("stl-authoring-local-id"))?;
        declare_mesh(context, 2)?;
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
    meshes: &mut [ParsedMesh<'session>],
) -> ParseResult<()> {
    let format = context.selected_format_id();
    let mut locators = context.vec("stl-source-locators");
    for mesh in meshes.iter() {
        context.push(
            &mut locators,
            SourceObjectLocator::indexed(SourceObjectKind::Mesh, mesh.source_ordinal),
        )?;
    }
    let SceneTables {
        materials,
        roots,
        nodes,
        logical_meshes,
        primitives,
        mut attributes,
        mesh_instances,
    } = authoring_tables(context, meshes)?;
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
        &[],
        source_identities.as_slice(),
        MetadataAuthoringBatch::empty(),
    )
    .with_source_origins(source_origins.as_slice());

    context.submit(
        StaticSceneBuilder::new(Presence::Present(roots.as_slice()), nodes.as_slice())
            .with_geometry(
                logical_meshes.as_slice(),
                primitives.as_slice(),
                attributes.as_mut_slice(),
                mesh_instances.as_slice(),
            )
            .with_appearance(&[], &[], &[], &[], materials.as_slice())
            .with_profile(profile),
    )
}

fn profile_index(context: &ParseContext<'_, '_>, index: usize) -> Result<u32, ParseFailure> {
    u32::try_from(index).map_err(|_| context.allocation_failure("stl-profile-owner-index"))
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
