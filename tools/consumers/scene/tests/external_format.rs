use baozi::{
    AssetIo, AssetOpenError, AssetOpenErrorKind, AssetPath, AttributeData, AttributeDomain,
    AuthorityDomain, CancellationToken, DetectionFailure, DiagnosticDetailValue,
    DiagnosticSeverity, Error, FormatFailureDetailValue, ImportCause, ImportConfigOverlay,
    ImportFailure, ImportLossKind, ImportOperationControl, ImportPhase, ImportPlan,
    ImportProgressPhase, ImportProgressUnit, ImportReport, ImportRequest, ImportRequestLayer,
    Importer, LossPolicy, MemoryAssetIo, OpenedAsset, OptionCompileLimits, PrimitiveRef,
    ProgressDecision, ProgressEvent, RequestError, SceneLookupError, SceneValidationError,
    ScopeAbortCause, TextureRole,
};
use baozi_external_format_fixture::{
    ExternalFormat, FORMAT_ID, format_id, option_schema, vertex_cap,
};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

const MODEL: &[u8] = include_bytes!("../fixtures/external-format/fixtures/model.bxscene");
const MATERIAL: &[u8] = include_bytes!("../fixtures/external-format/fixtures/paint.mtl");
const IMAGE: &[u8] = include_bytes!("../fixtures/external-format/fixtures/paint.bin");
const DECOY: &[u8] = include_bytes!("../fixtures/external-format/fixtures/decoy.bin");
const SOURCE: &str = "models/model.unhelpful";
const MATERIAL_PATH: &str = "models/materials/paint.mtl";
const IMAGE_PATH: &str = "models/materials/textures/paint.bin";
const DECOY_PATH: &str = "models/textures/paint.bin";
const POSITIONS: [[f64; 3]; 4] = [
    [-0.0, 0.0, -0.0],
    [16_777_217.0, 0.0, 0.0],
    [16_777_217.0, 1.0, -0.0],
    [0.0, 1.0, 0.0],
];
const UVS: [[f64; 2]; 6] = [
    [-0.0, 0.0],
    [1.0, 0.0],
    [1.0, 1.0],
    [9.0, 8.0],
    [1.0, 1.0],
    [0.0, 1.0],
];
const INDICES: [u32; 6] = [0, 1, 2, 0, 2, 3];

struct CountingIo {
    memory: MemoryAssetIo,
    opened: Mutex<Vec<String>>,
}

impl CountingIo {
    fn new(model: &[u8], material: &[u8], image: bool) -> Self {
        let memory = MemoryAssetIo::new();
        for (path, bytes) in [
            (SOURCE, model),
            (MATERIAL_PATH, material),
            (DECOY_PATH, DECOY),
        ] {
            memory
                .try_insert(AssetPath::new(path).unwrap(), Arc::from(bytes))
                .unwrap();
        }
        if image {
            memory
                .try_insert(AssetPath::new(IMAGE_PATH).unwrap(), Arc::from(IMAGE))
                .unwrap();
        }
        Self {
            memory,
            opened: Mutex::new(Vec::new()),
        }
    }

    fn opened(&self) -> Vec<String> {
        self.opened.lock().unwrap().clone()
    }
}

impl AssetIo for CountingIo {
    fn authority_domain(&self) -> AuthorityDomain {
        self.memory.authority_domain()
    }

    fn open(&self, path: &AssetPath) -> Result<OpenedAsset, AssetOpenError> {
        self.opened.lock().unwrap().push(path.as_str().to_owned());
        self.memory.open(path)
    }
}

fn importer() -> Importer {
    let mut builder = Importer::builder();
    builder.register(ExternalFormat).unwrap();
    let importer = builder.build().unwrap();
    assert_eq!(
        importer
            .formats()
            .map(|format| format.id().as_str())
            .collect::<Vec<_>>(),
        [FORMAT_ID]
    );
    importer
}

fn plan(importer: &Importer, request: &ImportRequest) -> ImportPlan {
    importer
        .plan(request, OptionCompileLimits::default())
        .unwrap()
}

fn read(plan: &ImportPlan, io: &CountingIo) -> ImportReport {
    plan.read_asset(
        io,
        AssetPath::new(SOURCE).unwrap(),
        ImportOperationControl::default(),
    )
    .expect("independent binary format must import")
}

