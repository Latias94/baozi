use baozi_import::{ImportError, ImportReport};

use super::{Compression, ImportErrorKind, ImportLimits, ImportMode, Layout, importer, zlib};

const GEOMETRY_COUNT: usize = 5;

fn meshes(layout: Layout, malformed: Option<usize>) -> Vec<u8> {
    layout.file(|bytes| {
        layout.node(bytes, "Objects", &[], |bytes| {
            for index in 0..GEOMETRY_COUNT {
                layout.node(
                    bytes,
                    "Geometry",
                    &[
                        layout.id(index as i64 + 1),
                        layout.text(&format!("Geometry::Mesh {index}")),
                        layout.text("Mesh"),
                    ],
                    |bytes| {
                        let positions: Vec<_> = [
                            -0.0f64,
                            0.0,
                            index as f64,
                            1.0 + f64::EPSILON,
                            0.0,
                            index as f64,
                            0.0,
                            1.0,
                            index as f64,
                        ]
                        .into_iter()
                        .flat_map(|value| layout.order(value.to_le_bytes()))
                        .collect();
                        let point = if malformed == Some(index) { 4 } else { 2 };
                        let polygon: Vec<_> = [0i32, 1, if index == 2 { point } else { !point }]
                            .into_iter()
                            .flat_map(|value| layout.order(value.to_le_bytes()))
                            .collect();
                        let compression = if index % 2 == 0 {
                            Compression::fast()
                        } else {
                            Compression::none()
                        };
                        for (name, kind, count, data) in [
                            ("Vertices", b'd', 9, positions),
                            ("PolygonVertexIndex", b'i', 3, polygon),
                        ] {
                            let compressed = zlib(&data, compression);
                            layout.leaf(bytes, name, &[layout.array(kind, count, 1, &compressed)]);
                        }
                        if index == 1 || index == 3 {
                            layout.node(bytes, "LayerElementNormal", &[layout.id(0)], |bytes| {
                                layout.leaf(
                                    bytes,
                                    "MappingInformationType",
                                    &[layout.text("ByPolygonVertex")],
                                );
                                layout.leaf(
                                    bytes,
                                    "ReferenceInformationType",
                                    &[layout.text("Direct")],
                                );
                                let normals: Vec<_> = [0.0f32, 0.0, -1.0]
                                    .into_iter()
                                    .cycle()
                                    .take(if index == 1 { 9 } else { 6 })
                                    .flat_map(|value| layout.order(value.to_le_bytes()))
                                    .collect();
                                let compressed = zlib(&normals, compression);
                                layout.leaf(
                                    bytes,
                                    "Normals",
                                    &[layout.array(
                                        b'f',
                                        (normals.len() / 4) as u32,
                                        1,
                                        &compressed,
                                    )],
                                );
                            });
                        }
                    },
                );
            }
        });
    })
}

fn competing_array_errors(layout: Layout, later: Vec<u8>) -> Vec<u8> {
    let one = zlib(b"1", Compression::fast());
    let two = zlib(b"22", Compression::fast());
    layout.file(|bytes| {
        layout.leaf(bytes, "First", &[layout.array(b'c', 1, 1, &one)]);
        layout.node(bytes, "Arrays", &[], |bytes| {
            layout.leaf(bytes, "Short", &[layout.array(b'c', 3, 1, &two)]);
            layout.leaf(bytes, "Later", &[later]);
        });
    })
}

fn assert_meshes(report: &ImportReport) {
    report.scene.validate().unwrap();
    assert_eq!(report.scene.meshes.len(), GEOMETRY_COUNT);
    for (index, mesh) in report.scene.meshes.iter().enumerate() {
        assert_eq!(mesh.name.as_deref(), Some(format!("Mesh {index}").as_str()));
        let part = &mesh.primitives[0];
        let positions = part.positions.as_f64().unwrap();
        assert_eq!(
            positions[0].map(f64::to_bits),
            [(-0.0f64).to_bits(), 0, (index as f64).to_bits()]
        );
        assert_eq!(positions[1][0].to_bits(), (1.0 + f64::EPSILON).to_bits());
        assert_eq!(part.indices.as_deref(), Some([0, 1, 2].as_slice()));
        if index == 1 {
            let normals = part.normals.as_ref().unwrap();
            assert_eq!(normals.domain, baozi_core::AttributeDomain::Corner);
            assert_eq!(normals.values, [[0.0, 0.0, -1.0]; 3]);
        } else {
            assert!(part.normals.is_none());
        }
    }
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|item| item.code)
            .collect::<Vec<_>>(),
        ["fbx.geometry.polygon", "fbx.geometry.layer"]
    );
}

fn assert_short(error: &ImportError) {
    assert!(matches!(
        error.kind(),
        ImportErrorKind::InvalidData { message, .. }
            if message == "FBX: FBX zlib array is shorter than its declared length"
    ));
    assert!(error.diagnostics().is_empty());
}

