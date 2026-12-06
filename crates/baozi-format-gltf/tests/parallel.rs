#![cfg(all(feature = "parallel", not(target_family = "wasm")))]

use std::mem::{size_of, size_of_val};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use baozi_core::{AnimationValues, Positions, Primitive};
use baozi_format_gltf::{
    DracoAttributeRequest, DracoDecodeRequest, DracoDecodedAccessor, DracoDecodedPrimitive,
    DracoDecoder, GltfImporter, GltfOptions, GltfSceneSelection, GltfStrictPreset,
};
use baozi_import::{
    CancellationToken, DiagnosticSubject, FormatRegistry, ImportError, ImportErrorKind,
    ImportLimits, ImportMode, ImportOptions, ImportReport, Importer, Severity,
};
use rayon::{ThreadPool, ThreadPoolBuilder};
use serde_json::{Value, json};

const DRACO: &str = "KHR_draco_mesh_compression";

#[derive(Default)]
struct Fixture {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    primitives: Vec<Value>,
}

impl Fixture {
    fn view(&mut self, bytes: impl IntoIterator<Item = u8>) -> usize {
        let start = self.bytes.len().next_multiple_of(4);
        self.bytes.resize(start, 0);
        self.bytes.extend(bytes);
        let index = self.views.len();
        self.views.push(json!({
            "buffer": 0, "byteOffset": start, "byteLength": self.bytes.len() - start
        }));
        index
    }

    fn accessor(&mut self, value: Value) -> usize {
        let index = self.accessors.len();
        self.accessors.push(value);
        index
    }

    fn position(&mut self, rows: [[f32; 3]; 3]) -> usize {
        let view = self.view(rows.into_iter().flatten().flat_map(f32::to_le_bytes));
        self.accessor(json!({
            "bufferView": view, "componentType": 5126, "type": "VEC3", "count": 3
        }))
    }

    fn draco(&mut self, marker: u8) {
        let view = self.view([marker]);
        let accessor = self.accessor(json!({
            "componentType": 5126, "type": "VEC3", "count": 3,
            "min": [0, 0, 0], "max": [1, 1, marker]
        }));
        self.primitives.push(json!({
            "attributes": {"POSITION": accessor},
            "extensions": {(DRACO): {"bufferView": view, "attributes": {"POSITION": 0}}}
        }));
    }

    fn finish(self, configure: impl FnOnce(&mut Value)) -> Vec<u8> {
        let mut json = json!({
            "asset": {"version": "2.0"}, "scene": 0,
            "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
            "buffers": [{"byteLength": self.bytes.len()}], "bufferViews": self.views,
            "accessors": self.accessors, "meshes": [{"primitives": self.primitives}]
        });
        configure(&mut json);
        let mut json = serde_json::to_vec(&json).unwrap();
        let mut bin = self.bytes;
        json.resize(json.len().next_multiple_of(4), b' ');
        bin.resize(bin.len().next_multiple_of(4), 0);
        let mut glb = b"glTF\x02\0\0\0".to_vec();
        glb.extend(((28 + json.len() + bin.len()) as u32).to_le_bytes());
        glb.extend((json.len() as u32).to_le_bytes());
        glb.extend(b"JSON");
        glb.extend(json);
        glb.extend((bin.len() as u32).to_le_bytes());
        glb.extend(b"BIN\0");
        glb.extend(bin);
        glb
    }
}

fn pool() -> Arc<ThreadPool> {
    Arc::new(ThreadPoolBuilder::new().num_threads(2).build().unwrap())
}

fn read(bytes: &[u8], options: ImportOptions) -> Result<ImportReport, ImportError> {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    Importer::new(formats)
        .with_options(options)
        .read_bytes("parallel.glb", bytes)
}