fn failed(plan: &ImportPlan, io: &CountingIo, control: ImportOperationControl) -> ImportFailure {
    plan.read_asset(io, AssetPath::new(SOURCE).unwrap(), control)
        .unwrap_err()
        .into_operation_failure()
        .unwrap()
}

fn assert_format(failure: &ImportFailure, code: &str) {
    let ImportCause::Format(envelope) = failure.cause() else {
        panic!("expected {code}, got {:?}", failure.cause());
    };
    assert_eq!(envelope.code(), code);
}

fn assert_bits(values: &[f64], expected: &[f64]) {
    assert_eq!(
        values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        expected.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
    );
}

// Explicit application indexing uses the exact Position+CornerUV tuple, preserving seams.
// The small fixture needs no postprocess crate or format-private sampler.
fn copy_indexed(primitive: PrimitiveRef<'_>) -> (Vec<[f64; 5]>, Vec<u32>) {
    let AttributeData::DenseF64 {
        lanes: 3,
        values: positions,
    } = primitive.positions().unwrap().data()
    else {
        panic!("F64 positions expected");
    };
    let AttributeData::DenseF64 {
        lanes: 2,
        values: uvs,
    } = primitive
        .texcoords(0, AttributeDomain::Corner)
        .unwrap()
        .data()
    else {
        panic!("F64 Corner UV expected");
    };
    let mut tuples: Vec<[f64; 5]> = Vec::new();
    let mut indices = Vec::new();
    for (corner, &vertex) in primitive.indices().unwrap().iter().enumerate() {
        let position = &positions[vertex as usize * 3..][..3];
        let uv = &uvs[corner * 2..][..2];
        let value = [position[0], position[1], position[2], uv[0], uv[1]];
        let index = if let Some(index) = tuples
            .iter()
            .position(|tuple| tuple.map(f64::to_bits) == value.map(f64::to_bits))
        {
            index
        } else {
            tuples.push(value);
            tuples.len() - 1
        };
        indices.push(index as u32);
    }
    (tuples, indices)
}

#[test]
fn nested_dependencies_share_one_image_and_copied_indexed_buffers_outlive_every_owner() {
    let (vertices, indices, encoded_image) = {
        let importer = importer();
        let plan = plan(&importer, &ImportRequest::new());
        let io = CountingIo::new(MODEL, MATERIAL, true);
        let report = read(&plan, &io);
        assert!(report.loss_evidence().is_empty());
        assert!(report.diagnostics().is_empty());
        assert_eq!(io.opened(), [SOURCE, MATERIAL_PATH, IMAGE_PATH]);
        assert_eq!(report.scene().image_count(), 1);
        assert_eq!(report.scene().textures().len(), 1);
        let primitive = report
            .scene()
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap();
        assert_eq!(primitive.vertex_count(), 4);
        assert_eq!(primitive.face_count(), 2);
        assert_eq!(primitive.indices(), Some(INDICES.as_slice()));
        let AttributeData::DenseF64 { lanes: 3, values } = primitive.positions().unwrap().data()
        else {
            panic!("F64 positions");
        };
        assert_bits(values, POSITIONS.as_flattened());
        let AttributeData::DenseF64 { lanes: 2, values } = primitive
            .texcoords(0, AttributeDomain::Corner)
            .unwrap()
            .data()
        else {
            panic!("F64 Corner UV");
        };
        assert_bits(values, UVS.as_flattened());
        let material = primitive.authored_material().unwrap();
        let bindings = material.bindings().collect::<Vec<_>>();
        assert_eq!(
            bindings
                .iter()
                .map(|binding| binding.role())
                .collect::<Vec<_>>(),
            [TextureRole::Diffuse, TextureRole::Specular]
        );
        assert_eq!(bindings[0].texture().id(), bindings[1].texture().id());
        assert_eq!(bindings[0].texture().image().encoded_bytes(), IMAGE);
        let image = bindings[0].texture().image();
        assert!(
            report
                .scene()
                .source_origin(image.metadata_owner())
                .unwrap()
                .is_none()
        );
        assert!(
            report
                .scene()
                .profile_resources()
                .any(|resource| resource.identity() == IMAGE_PATH)
        );
        let sampler = bindings[0].texture().sampler();
        assert_eq!(sampler.state(), baozi::SamplerState::CANONICAL_DEFAULT);
        assert!(sampler.is_implicit_default());
        let (vertices, indices) = copy_indexed(primitive);
        let reimport = read(&plan, &io);
        assert!(matches!(
            reimport.scene().primitive(primitive.id()),
            Err(SceneLookupError::GenerationMismatch { .. })
        ));
        (vertices, indices, image.encoded_bytes().to_vec())
    };
    // IO, importer, plan, report and Scene have all been dropped before these observations.
    assert_eq!(indices, [0, 1, 2, 3, 2, 4]);
    assert_eq!(vertices.len(), 5);
    for (corner, &index) in indices.iter().enumerate() {
        let position = POSITIONS[INDICES[corner] as usize];
        let uv = UVS[corner];
        assert_bits(
            &vertices[index as usize],
            &[position[0], position[1], position[2], uv[0], uv[1]],
        );
    }
    assert_eq!(encoded_image, IMAGE);
}