#[test]
fn binary_meshes_keep_geometry_and_recovery_in_source_order() {
    let layout = Layout {
        version: 7500,
        big_endian: true,
    };
    let reader = importer().with_mode(ImportMode::Lenient);
    let path = "ordered.fbx";
    assert_meshes(&reader.read_bytes(path, &meshes(layout, None)).unwrap());
    let error = reader
        .read_bytes(path, &meshes(layout, Some(4)))
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::InvalidData { message, .. }
            if message.contains("PolygonVertexIndex corner 2")
    ));
    assert_eq!(
        error
            .diagnostics()
            .iter()
            .map(|item| item.code)
            .collect::<Vec<_>>(),
        ["fbx.geometry.polygon", "fbx.geometry.layer"]
    );
}

#[test]
fn earlier_zlib_error_precedes_later_stream_parse_and_budget_errors() {
    let layout = Layout::little(7500);
    let complete = zlib(b"1234", Compression::fast());
    let reader = importer().with_limits(ImportLimits {
        max_total_bytes: 8 * 1024,
        ..Default::default()
    });
    for later in [
        layout.array(b'c', 2, 1, &complete),
        vec![0xff, 0],
        layout.array(b'd', u32::MAX, 1, &complete),
    ] {
        let bytes = competing_array_errors(layout, later);
        assert_short(&reader.read_bytes("competing.fbx", &bytes).unwrap_err());
    }
}

#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
mod threaded {
    use std::sync::{Arc, Condvar, Mutex, mpsc};
    use std::time::{Duration, Instant};

    use baozi_core::Scene;
    use baozi_format_fbx::FbxImporter;
    use baozi_import::{
        CancellationToken, FormatImporter, FormatInfo, ImportContext, ImportOptions, Importer,
        SharedByteBudget,
    };
    use rayon::{ThreadPool, ThreadPoolBuilder};

    use super::*;

    fn pool(threads: usize) -> Arc<ThreadPool> {
        Arc::new(
            ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap(),
        )
    }

    #[test]
    fn deferred_inflation_holds_the_live_budget_before_workers_start() {
        struct PublishBudget(mpsc::Sender<(SharedByteBudget, u64)>);

        impl FormatImporter for PublishBudget {
            fn info(&self) -> FormatInfo {
                FbxImporter.info()
            }

            fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
                let budget = ctx.budget();
                self.0.send((budget.clone(), budget.used())).unwrap();
                FbxImporter.import(ctx)
            }
        }

        const INFLATED_BYTES: u64 = 64 * 1024;
        let layout = Layout::little(7400);
        let encoded = zlib(&vec![1; INFLATED_BYTES as usize], Compression::fast());
        let bytes = layout.file(|data| {
            let payload = layout.array(b'c', INFLATED_BYTES as u32, 1, &encoded);
            layout.leaf(data, "Auxiliary", &[payload]);
        });
        let host = pool(2);
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let (started, ready) = mpsc::channel();
        for _ in 0..2 {
            let release = release.clone();
            let started = started.clone();
            host.spawn(move || {
                started.send(()).unwrap();
                let _wait = release
                    .1
                    .wait_timeout_while(release.0.lock().unwrap(), Duration::from_secs(8), |go| {
                        !*go
                    })
                    .unwrap();
            });
        }
        for _ in 0..2 {
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        let (publish, observe) = mpsc::channel();
        let import = std::thread::spawn(move || {
            let options = ImportOptions::new()
                .with_thread_pool(host)
                .with_limits(ImportLimits {
                    max_total_bytes: INFLATED_BYTES + 4096,
                    ..ImportLimits::default()
                });
            Importer::default()
                .with_format(PublishBudget(publish))
                .with_options(options)
                .read_bytes("budget.fbx", &bytes)
        });
        let (budget, initial) = observe.recv_timeout(Duration::from_secs(5)).unwrap();
        let started = Instant::now();
        while budget.used() < initial + INFLATED_BYTES && started.elapsed() < Duration::from_secs(1)
        {
            std::thread::sleep(Duration::from_millis(1));
        }
        let rejected = budget.reserve("competing decoder", INFLATED_BYTES).is_err();
        *release.0.lock().unwrap() = true;
        release.1.notify_all();
        import.join().unwrap().unwrap();
        assert!(
            rejected,
            "parallel inflation must reserve on the live ledger"
        );
    }

    fn assert_same(
        serial: Result<ImportReport, ImportError>,
        parallel: Result<ImportReport, ImportError>,
    ) {
        match (serial, parallel) {
            (Ok(serial), Ok(parallel)) => {
                assert_meshes(&parallel);
                assert_eq!(serial, parallel);
            }
            (Err(serial), Err(parallel)) => {
                assert_eq!(serial.code(), parallel.code());
                assert_eq!(serial.kind().to_string(), parallel.kind().to_string());
                assert_eq!(serial.diagnostics(), parallel.diagnostics());
                assert_eq!(serial.observed_assets(), parallel.observed_assets());
            }
            (serial, parallel) => panic!("outcomes differ: {serial:?} vs {parallel:?}"),
        }
    }

