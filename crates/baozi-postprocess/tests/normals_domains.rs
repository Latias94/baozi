mod common;

use baozi_core::{AttributeData, AttributeDomain, AttributeSemanticRef, FormatId};
use baozi_import::authoring::{
    AttributeSemantic, AuthoringRange, GeometryAttributeAuthoring, GeometryLogicalMeshAuthoring,
    GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, Presence, SceneAuthoringBatch,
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
    ExistingNormals, GeometryFieldEffects, NormalMode, NormalOptions, PostProcessCause,
    PostProcessControl, PostProcessOperation, PostProcessRunError, TangentIssue, TangentOptions,
    TangentPolicy, TrianglePreparationOptions, generate_normals, generate_tangents, list_vertices,
    prepare_scene_triangles, prepare_triangles,
};

#[derive(Clone, Copy)]
enum MultipleFields {
    Normals,
    Tangents,
}

#[test]
fn mixed_corner_and_face_normals_feed_one_atomic_whole_scene_tangent_pass() {
    let bytes = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n\
        vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvn 0 0 1\n\
        f 1/1/1 2/2/1 3/3/1\nf 1/1 3/3 4/4\n";
    for combined in [false, true] {
        let (mut scene, import) = common::import_obj(bytes).into_parts();
        let tangent = TangentOptions::unique_normal(0, AttributeDomain::Corner);
        let normals = prepare_scene_triangles(
            &mut scene,
            TrianglePreparationOptions {
                normals: Some(NormalOptions {
                    mode: NormalMode::Flat,
                    existing: ExistingNormals::Preserve,
                }),
                tangents: if combined {
                    TangentPolicy::Generate(tangent)
                } else {
                    TangentPolicy::Preserve
                },
                ..Default::default()
            },
            PostProcessControl::default(),
        )
        .unwrap();
        assert!(!import.matches_scene(&scene));
        assert!(normals.matches_scene(&scene));
        assert_eq!(common::geometry(&normals).field_effects().normal_writes, 1);
        if !combined {
            let generation = scene.generation();
            for domain in [
                AttributeDomain::Vertex,
                AttributeDomain::Corner,
                AttributeDomain::Face,
            ] {
                let failure = prepare_scene_triangles(
                    &mut scene,
                    TrianglePreparationOptions {
                        tangents: TangentPolicy::Generate(TangentOptions::new(
                            domain,
                            0,
                            AttributeDomain::Corner,
                        )),
                        ..Default::default()
                    },
                    PostProcessControl::default(),
                )
                .unwrap_err();
                assert!(matches!(
                    failure,
                    PostProcessRunError::Rejected {
                        cause: PostProcessCause::NormalField,
                        ..
                    }
                ));
                assert_eq!(scene.generation(), generation);
                assert!(normals.matches_scene(&scene));
            }
            let report = prepare_scene_triangles(
                &mut scene,
                TrianglePreparationOptions {
                    tangents: TangentPolicy::Generate(tangent),
                    ..Default::default()
                },
                PostProcessControl::default(),
            )
            .unwrap();
            assert_ne!(scene.generation(), generation);
            assert!(report.matches_scene(&scene));
            assert_eq!(
                common::geometry(&report).field_effects(),
                GeometryFieldEffects {
                    tangent_writes: 2,
                    ..Default::default()
                }
            );
            assert_eq!(common::geometry(&report).selected_target_count(), 2);
        } else {
            assert_eq!(common::geometry(&normals).field_effects().tangent_writes, 2);
        }
        let primitives: Vec<_> = scene.meshes().flat_map(|mesh| mesh.primitives()).collect();
        assert_eq!(primitives.len(), 2);
        for (primitive, domain) in primitives
            .iter()
            .zip([AttributeDomain::Corner, AttributeDomain::Face])
        {
            assert_eq!(
                primitive
                    .attributes()
                    .filter(|a| a.semantic() == AttributeSemanticRef::Normal)
                    .count(),
                1
            );
            let normal = primitive.normals(domain).unwrap();
            let sampled = list_vertices(*primitive)
                .unwrap()
                .attribute(AttributeSemanticRef::Normal, domain)
                .unwrap();
            let AttributeData::DenseF32 { lanes: 3, values } = normal.data() else {
                panic!("both authored and generated normals remain F32");
            };
            assert_eq!(values, [0.0, 0.0, 1.0].repeat(normal.len()));
            let tangent = primitive
                .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
                .unwrap();
            let AttributeData::DenseF32 { lanes: 4, values } = tangent.data() else {
                panic!("both paths must produce F32 Corner tangents");
            };
            assert_eq!(values, [1.0, 0.0, 0.0, 1.0].repeat(3));
            for corner in 0..3 {
                assert_eq!(
                    sampled.element(corner),
                    Some(baozi_core::AttributeElement::F32(&[0.0, 0.0, 1.0]))
                );
            }
        }
    }
}