#[test]
fn sidecar_text_warning_retains_its_source_span_and_fields() {
    const NOTE_PATH: &str = "models/advisory.txt";
    let importer = importer();
    let plan = plan(&importer, &ImportRequest::new());
    let mut model = MODEL.to_vec();
    model[5] = 4;
    let io = CountingIo::new(&model, MATERIAL, true);
    io.memory
        .try_insert(
            AssetPath::new(NOTE_PATH).unwrap(),
            Arc::from(b"\xef\xbb\xbfBXNT\r\nnote legacy\r\n".as_slice()),
        )
        .unwrap();
    let report = read(&plan, &io);
    assert_eq!(io.opened(), [SOURCE, MATERIAL_PATH, IMAGE_PATH, NOTE_PATH]);
    assert_eq!(report.scene().primitive_count(), 1);
    assert!(report.loss_evidence().is_empty());
    let [diagnostic] = report.diagnostics() else {
        panic!("one advisory diagnostic expected");
    };
    assert_eq!(diagnostic.severity(), DiagnosticSeverity::Warning);
    assert_eq!(diagnostic.code().as_str(), "external.advisory_note");
    assert_eq!(diagnostic.phase(), ImportProgressPhase::Decode);
    assert_eq!(diagnostic.source().as_str(), NOTE_PATH);
    let range = diagnostic.byte_range().unwrap();
    assert_eq!((range.start(), range.end()), (14, 20));
    let location = diagnostic.line_column().unwrap();
    assert_eq!((location.line(), location.column()), (2, 6));
    assert_eq!(diagnostic.object_path(), Some("/note"));
    let [detail] = diagnostic.details() else {
        panic!("one advisory detail expected");
    };
    assert_eq!(detail.key(), "advisory");
    assert_eq!(detail.value(), &DiagnosticDetailValue::Boolean(true));
}

fn position_offset() -> usize {
    16 + usize::from(u16::from_le_bytes(MODEL[14..16].try_into().unwrap()))
}

#[test]
fn actual_counts_scalars_and_magic_determine_the_imported_scene() {
    let importer = importer();
    let plan = plan(&importer, &ImportRequest::new());
    let mut bytes = MODEL.to_vec();
    bytes[6..10].copy_from_slice(&3_u32.to_le_bytes());
    let start = position_offset();
    bytes.drain(start + 3 * 24..start + 4 * 24);
    bytes[start + 3 * 24 + 5 * 4..][..4].copy_from_slice(&1_u32.to_le_bytes());
    bytes[start + 24..][..8].copy_from_slice(&42.25_f64.to_le_bytes());
    let uv = start + 3 * 24 + 6 * 4;
    bytes[uv..][..8].copy_from_slice(&(-0.25_f64).to_le_bytes());
    let report = read(&plan, &CountingIo::new(&bytes, MATERIAL, true));
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(primitive.vertex_count(), 3);
    let AttributeData::DenseF64 { lanes: 3, values } = primitive.positions().unwrap().data() else {
        panic!("F64 positions");
    };
    assert_eq!(values[3].to_bits(), 42.25_f64.to_bits());
    let AttributeData::DenseF64 { lanes: 2, values } = primitive
        .texcoords(0, AttributeDomain::Corner)
        .unwrap()
        .data()
    else {
        panic!("F64 Corner UV");
    };
    assert_eq!(values[0].to_bits(), (-0.25_f64).to_bits());
    assert_eq!(primitive.indices().unwrap(), &[0, 1, 2, 0, 2, 1]);

    let mut wrong_version = MODEL.to_vec();
    wrong_version[4] = 2;
    let failure = failed(
        &plan,
        &CountingIo::new(&wrong_version, MATERIAL, true),
        ImportOperationControl::default(),
    );
    assert_format(&failure, "external.invalid_header");

    let request = ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
        ImportConfigOverlay::default()
            .with_format_selection(baozi::FormatSelection::Forced(format_id())),
    ));
    let plan = importer
        .plan(&request, OptionCompileLimits::default())
        .unwrap();
    bytes[0] = b'?';
    let failure = failed(
        &plan,
        &CountingIo::new(&bytes, MATERIAL, true),
        ImportOperationControl::default(),
    );
    assert!(matches!(
        failure.cause(),
        ImportCause::Detection(DetectionFailure::ForcedFormatContradiction { .. })
    ));
}

