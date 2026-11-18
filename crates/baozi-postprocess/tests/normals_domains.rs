mod common;

use baozi_core::{AttributeData, AttributeDomain, AttributeSemanticRef, FormatId};
use baozi_import::authoring::{
    AttributeSemantic, AuthoringRange, GeometryAttributeAuthoring, GeometryLogicalMeshAuthoring,
    GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, Presence, StaticSceneBuilder,
};
use baozi_import::{
    CapabilityStatus, CompiledOptions, DetectionOutcome, DetectionResult, DetectionScope, Format,
    FormatCapability, FormatDescriptor, FormatEncoding, FormatSelection, ImportConfigOverlay,
    ImportOperationControl, ImportRequest, ImportRequestLayer, NoFormatOptions, OptionCompileError,
    OptionCompileLimits, ParseContext, ParseResult, ReadConfidence, ReadHint, RegistryBuildLimits,
    RegistryBuildScope, RegistryBuilder,
};
use baozi_io::AssetPath;
use baozi_postprocess::{
    ExistingNormals, GeometryFieldEffects, NormalCause, NormalOptions, PostProcessControl,
    PostProcessOperation, PostProcessRunError, TangentOptions, TangentPolicy, generate_normals,
    generate_tangents,
};

#[derive(Clone, Copy)]
enum MultipleFields {
    Normals,
    Tangents,
}

#[test]
fn compact_smooth_normals_feed_combined_and_later_tangents() {
    let bytes = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n\
        vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\ns 1\n\
        f 1/1 2/2 3/3\nf 1/1 3/3 4/4\n";
    for combined in [false, true] {
        let (mut scene, import) = common::import_obj(bytes).into_parts();
        let input = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let options = NormalOptions::default();
        let normals = generate_normals(
            &mut scene,
            input,
            options,
            if combined {
                TangentPolicy::Generate(TangentOptions::new(
                    AttributeDomain::Corner,
                    0,
                    AttributeDomain::Corner,
                ))
            } else {
                TangentPolicy::Preserve
            },
            PostProcessControl::default(),
        )
        .unwrap();
        assert!(normals.matches_scene(&scene));
        assert!(!import.matches_scene(&scene));
        assert_eq!(
            normals.operation(),
            PostProcessOperation::GenerateNormals {
                target: input,
                options
            }
        );
        let geometry = common::geometry(&normals);
        let primitive = if combined {
            geometry.resolve_primitive(&scene, input).unwrap()
        } else {
            let target = geometry.resolve_primitive(&scene, input).unwrap().id();
            let tangents = generate_tangents(
                &mut scene,
                target,
                TangentOptions::new(AttributeDomain::Vertex, 0, AttributeDomain::Corner),
                PostProcessControl::default(),
            )
            .unwrap();
            assert!(tangents.matches_scene(&scene));
            let geometry = common::geometry(&tangents);
            assert_eq!(
                geometry.field_effects(),
                GeometryFieldEffects {
                    tangent_writes: 1,
                    ..Default::default()
                }
            );
            geometry.resolve_primitive(&scene, target).unwrap()
        };
        assert_eq!(primitive.corner_count(), 6);
        assert_eq!(primitive.indices(), Some([0, 1, 2, 0, 2, 3].as_slice()));
        assert!(primitive.normals(AttributeDomain::Corner).is_none());
        let normal = primitive.normals(AttributeDomain::Vertex).unwrap();
        assert_eq!(normal.len(), 4);
        let AttributeData::DenseF32 { lanes: 3, values } = normal.data() else {
            panic!("generated normals retain dense F32 Vertex values");
        };
        assert_eq!(values, [0.0, 0.0, 1.0].repeat(4));
        let tangent = primitive
            .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
            .unwrap();
        assert_eq!(tangent.len(), 6);
        let AttributeData::DenseF32 { lanes: 4, values } = tangent.data() else {
            panic!("generated tangents retain dense F32 Corner values");
        };
        assert_eq!(values, [1.0, 0.0, 0.0, 1.0].repeat(6));
        drop(scene);
        assert_eq!(geometry.remaps().len(), 0);
        assert_eq!(
            geometry.field_effects(),
            GeometryFieldEffects {
                normal_writes: 1,
                tangent_writes: usize::from(combined),
                ..Default::default()
            }
        );
    }
}