#[test]
fn generated_face_normals_follow_output_triangles_across_multiple_polygons_and_tangent_calls() {
    let bytes = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n\
        v 0 0 0\nv 0 0 1\nv 1 0 1\nv 1 0 0\n\
        vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n\
        f 1/1 2/2 3/3 4/4\nf 5/1 6/2 7/3 8/4\n";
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
        assert_eq!(scene.primitive(input).unwrap().face_count(), 2);
        let tangent_options =
            TangentOptions::new(AttributeDomain::Face, 0, AttributeDomain::Corner);
        let report = prepare_triangles(
            &mut scene,
            &[input],
            TrianglePreparationOptions {
                normals: Some(NormalOptions {
                    mode: NormalMode::Flat,
                    ..Default::default()
                }),
                tangents: if combined {
                    TangentPolicy::Generate(tangent_options)
                } else {
                    TangentPolicy::Preserve
                },
                ..Default::default()
            },
            PostProcessControl::default(),
        )
        .unwrap();
        assert!(report.matches_scene(&scene));
        assert!(!import.matches_scene(&scene));
        let geometry = common::geometry(&report);
        assert_eq!(geometry.remaps().len(), 1);
        assert_eq!(
            common::first_remap(&report).source_face_triangle_offsets(),
            &[0, 2, 4]
        );
        assert_eq!(
            geometry.field_effects(),
            GeometryFieldEffects {
                normal_writes: 1,
                tangent_writes: usize::from(combined),
                ..Default::default()
            }
        );
        let mut target = geometry.resolve_primitive(&scene, input).unwrap().id();
        if !combined {
            let report = generate_tangents(
                &mut scene,
                target,
                tangent_options,
                PostProcessControl::default(),
            )
            .unwrap();
            assert!(report.matches_scene(&scene));
            target = common::geometry(&report)
                .resolve_primitive(&scene, target)
                .unwrap()
                .id();
        }
        let primitive = scene.primitive(target).unwrap();
        assert_eq!(primitive.face_count(), 4);
        assert_eq!(primitive.corner_count(), 12);
        assert!(primitive.normals(AttributeDomain::Vertex).is_none());
        assert!(primitive.normals(AttributeDomain::Corner).is_none());
        let normal = primitive.normals(AttributeDomain::Face).unwrap();
        assert_eq!(normal.len(), 4);
        assert!(
            scene
                .source_origin(normal.metadata_owner())
                .unwrap()
                .is_none()
        );
        let AttributeData::DenseF32 { lanes: 3, values } = normal.data() else {
            panic!("generated Face normals retain F32 rows");
        };
        let expected = [
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        assert_eq!(values.as_chunks::<3>().0, expected);
        let sampled = list_vertices(primitive)
            .unwrap()
            .attribute(AttributeSemanticRef::Normal, AttributeDomain::Face)
            .unwrap();
        let tangent = primitive
            .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
            .unwrap();
        assert_eq!(tangent.len(), 12);
        let AttributeData::DenseF32 { lanes: 4, values } = tangent.data() else {
            panic!("generated tangents retain F32 Corner rows");
        };
        for (corner, tangent) in values.as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(
                sampled.element(corner),
                Some(baozi_core::AttributeElement::F32(&expected[corner / 3]))
            );
            assert_eq!(
                *tangent,
                if corner < 6 {
                    [1.0, 0.0, 0.0, 1.0]
                } else {
                    [0.0, 0.0, 1.0, 1.0]
                }
            );
        }
    }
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
        let mut attributes = vec![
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
        if matches!(self.0, MultipleFields::Normals) {
            attributes.push(GeometryAttributeAuthoring::f32(
                AttributeSemantic::Texcoord(0),
                AttributeDomain::Vertex,
                2,
                &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
                Presence::Absent,
            ));
        }
        let primitives = [GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Absent,
            baozi_core::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, attributes.len() as u32),
        )];
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
        context.submit(
            SceneAuthoringBatch::from_nodes(Presence::Present(&[]), &[]).with_geometry(
                &meshes,
                &primitives,
                &mut attributes,
                &[],
            ),
        )
    }
}