fn option_layer(cap: u32) -> ImportRequestLayer {
    ImportRequestLayer::default()
        .try_with_format_option(vertex_cap(NonZeroU32::new(cap).unwrap()).unwrap())
        .unwrap()
}

#[test]
fn typed_vertex_cap_precedence_and_malformed_options_stop_before_their_side_effects() {
    let importer = importer();
    for payload in [&[][..], &[0, 0, 0, 0][..]] {
        let io = CountingIo::new(MODEL, MATERIAL, true);
        let request = ImportRequest::new().with_caller_layer(
            ImportRequestLayer::default()
                .try_with_format_option(
                    option_schema()
                        .envelope_from_canonical_payload(payload)
                        .unwrap(),
                )
                .unwrap(),
        );
        assert!(matches!(
            importer.plan(&request, OptionCompileLimits::default()),
            Err(Error::Request(RequestError::CodecRejected { .. }))
        ));
        assert!(io.opened().is_empty());
    }
    let denied = plan(
        &importer,
        &ImportRequest::from_layers(option_layer(3), ImportRequestLayer::default()),
    );
    let io = CountingIo::new(MODEL, MATERIAL, true);
    let failure = failed(&denied, &io, ImportOperationControl::default());
    assert!(
        matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::ResourceLimit { resource: "external-vertex-cap", limit: 3 }))
    );
    assert_eq!(io.opened(), [SOURCE]);
    let allowed = plan(
        &importer,
        &ImportRequest::from_layers(option_layer(3), option_layer(4)),
    );
    read(&allowed, &CountingIo::new(MODEL, MATERIAL, true));

    let mut oversized = MODEL[..14].to_vec();
    oversized[6..10].copy_from_slice(&5_u32.to_le_bytes());
    let io = CountingIo::new(&oversized, MATERIAL, true);
    let failure = failed(
        &plan(&importer, &ImportRequest::new()),
        &io,
        ImportOperationControl::default(),
    );
    assert!(
        matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::ResourceLimit { resource: "external-vertex-cap", limit: 4 }))
    );
    assert_eq!(io.opened(), [SOURCE]);
}

#[test]
fn bad_indices_retain_typed_semantic_detail_and_truncation_never_publishes() {
    let importer = importer();
    let plan = plan(&importer, &ImportRequest::new());
    let mut bytes = MODEL.to_vec();
    let index_offset = position_offset() + 4 * 24;
    bytes[index_offset + 4 * 4..][..4].copy_from_slice(&4_u32.to_le_bytes());
    let failure = failed(
        &plan,
        &CountingIo::new(&bytes, MATERIAL, true),
        ImportOperationControl::default(),
    );
    assert_eq!(
        failure.scene_validation_error(),
        Some(&SceneValidationError::VertexIndexOutOfRange {
            primitive: 0,
            corner: 4,
            index: 4,
            vertex_count: 4
        })
    );
    let uv_offset = index_offset + INDICES.len() * 4;
    for (scalar_offset, width) in [
        (position_offset() + 8, 8),
        (index_offset + 4, 4),
        (uv_offset + (UVS.len() * 2 - 1) * 8, 8),
    ] {
        for retained_bytes in [0, 1, width - 1] {
            let io = CountingIo::new(&MODEL[..scalar_offset + retained_bytes], MATERIAL, true);
            let failure = failed(&plan, &io, ImportOperationControl::default());
            assert_format(&failure, "external.truncated");
            let ImportCause::Format(envelope) = failure.cause() else {
                unreachable!("assert_format checked the cause");
            };
            let detail = envelope
                .details()
                .iter()
                .find(|detail| detail.key() == "byte_offset")
                .expect("truncation must retain the first missing scalar's byte offset");
            assert!(matches!(
                detail.value(),
                FormatFailureDetailValue::Unsigned(offset) if offset == scalar_offset as u64
            ));
            assert_eq!(io.opened(), [SOURCE]);
        }
    }
}

