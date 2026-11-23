//! Registers a format containing a four-byte tag and one F32 triangle.

use baozi::{FormatId, Importer, MaterialAssignment};
use baozi_import::authoring::{
    AttributeDomain, AttributeSemantic, AuthoredTransform, AuthoringRange,
    GeometryAttributeAuthoring, GeometryLogicalMeshAuthoring, GeometryMeshInstanceAuthoring,
    GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, LogicalMeshLocalId, NodeAuthoringNode,
    NodeLocalId, Presence, SceneAuthoringBatch,
};
use baozi_import::{
    CapabilityStatus, CompiledOptions, DetectionInconclusive, DetectionOutcome, DetectionResult,
    DetectionScope, Format, FormatCapability, FormatDescriptor, FormatEncoding,
    FormatFailureEvidenceProducer, NoFormatOptions, OptionCompileError, ParseContext, ParseResult,
    Probe, ReadConfidence, ReadHint, RegistryBuildScope,
};

const TAG: &[u8; 4] = b"TRI1";

struct TriangleFormat;

struct InvalidTriangle;

impl FormatFailureEvidenceProducer for InvalidTriangle {
    fn code(&self) -> &str {
        "triangle.invalid_payload"
    }
}

impl Format for TriangleFormat {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(FormatId::new("example.triangle").unwrap(), "F32 triangle")
            .extensions(["tri"])
            .encoding(FormatEncoding::Binary)
            .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
            .build()
            .unwrap()
    }

    fn detect(
        &self,
        probe: &Probe<'_>,
        _: &ReadHint,
        scope: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        scope.with_work(4, || {
            Ok(if probe.bytes().starts_with(TAG) {
                DetectionOutcome::Match(ReadConfidence::Certain)
            } else if !probe.is_complete() && TAG.starts_with(probe.bytes()) {
                DetectionOutcome::Inconclusive(DetectionInconclusive::ProbeExhausted)
            } else {
                DetectionOutcome::NoMatch
            })
        })
    }

    fn parse(&self, _: &Self::Options, context: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        let payload = context
            .primary_bytes()
            .strip_prefix(TAG)
            .and_then(|payload| <&[u8; 36]>::try_from(payload).ok())
            .ok_or_else(|| context.format_failure(InvalidTriangle))?;
        let (scalars, _) = payload.as_chunks::<4>();
        let positions: [f32; 9] = std::array::from_fn(|index| f32::from_le_bytes(scalars[index]));

        let root = NodeLocalId::new(0);
        let nodes = [NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        )];
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
        let instances = [GeometryMeshInstanceAuthoring::new(
            root,
            LogicalMeshLocalId::new(0),
        )];
        let primitives = [GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Absent,
            MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 1),
        )];
        let mut attributes = [GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        )];
        context.submit(
            SceneAuthoringBatch::from_nodes(Presence::Present(&[root]), &nodes).with_geometry(
                &meshes,
                &primitives,
                &mut attributes,
                &instances,
            ),
        )
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut builder = Importer::builder();
    builder.register(TriangleFormat)?;
    let importer = builder.build()?;
    let mut bytes = TAG.to_vec();
    bytes.extend(
        [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    let report = importer.read_bytes("example.tri", &bytes)?;
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(primitive.vertex_count(), 3);
    assert!(report.diagnostics().is_empty());
    assert!(importer.read_bytes("truncated.tri", TAG).is_err());
    Ok(())
}