fn positions(report: &ImportReport) -> Vec<[u32; 3]> {
    report.scene.meshes[0]
        .primitives
        .iter()
        .flat_map(|primitive| match &primitive.positions {
            Positions::F32(rows) => rows.iter().map(|row| row.map(f32::to_bits)),
            _ => panic!("expected f32 positions"),
        })
        .collect()
}

fn assert_same_error(serial: &ImportError, parallel: &ImportError) {
    assert_eq!(serial.kind().to_string(), parallel.kind().to_string());
    assert_eq!(serial.asset_path(), parallel.asset_path());
    assert_eq!(serial.diagnostics(), parallel.diagnostics());
    assert_eq!(serial.observed_assets(), parallel.observed_assets());
}

struct Decoder<F>(F);

impl<F> DracoDecoder for Decoder<F>
where
    F: Fn(DracoDecodeRequest<'_>) -> Result<DracoDecodedPrimitive, ImportError> + Send + Sync,
{
    fn supports_parallel_decode(&self) -> bool {
        true
    }

    fn decode(&self, req: DracoDecodeRequest<'_>) -> Result<DracoDecodedPrimitive, ImportError> {
        (self.0)(req)
    }
}

fn with_decoder(
    options: ImportOptions,
    decode: impl Fn(DracoDecodeRequest<'_>) -> Result<DracoDecodedPrimitive, ImportError>
    + Send
    + Sync
    + 'static,
) -> ImportOptions {
    options.with_option(GltfOptions::default().with_draco_decoder(Decoder(decode)))
}

fn draco_output(req: DracoDecodeRequest<'_>) -> DracoDecodedPrimitive {
    let positions = [
        [-0.0, f32::from_bits(1), 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, f32::from(req.compressed[0])],
    ];
    let layout = req.attributes[0].accessor;
    assert_eq!(req.max_output_bytes, size_of_val(&positions));
    DracoDecodedPrimitive::new(
        [(
            "POSITION".into(),
            DracoDecodedAccessor::new(
                layout.format,
                positions
                    .into_iter()
                    .flatten()
                    .flat_map(f32::to_le_bytes)
                    .collect(),
            ),
        )]
        .into(),
        None,
    )
}

fn draco_fixture() -> Vec<u8> {
    let mut fixture = Fixture::default();
    fixture.draco(2);
    fixture.draco(5);
    fixture.finish(|doc| {
        doc["extensionsUsed"] = json!([DRACO]);
        doc["extensionsRequired"] = json!([DRACO]);
    })
}

#[test]
fn visibility_and_pointer_projection_match_serial_and_parallel_import() {
    let mut fixture = Fixture::default();
    for x in [0.0, 1.0] {
        let position = fixture.position([[x, 0.0, 0.0], [x, 1.0, 0.0], [x, 0.0, 1.0]]);
        fixture.accessors[position]["min"] = json!([x, 0.0, 0.0]);
        fixture.accessors[position]["max"] = json!([x, 1.0, 1.0]);
        fixture
            .primitives
            .push(json!({"attributes": {"POSITION": position}}));
    }
    let time = fixture.view([0.0_f32, 1.0].into_iter().flat_map(f32::to_le_bytes));
    let input = fixture.accessor(json!({
        "bufferView": time, "componentType": 5126, "type": "SCALAR", "count": 2,
        "min": [0], "max": [1]
    }));
    let visibility = fixture.view([0, 255]);
    let output = fixture.accessor(json!({
        "bufferView": visibility, "componentType": 5121, "type": "SCALAR", "count": 2
    }));
    let bytes = fixture.finish(|doc| {
        doc["extensionsUsed"] = json!(["KHR_node_visibility", "KHR_animation_pointer"]);
        doc["nodes"][0]["extensions"] = json!({"KHR_node_visibility": {"visible": false}});
        doc["animations"] = json!([{
            "samplers": [{"input": input, "output": output, "interpolation": "STEP"}],
            "channels": [{"sampler": 0, "target": {"path": "pointer", "extensions": {
                "KHR_animation_pointer": {"pointer": "/nodes/0/extensions/KHR_node_visibility/visible"}
            }}}]
        }]);
    });
    let options = ImportOptions::new().with_mode(ImportMode::Strict);
    let serial = read(&bytes, options.clone()).unwrap();
    let parallel = read(&bytes, options.with_thread_pool(pool())).unwrap();
    assert_eq!(serial.scene, parallel.scene);
    assert_eq!(serial.diagnostics, parallel.diagnostics);
    assert_eq!(parallel.scene.compute_effective_visibility(), [false]);
    assert_eq!(
        parallel.scene.animations[0].channels[0].values,
        AnimationValues::Bool(vec![false, true])
    );
}

#[test]
fn khronos_strict_repairs_match_serial_and_parallel_import() {
    let mut fixture = Fixture::default();
    let position = fixture.position([[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    fixture.accessors[position]["min"] = json!([0, 0, 0]);
    fixture.accessors[position]["max"] = json!([1, 1, 0]);
    let view = fixture.view([[0_u8, 1, 2, 3]; 3].into_iter().flatten());
    let joints = fixture.accessor(json!({
        "bufferView": view, "componentType": 5121, "type": "VEC4", "count": 3
    }));
    let view = fixture.view(
        [[0.25, 0.25, 0.25, 0.250_000_6]; 3]
            .into_iter()
            .flatten()
            .flat_map(f32::to_le_bytes),
    );
    let weights = fixture.accessor(json!({
        "bufferView": view, "componentType": 5126, "type": "VEC4", "count": 3
    }));
    for z in [0.999_95, 1.005] {
        let view = fixture.view(
            [[0.0, 0.0, z]; 3]
                .into_iter()
                .flatten()
                .flat_map(f32::to_le_bytes),
        );
        let normal = fixture.accessor(json!({
            "bufferView": view, "componentType": 5126, "type": "VEC3", "count": 3
        }));
        fixture.primitives.push(json!({"attributes": {
            "POSITION": position, "NORMAL": normal, "JOINTS_0": joints, "WEIGHTS_0": weights
        }}));
    }
    let bytes = fixture.finish(|doc| {
        doc["nodes"] = json!([{"mesh":0,"skin":0}, {}, {}, {}, {}]);
        doc["scenes"][0]["nodes"] = json!([0, 1, 2, 3, 4]);
        doc["skins"] = json!([{"joints":[1, 2, 3, 4]}]);
    });
    let options = ImportOptions::new().with_mode(ImportMode::Strict);
    let serial = read(&bytes, options.clone()).unwrap();
    let parallel_options = options.with_thread_pool(pool());
    let parallel = read(&bytes, parallel_options.clone()).unwrap();
    assert_eq!(serial, parallel);
    assert_eq!(parallel.diagnostics.len(), 4);
    for (primitive, diagnostics) in parallel.diagnostics.as_chunks::<2>().0.iter().enumerate() {
        assert_eq!(diagnostics[0].code, "gltf-direction-length");
        assert_eq!(diagnostics[1].code, "gltf-skin-weight-rounding");
        for diagnostic in diagnostics {
            assert_eq!(
                diagnostic.subject,
                Some(DiagnosticSubject::Primitive { mesh: 0, primitive })
            );
        }
        let output = &parallel.scene.meshes[0].primitives[primitive];
        assert_eq!(
            output.normals.as_ref().unwrap().values,
            [[0.0, 0.0, 1.0]; 3]
        );
        assert!(output.influences.as_ref().unwrap().weights[0] < 0.25);
    }

    let exact = parallel_options
        .with_option(GltfStrictPreset::Exact)
        .with_option(GltfOptions::default().with_scene_selection(GltfSceneSelection::Index(0)));
    let error = read(&bytes, exact.clone()).unwrap_err();
    assert!(error.to_string().contains("non-unit direction"), "{error}");
    assert_eq!(
        read(&bytes, exact.with_option(GltfOptions::khronos_validator())).unwrap(),
        serial
    );
}

#[test]
fn custom_draco_callbacks_without_parallel_opt_in_stop_at_the_first_failure() {
    #[derive(Default)]
    struct StatefulDecoder(AtomicUsize);
    impl DracoDecoder for StatefulDecoder {
        fn decode(
            &self,
            request: DracoDecodeRequest<'_>,
        ) -> Result<DracoDecodedPrimitive, ImportError> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Err(ImportError::invalid_data(format!(
                "failed to decode marker {}",
                request.compressed[0]
            )))
        }
    }
    let decoder = Arc::new(StatefulDecoder::default());
    let options = ImportOptions::new()
        .with_mode(ImportMode::Strict)
        .with_thread_pool(pool())
        .with_option(GltfOptions::default().with_draco_decoder(decoder.clone()));
    let error = read(&draco_fixture(), options).unwrap_err();
    assert!(error.to_string().contains("failed to decode marker 2"));
    assert_eq!(decoder.0.load(Ordering::Relaxed), 1);
}

#[test]
fn independent_draco_primitives_overlap_on_the_host_pool_and_keep_source_order() {
    let bytes = draco_fixture();
    let pool = pool();
    let arrivals = Arc::new((Mutex::new(Vec::new()), Condvar::new()));
    let options = with_decoder(ImportOptions::new().with_mode(ImportMode::Strict), {
        let pool = Arc::clone(&pool);
        let arrivals = Arc::clone(&arrivals);
        move |req| {
            if let Some(worker) = pool.current_thread_index() {
                let (workers, wake) = &*arrivals;
                let mut workers = workers.lock().unwrap();
                workers.push(worker);
                wake.notify_all();
                let _result = wake
                    .wait_timeout_while(workers, Duration::from_secs(2), |workers| {
                        workers.len() < 2
                    })
                    .unwrap();
            }
            Ok(draco_output(req))
        }
    });
    let serial = read(&bytes, options.clone()).unwrap();
    assert!(arrivals.0.lock().unwrap().is_empty());
    let parallel = read(&bytes, options.with_thread_pool(pool)).unwrap();
    let workers = arrivals.0.lock().unwrap();
    assert_eq!(workers.len(), 2, "Draco must run on the caller's pool");
    assert_ne!(workers[0], workers[1], "both calls must overlap");
    assert_eq!(serial, parallel);
    assert_eq!(positions(&serial), positions(&parallel));
    assert_eq!(positions(&parallel)[0], [(-0.0_f32).to_bits(), 1, 0]);
    assert_eq!(positions(&parallel)[2][2], 2.0_f32.to_bits());
    assert_eq!(positions(&parallel)[5][2], 5.0_f32.to_bits());
}

#[test]
fn independent_uncompressed_primitives_keep_bits_and_the_diagnostic_prefix() {
    let mut fixture = Fixture::default();
    for end in [2.0_f32, -5.0, 7.0] {
        let position = fixture.position([[-0.0, f32::from_bits(1), end]; 3]);
        let view = fixture.view(
            [[1.0_f32, -0.0, 0.0, end.signum()]; 3]
                .into_iter()
                .flatten()
                .flat_map(f32::to_le_bytes),
        );
        let tangent = fixture.accessor(json!({
            "bufferView": view, "componentType": 5126, "type": "VEC4", "count": 3
        }));
        fixture
            .primitives
            .push(json!({"attributes": {"POSITION": position, "TANGENT": tangent}}));
    }
    let bytes = fixture.finish(|_| {});
    let pool = Arc::new(ThreadPoolBuilder::new().num_threads(3).build().unwrap());
    let tangents = |report: &ImportReport| {
        report.scene.meshes[0]
            .primitives
            .iter()
            .flat_map(|primitive| {
                primitive
                    .tangents
                    .as_ref()
                    .unwrap()
                    .values
                    .iter()
                    .map(|row| row.map(f32::to_bits))
            })
            .collect::<Vec<_>>()
    };
    let expected = ["gltf-position-bounds", "gltf-tangent-without-normal"].repeat(3);
    for limit in [0, 3, 6] {
        let options =
            ImportOptions::new().with_limits(ImportLimits::default().with_max_diagnostics(limit));
        let serial = read(&bytes, options.clone()).unwrap();
        let parallel = read(&bytes, options.with_thread_pool(Arc::clone(&pool))).unwrap();
        assert_eq!(serial, parallel);
        assert_eq!(positions(&serial), positions(&parallel));
        assert_eq!(tangents(&serial), tangents(&parallel));
        assert_eq!(
            positions(&parallel)[0],
            [(-0.0_f32).to_bits(), 1, 2.0_f32.to_bits()]
        );
        assert_eq!(tangents(&parallel)[0][1], (-0.0_f32).to_bits());
        assert_eq!(parallel.diagnostics_truncated(), limit < expected.len());
        assert_eq!(
            parallel.max_dropped_diagnostic_severity(),
            (limit < expected.len()).then_some(Severity::Warning)
        );
        assert_eq!(parallel.diagnostics.len(), limit);
        for (index, (diagnostic, code)) in parallel
            .diagnostics
            .iter()
            .zip(expected.iter().copied())
            .enumerate()
        {
            assert_eq!(diagnostic.code, code);
            assert_eq!(
                diagnostic.subject,
                Some(DiagnosticSubject::Primitive {
                    mesh: 0,
                    primitive: index / 2
                })
            );
        }
    }
}

#[cfg(feature = "meshopt")]
#[test]
fn independent_meshopt_views_keep_bits_and_charge_shared_views_once() {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;

    const MESHOPT: &str = "EXT_meshopt_compression";
    const DECODED: usize = 3072;
    let compressed = STANDARD.decode("oAAAAAABADwAAAD//wEAPAAAAH59AAAAAAEADwAAAP//AQAPAAAAfn0AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAQADAAAA/wEAAwAAAH0AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAACAPw==").unwrap();
    let mut fixture = Fixture::default();
    for view in 0..2 {
        let index = fixture.view(compressed.iter().copied());
        let offset = fixture.views[index]["byteOffset"].clone();
        fixture.views[index] = json!({
            "buffer": 1, "byteOffset": view * DECODED, "byteLength": DECODED, "byteStride": 24,
            "extensions": {(MESHOPT): {
                "buffer": 0, "byteOffset": offset, "byteLength": compressed.len(),
                "byteStride": 24, "count": 128, "mode": "ATTRIBUTES"
            }}
        });
        let accessor = fixture.accessor(json!({
            "bufferView": index, "componentType": 5126, "type": "VEC3", "count": 3,
            "min": [0, 0, 0], "max": [1, 1, 0]
        }));
        fixture
            .primitives
            .push(json!({"attributes": {"POSITION": accessor}}));
    }
    fixture.primitives.extend_from_within(..);
    let bytes = fixture.finish(|doc| {
        doc["extensionsUsed"] = json!([MESHOPT]);
        doc["extensionsRequired"] = json!([MESHOPT]);
        doc["buffers"].as_array_mut().unwrap().push(json!({
            "byteLength": 2 * DECODED, "extensions": {(MESHOPT): {"fallback": true}}
        }));
    });
    let exact_limit = bytes.len() + 2 * DECODED + 4 * (size_of::<Primitive>() + 36);
    let options = |limit| {
        ImportOptions::new()
            .with_mode(ImportMode::Strict)
            .with_limits(ImportLimits::default().with_max_total_bytes(limit as u64))
    };
    let pool = pool();
    let serial = read(&bytes, options(exact_limit)).unwrap();
    let parallel = read(
        &bytes,
        options(exact_limit).with_thread_pool(Arc::clone(&pool)),
    )
    .unwrap();
    assert_eq!(serial, parallel);
    assert_eq!(positions(&serial), positions(&parallel));
    let triangle = [
        [0, 0, 0],
        [1.0_f32.to_bits(), 0, 0],
        [0, 1.0_f32.to_bits(), 0],
    ];
    assert_eq!(positions(&parallel), triangle.repeat(4));

    let serial = read(&bytes, options(exact_limit - 1)).unwrap_err();
    let parallel = read(&bytes, options(exact_limit - 1).with_thread_pool(pool)).unwrap_err();
    assert_same_error(&serial, &parallel);
    assert!(matches!(parallel.kind(), ImportErrorKind::LimitExceeded {
        resource: "glTF decoded bytes",
        actual,
        ..
    } if *actual == exact_limit as u64));
}

#[test]
fn earlier_validation_and_diagnostics_precede_later_errors_or_sidecar_reads() {
    let pool = pool();
    for cold_sidecar in [false, true] {
        let mut fixture = Fixture::default();
        for rows in [[[f32::NAN, 0.0, 0.0]; 3], [[f32::INFINITY, 0.0, 0.0]; 3]] {
            let accessor = fixture.position(rows);
            fixture
                .primitives
                .push(json!({"attributes": {"POSITION": accessor}}));
        }
        let bytes = fixture.finish(|doc| {
            if cold_sidecar {
                doc["buffers"].as_array_mut().unwrap().push(json!({
                    "uri": "unreached.bin", "byteLength": 36
                }));
                doc["bufferViews"][1] = json!({"buffer": 1, "byteLength": 36});
            }
        });
        for mode in [ImportMode::Strict, ImportMode::Lenient] {
            let options = ImportOptions::new().with_mode(mode);
            let serial = read(&bytes, options.clone()).unwrap_err();
            let parallel = read(&bytes, options.with_thread_pool(Arc::clone(&pool))).unwrap_err();
            assert_same_error(&serial, &parallel);
            assert!(
                matches!(parallel.kind(), ImportErrorKind::InvalidData { message, .. }
                if message.contains("accessor 0"))
            );
            assert_eq!(
                parallel.diagnostics().len(),
                usize::from(mode == ImportMode::Lenient)
            );
            assert_eq!(parallel.observed_assets().len(), 1);
        }
    }
}

#[test]
fn ordered_byte_limit_keeps_later_draco_out_of_the_decoder() {
    let bytes = draco_fixture();
    let request = size_of::<DracoAttributeRequest<'_>>();
    let payload = size_of::<[[f32; 3]; 3]>();
    let maximum = (bytes.len() + 2 * size_of::<Primitive>() + 2 * request + 3 * payload - 1) as u64;
    let options = ImportOptions::new()
        .with_mode(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_total_bytes(maximum));
    let calls = Arc::new(AtomicUsize::new(0));
    let options = with_decoder(options, {
        let calls = Arc::clone(&calls);
        move |req| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(draco_output(req))
        }
    });
    let serial = read(&bytes, options.clone()).unwrap_err();
    assert_eq!(calls.swap(0, Ordering::Relaxed), 1);
    let parallel = read(&bytes, options.with_thread_pool(pool())).unwrap_err();
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_same_error(&serial, &parallel);
    assert!(matches!(
        parallel.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "glTF decoded bytes",
            actual,
            ..
        } if *actual == maximum + 1
    ));
}

#[test]
fn cancellation_during_draco_is_propagated_after_the_callback() {
    let token = CancellationToken::default();
    let options = with_decoder(
        ImportOptions::new().with_cancellation(token.clone()),
        move |req| {
            token.cancel();
            Ok(draco_output(req))
        },
    );
    let error = read(&draco_fixture(), options.with_thread_pool(pool())).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
}