struct DomainImporter(MultipleFields);

impl Format for DomainImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(
            FormatId::new("org.baozi.multidomain").unwrap(),
            "Domain fixture",
        )
        .encoding(FormatEncoding::Binary)
        .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
        .build()
        .unwrap()
    }

    fn detect(
        &self,
        _probe: &baozi_import::Probe<'_>,
        _hint: &ReadHint,
        _scope: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        Ok(DetectionOutcome::Match(ReadConfidence::Certain))
    }

    fn parse(
        &self,
        _options: &Self::Options,
        context: &mut ParseContext<'_, '_>,
    ) -> ParseResult<()> {
        let positions = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let normal = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
        let tangent = [1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0];
        let (semantic, lanes, values) = match self.0 {
            MultipleFields::Normals => (AttributeSemantic::Normal, 3, normal.as_slice()),
            MultipleFields::Tangents => (AttributeSemantic::Tangent, 4, tangent.as_slice()),
        };
        let attributes = [
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &positions,
                Presence::Absent,
            ),
            GeometryAttributeAuthoring::f32(
                semantic.clone(),
                AttributeDomain::Vertex,
                lanes,
                values,
                Presence::Absent,
            ),
            GeometryAttributeAuthoring::f32(
                semantic,
                AttributeDomain::Corner,
                lanes,
                values,
                Presence::Absent,
            ),
        ];
        let primitives = [GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Absent,
            baozi_core::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 3),
        )];
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
        context.submit(
            StaticSceneBuilder::new(Presence::Present(&[]), &[]).with_geometry(
                &meshes,
                &primitives,
                &attributes,
                &[],
            ),
        )
    }
}

#[test]
fn valid_multiple_attribute_domains_fail_with_a_capability_error_before_replacement() {
    for fields in [MultipleFields::Normals, MultipleFields::Tangents] {
        let mut registry = RegistryBuilder::new();
        registry.register(DomainImporter(fields)).unwrap();
        let registry = registry.freeze(RegistryBuildLimits::default()).unwrap();
        let request = ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
            ImportConfigOverlay::default().with_format_selection(FormatSelection::Forced(
                FormatId::new("org.baozi.multidomain").unwrap(),
            )),
        ));
        let request = registry
            .plan(&request, OptionCompileLimits::default())
            .unwrap();
        let (mut scene, evidence) = request
            .read_bytes(
                AssetPath::new("domain.fixture").unwrap(),
                b"input",
                ImportOperationControl::default(),
            )
            .expect("both domains are valid canonical input")
            .into_parts();
        let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
        let target = primitive.id();
        let semantic = match fields {
            MultipleFields::Normals => AttributeSemanticRef::Normal,
            MultipleFields::Tangents => AttributeSemanticRef::Tangent,
        };
        assert_eq!(
            primitive
                .attributes()
                .filter(|attribute| attribute.semantic() == semantic)
                .count(),
            2
        );
        let failure = generate_normals(
            &mut scene,
            target,
            NormalOptions {
                existing: ExistingNormals::Replace,

                ..NormalOptions::default()
            },
            baozi_postprocess::TangentPolicy::Remove,
            PostProcessControl::default(),
        )
        .unwrap_err();
        assert!(evidence.matches_scene(&scene));
        assert_eq!(scene.generation(), target.generation());
        let PostProcessRunError::Normals { failure } = &failure else {
            panic!("normal failure");
        };
        assert!(matches!(
            (fields, failure.cause()),
            (MultipleFields::Normals, NormalCause::MultipleNormalFields)
                | (MultipleFields::Tangents, NormalCause::MultipleTangentFields)
        ));
        assert!(failure.resources().is_some());
    }
}