#[test]
fn post_submit_format_error_retains_its_code_without_publishing() {
    let importer = importer();
    let plan = plan(&importer, &ImportRequest::new());
    let mut bytes = MODEL.to_vec();
    bytes[5] = 1;
    let failure = failed(
        &plan,
        &CountingIo::new(&bytes, MATERIAL, true),
        ImportOperationControl::default(),
    );
    assert_format(&failure, "external.after_submit");
}

#[test]
fn caught_required_failures_and_post_submit_panics_cannot_publish() {
    for exit in [2, 3] {
        let importer = importer();
        let plan = plan(&importer, &ImportRequest::new());
        let mut bytes = MODEL.to_vec();
        bytes[5] = exit;
        let io = CountingIo::new(&bytes, MATERIAL, exit != 3);
        let failure = failed(&plan, &io, ImportOperationControl::default());
        match exit {
            2 => assert!(matches!(
                failure.cause(),
                ImportCause::TrustedExtension {
                    code: "importer-panicked",
                    ..
                }
            )),
            3 => {
                let context = failure.cause().dependency_context().unwrap();
                assert_eq!(context.origin().path().as_str(), MATERIAL_PATH);
                assert_eq!(context.role().as_str(), "texture.required");
                assert_eq!(
                    context.target_identity().unwrap().path().as_str(),
                    IMAGE_PATH
                );
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn missing_optional_texture_requires_loss_authority_and_keeps_the_present_binding() {
    let mut material = MATERIAL.to_vec();
    let second = 7 + 2 + 2 + "textures/paint.bin".len();
    material[second + 1] = 1;
    let reference = second + 4;
    material[reference..].copy_from_slice(b"textures/other.bin");
    let importer = importer();
    let io = CountingIo::new(MODEL, &material, true);
    let failure = failed(
        &plan(&importer, &ImportRequest::new()),
        &io,
        ImportOperationControl::default(),
    );
    assert!(failure.optional_dependency_evidence().is_empty());
    assert!(matches!(failure.cause(), ImportCause::Scope(abort)
        if matches!(abort.cause(), ScopeAbortCause::AssetOpen(error)
            if error.kind() == AssetOpenErrorKind::NotFound)));
    assert_eq!(
        io.opened(),
        [
            SOURCE,
            MATERIAL_PATH,
            IMAGE_PATH,
            "models/materials/textures/other.bin"
        ]
    );
    let request = ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
        ImportConfigOverlay::default().with_loss_policy(
            LossPolicy::preserve_or_fail().allow(ImportLossKind::OptionalDependencyUnavailable),
        ),
    ));
    let report = read(
        &plan(&importer, &request),
        &CountingIo::new(MODEL, &material, true),
    );
    assert_eq!(report.optional_dependency_evidence().len(), 1);
    assert_eq!(
        report
            .scene()
            .materials()
            .next()
            .unwrap()
            .bindings()
            .count(),
        1
    );
    assert_eq!(
        report.scene().images().next().unwrap().encoded_bytes(),
        IMAGE
    );
}

#[test]
fn the_independent_parser_honors_cancellation_and_the_final_publication_checkpoint() {
    let importer = importer();
    let plan = plan(&importer, &ImportRequest::new());
    let io = CountingIo::new(MODEL, MATERIAL, true);
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    let failure = failed(
        &plan,
        &io,
        ImportOperationControl::default().with_cancellation(cancellation),
    );
    assert!(matches!(failure.cause(), ImportCause::Scope(abort)
    if matches!(abort.cause(), ScopeAbortCause::Control(
        baozi::ControlCause::Cancelled { origin: baozi::CancellationOrigin::Signal }
    ))));
    assert!(io.opened().is_empty());
    let control = ImportOperationControl::default().with_progress_observer(
        |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
            if event.phase() == ImportProgressPhase::Finalize {
                ProgressDecision::Cancel
            } else {
                ProgressDecision::Continue
            }
        },
    );
    let failure = failed(&plan, &CountingIo::new(MODEL, MATERIAL, true), control);
    assert!(
        matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::Control(_)))
    );
    assert_eq!(failure.last_completed().phase(), ImportPhase::Validated);
}