fn import_domains(fields: MultipleFields) -> baozi_import::ImportReport {
    let mut registry = RegistryBuilder::new();
    registry.register(DomainImporter(fields)).unwrap();
    let registry = registry.freeze(RegistryBuildLimits::default()).unwrap();
    let request = ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
        ImportConfigOverlay::default().with_format_selection(FormatSelection::Forced(
            FormatId::new("org.baozi.multidomain").unwrap(),
        )),
    ));
    registry
        .plan(&request, OptionCompileLimits::default())
        .unwrap()
        .read_bytes(
            AssetPath::new("domain.fixture").unwrap(),
            b"input",
            ImportOperationControl::default(),
        )
        .expect("both domains are valid canonical input")
}

#[test]
fn unique_normal_selection_rejects_ambiguity_and_explicit_domains_remain_usable() {
    for domain in [AttributeDomain::Vertex, AttributeDomain::Corner] {
        let (mut scene, import) = import_domains(MultipleFields::Normals).into_parts();
        let target = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let generation = scene.generation();
        let failure = prepare_scene_triangles(
            &mut scene,
            TrianglePreparationOptions {
                tangents: TangentPolicy::Generate(TangentOptions::unique_normal(
                    0,
                    AttributeDomain::Vertex,
                )),
                ..Default::default()
            },
            PostProcessControl::default(),
        )
        .unwrap_err();
        assert!(matches!(failure, PostProcessRunError::Rejected {
            cause: PostProcessCause::AmbiguousNormalField { primitive, count: 2 }, ..
        } if primitive == target));
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        let report = prepare_scene_triangles(
            &mut scene,
            TrianglePreparationOptions {
                tangents: TangentPolicy::Generate(TangentOptions::new(
                    domain,
                    0,
                    AttributeDomain::Vertex,
                )),
                ..Default::default()
            },
            PostProcessControl::default(),
        )
        .unwrap();
        let primitive = common::geometry(&report)
            .resolve_primitive(&scene, target)
            .unwrap();
        assert_eq!(
            primitive
                .attributes()
                .filter(|a| a.semantic() == AttributeSemanticRef::Normal)
                .count(),
            2
        );
        let AttributeData::DenseF32 { values, .. } = primitive
            .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
            .unwrap()
            .data()
        else {
            panic!("explicit Normal domains must generate tangents");
        };
        assert_eq!(values, [1.0, 0.0, 0.0, 1.0].repeat(3));
    }
}

#[test]
fn tangent_stage_rejection_retains_the_requested_normal_operation() {
    let (mut scene, import) = common::import_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\n\
          vt 0 0\nvt 0 0\nvt 0 0\nf 1/1 2/2 3/3\n",
    )
    .into_parts();
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let options = NormalOptions {
        mode: NormalMode::Flat,
        ..Default::default()
    };
    let failure = generate_normals(
        &mut scene,
        target,
        options,
        TangentPolicy::Generate(TangentOptions::new(
            AttributeDomain::Face,
            0,
            AttributeDomain::Corner,
        )),
        PostProcessControl::default(),
    )
    .expect_err("degenerate UVs must reject the combined edit");
    let PostProcessRunError::Rejected {
        operation,
        cause: PostProcessCause::Tangent(TangentIssue::DegenerateUv { face: 0 }),
        ..
    } = &failure
    else {
        panic!("expected a tangent-stage rejection: {failure:?}");
    };
    assert_eq!(
        *operation,
        PostProcessOperation::GenerateNormals { target, options }
    );
    assert!(import.matches_scene(&scene));
    let primitive = scene.primitive(target).unwrap();
    assert!(primitive.normals(AttributeDomain::Face).is_none());
    assert!(primitive.normals(AttributeDomain::Corner).is_none());
    assert!(
        primitive
            .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
            .is_none()
    );
}

#[test]
fn valid_multiple_attribute_domains_fail_with_a_capability_error_before_replacement() {
    for fields in [MultipleFields::Normals, MultipleFields::Tangents] {
        let (mut scene, evidence) = import_domains(fields).into_parts();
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
        let options = NormalOptions {
            existing: ExistingNormals::Replace,
            ..NormalOptions::default()
        };
        let failure = generate_normals(
            &mut scene,
            target,
            options,
            TangentPolicy::Remove,
            PostProcessControl::default(),
        )
        .unwrap_err();
        assert!(evidence.matches_scene(&scene));
        assert_eq!(scene.generation(), target.generation());
        let PostProcessRunError::Rejected {
            operation, cause, ..
        } = &failure
        else {
            panic!("expected a normal rejection: {failure:?}");
        };
        assert_eq!(
            *operation,
            PostProcessOperation::GenerateNormals { target, options }
        );
        assert!(matches!(
            (fields, cause),
            (
                MultipleFields::Normals,
                PostProcessCause::MultipleNormalFields
            ) | (
                MultipleFields::Tangents,
                PostProcessCause::MultipleTangentFields
            )
        ));
    }
}