    #[test]
    fn host_pool_preserves_meshes_diagnostics_and_failures() {
        for layout in [
            Layout::little(7400),
            Layout {
                version: 7500,
                big_endian: true,
            },
        ] {
            for (mode, malformed) in [
                (ImportMode::Lenient, None),
                (ImportMode::Lenient, Some(4)),
                (ImportMode::Strict, None),
            ] {
                let bytes = meshes(layout, malformed);
                let options = ImportOptions::new().with_mode(mode);
                let serial = importer()
                    .with_options(options.clone())
                    .read_bytes("ordered.fbx", &bytes);
                for threads in [1, 2, 4] {
                    let parallel = importer()
                        .with_options(options.clone().with_thread_pool(pool(threads)))
                        .read_bytes("ordered.fbx", &bytes);
                    assert_same(serial.clone(), parallel);
                }
            }
        }
    }

    #[test]
    fn host_pool_preserves_zlib_error_precedence_and_skips_discovery_inflation() {
        let layout = Layout::little(7500);
        let complete = zlib(b"1234", Compression::fast());
        let options = ImportOptions::new().with_limits(ImportLimits {
            max_total_bytes: 8 * 1024,
            ..Default::default()
        });
        let serial = importer().with_options(options.clone());
        let parallel = importer().with_options(options.with_thread_pool(pool(4)));
        for later in [
            layout.array(b'c', 2, 1, &complete),
            vec![0xff, 0],
            layout.array(b'd', u32::MAX, 1, &complete),
        ] {
            let bytes = competing_array_errors(layout, later);
            let error = parallel.read_bytes("competing.fbx", &bytes).unwrap_err();
            assert_short(&error);
            assert_same(serial.read_bytes("competing.fbx", &bytes), Err(error));
        }
        let bytes = competing_array_errors(layout, layout.array(b'd', u32::MAX, 1, &complete));
        assert_eq!(
            serial.list_scenes_bytes("competing.fbx", &bytes).unwrap(),
            parallel.list_scenes_bytes("competing.fbx", &bytes).unwrap(),
        );
    }

    #[test]
    fn host_pool_preserves_byte_and_geometry_admission() {
        let pool = pool(3);
        let bytes = meshes(Layout::little(7500), None);
        let check = |limits| {
            let options = ImportOptions::new().with_limits(limits);
            let serial = importer()
                .with_options(options.clone())
                .read_bytes("limits.fbx", &bytes);
            let parallel = importer()
                .with_options(options.with_thread_pool(pool.clone()))
                .read_bytes("limits.fbx", &bytes);
            let resource = match serial.as_ref().err().map(ImportError::kind) {
                Some(ImportErrorKind::LimitExceeded { resource, .. }) => Some(*resource),
                _ => None,
            };
            assert_same(serial, parallel);
            resource
        };

        let seen: std::collections::BTreeSet<_> = (0..=32 * 1024)
            .step_by(107)
            .filter_map(|maximum| {
                check(ImportLimits {
                    max_total_bytes: maximum,
                    ..Default::default()
                })
            })
            .collect();
        assert!(seen.contains("FBX inflated array bytes"));
        assert!(seen.contains("FBX decoded bytes"));
        assert_eq!(
            check(ImportLimits {
                max_vertices: 13,
                ..Default::default()
            }),
            Some("vertices")
        );
        assert_eq!(
            check(ImportLimits {
                max_indices: 13,
                ..Default::default()
            }),
            Some("indices")
        );
        assert_eq!(
            check(ImportLimits {
                max_meshes: 4,
                ..Default::default()
            }),
            Some("meshes")
        );
    }

    #[test]
    fn host_pool_keeps_parse_cancellation_fatal() {
        let bytes = meshes(Layout::little(7500), None);
        let token = CancellationToken::new();
        let worker_token = token.clone();
        let options = ImportOptions::new()
            .with_thread_pool(pool(3))
            .with_cancellation(token)
            .with_progress(move |event| {
                if event.stage == "parse" {
                    worker_token.cancel();
                }
            });
        let error = importer()
            .with_options(options)
            .read_bytes("cancelled.fbx", &bytes)
            .unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
        assert!(error.diagnostics().is_empty());
    }

    #[test]
    fn imports_can_share_the_worker_pool_they_are_called_from() {
        let bytes = meshes(Layout::little(7500), None);
        let pool = pool(2);
        let serial = importer()
            .with_mode(ImportMode::Lenient)
            .read_bytes("ordered.fbx", &bytes);
        let reader = importer().with_options(ImportOptions::new().with_thread_pool(pool.clone()));
        let read = || reader.read_bytes("ordered.fbx", &bytes);
        let (first, second) = pool.install(|| rayon::join(read, read));
        assert_same(serial.clone(), first);
        assert_same(serial, second);
    }
}
