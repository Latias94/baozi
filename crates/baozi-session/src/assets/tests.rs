use baozi_core::Scene;
use baozi_import::{AssetHandle, AssetIo, AssetPath, ObservedAsset};

use crate::store::{MemoryStore, Store};

use super::*;

type Import = fn(&dyn AssetIo, &AssetPath, &ImportOptions) -> HostImport;

struct Host(Import);

impl SessionHost for Host {
    fn supports_import_format(&self, id: &str) -> bool {
        id == "fixture"
    }

    fn import_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        options: &ImportOptions,
    ) -> Result<HostImport, ImportError> {
        Ok(self.0(io, path, options))
    }
}

struct Fixture {
    store: Store,
    budget: SessionBudget,
    control: SessionControl,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            store: MemoryStore::new().into(),
            budget: SessionBudget::default(),
            control: SessionControl::default(),
        }
    }
}

impl Fixture {
    fn prepare(
        &self,
        recipe: &Recipe,
        prior: Option<&AssetLockManifest>,
        ingest: Option<&AssetIngest>,
        host: &dyn SessionHost,
    ) -> Result<PreparedAssets, SessionError> {
        let store = self.store.maint(false, &self.control)?;
        prepare(
            recipe,
            prior,
            ingest,
            false,
            &AssetContext {
                host,
                store: &store,
                policy: &ImportPolicyRecord::default(),
                budget: &self.budget,
                control: &self.control,
            },
        )
    }
}

fn unplaced_part() -> Recipe {
    let mut recipe = Recipe::default();
    recipe.defs.insert(
        "first".into(),
        NodeDef::ExternalPart {
            logical_ref: "main.mesh".into(),
        },
    );
    recipe
}

fn inline(files: &[(&str, &[u8])]) -> AssetIngest {
    AssetIngest {
        files: files
            .iter()
            .map(|(path, bytes)| ((*path).into(), bytes.to_vec()))
            .collect(),
        ..AssetIngest::default()
    }
}

fn basic_import(io: &dyn AssetIo, path: &AssetPath, _: &ImportOptions) -> HostImport {
    let AssetHandle::Bytes(bytes) = io.open(path).unwrap() else {
        panic!("the scope should serve immutable bytes");
    };
    HostImport {
        scene: Scene::new(),
        format_id: "fixture".into(),
        observed_assets: vec![ObservedAsset::new(
            path.clone(),
            AssetObservation::loaded(bytes.len() as u64),
        )],
        diagnostics: Vec::new(),
        diagnostics_truncated: false,
        max_dropped_diagnostic_severity: None,
    }
}

fn import_with_sidecars(io: &dyn AssetIo, path: &AssetPath, options: &ImportOptions) -> HostImport {
    let mut report = basic_import(io, path, options);
    if path.as_str() == "main.mesh" {
        let broken = io.resolve(path, "broken.png").unwrap();
        assert!(io.open(&broken).is_ok());
        let missing = io.resolve(path, "missing.png").unwrap();
        assert!(
            matches!(io.open(&missing), Err(IoError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound)
        );
        report.observed_assets.extend([
            ObservedAsset::new(broken, AssetObservation::Failed),
            ObservedAsset::new(missing, AssetObservation::Missing),
        ]);
        report.diagnostics.push(Diagnostic::warning(
            "fixture.decode",
            "sidecar decoding failed",
        ));
        report.diagnostics_truncated = true;
        report.max_dropped_diagnostic_severity = Some(Severity::Error);
    }
    report
}

#[test]
fn locks_unplaced_parts_and_solids_and_replays_the_scoped_observations() {
    let mut recipe = unplaced_part();
    recipe.defs.insert(
        "second".into(),
        NodeDef::ExternalSolid {
            logical_ref: "unused.mesh".into(),
            node_filter: None,
            material: None,
        },
    );
    let fixture = Fixture::default();
    let ingest = inline(&[
        ("main.mesh", b"a\0b"),
        ("broken.png", b"bad"),
        ("unused.mesh", b"solid"),
    ]);
    let captured = fixture
        .prepare(&recipe, None, Some(&ingest), &Host(import_with_sidecars))
        .unwrap();
    let lock = &captured.lock;
    let primary = &lock.assets["main.mesh"].files["main.mesh"];
    assert_eq!(primary.status, LockedFileStatus::Present);
    assert_eq!(
        primary.sha256.as_deref(),
        Some("59b271ae1bbcb1d31d41929817f4b16fb439eb4f31520b5ad1d5ce98920a7138")
    );
    assert_eq!(
        primary.object_id.as_deref(),
        Some("6868c25e7a2bd6449ba6ee8e76c8fed732ee0e491477b21668a6a0e9a270f7d7")
    );
    assert_eq!(
        lock.assets["main.mesh"].files["broken.png"].status,
        LockedFileStatus::DecodeFailed
    );
    assert_eq!(
        lock.assets["main.mesh"].files["missing.png"].status,
        LockedFileStatus::Missing
    );
    assert!(
        lock.assets["main.mesh"].files["missing.png"]
            .object_id
            .is_none()
    );
    assert_eq!(lock.assets["unused.mesh"].files.len(), 1);
    assert_eq!(lock.object_ids().count(), 3);
    assert_eq!(
        lock.relative_paths().collect::<Vec<_>>(),
        ["broken.png", "main.mesh", "missing.png", "unused.mesh"]
    );
    assert_eq!(captured.diagnostics[0].code, "fixture.decode");
    assert!(captured.diagnostics_truncated);
    assert_eq!(
        captured.max_dropped_diagnostic_severity,
        Some(Severity::Error)
    );
    let round_trip: AssetLockManifest =
        serde_json::from_slice(&serde_json::to_vec(lock).unwrap()).unwrap();
    assert_eq!(&round_trip, lock);

    let mut replay = fixture
        .prepare(
            &recipe,
            Some(&round_trip),
            None,
            &Host(|io, path, options| {
                assert_eq!(options.format_id(), Some("fixture"));
                import_with_sidecars(io, path, options)
            }),
        )
        .unwrap();
    assert_eq!(&replay.lock, lock);
    assert_eq!(replay.diagnostics, captured.diagnostics);
    let request = ExternalAssetRequest {
        logical_ref: "main.mesh".into(),
        declaring_asset: None,
    };
    let resolved = replay
        .resolver
        .resolve(&request, &mut ModelLedger::new(&fixture.budget.model))
        .unwrap();
    let dependencies = lock.assets["main.mesh"]
        .files
        .iter()
        .map(|(path, entry)| {
            (
                path.clone(),
                entry
                    .model_dep_digest
                    .clone()
                    .unwrap_or_else(|| "missing".into()),
            )
        })
        .collect();
    assert_eq!(
        resolved.content_digest,
        compute_build_key("main.mesh", &dependencies, "kitbash dependencies v1")
    );
}

#[test]
fn preserves_legacy_binary_hash_framing_across_chunk_boundaries() {
    let empty = BTreeMap::new();
    let seed = compute_build_key("", &empty, "kitbash file v1");
    let first = compute_build_key(&seed, &empty, &"a5".repeat(8192));
    let expected = compute_build_key(&first, &empty, "00ff");
    let mut bytes = vec![0xa5; 8192];
    bytes.extend([0, 255]);
    let cancellation = CancellationToken::new();
    assert_eq!(model_dep_digest(&bytes, &cancellation).unwrap(), expected);
    assert_eq!(model_dep_digest(&[], &cancellation).unwrap(), seed);
}

#[test]
fn a_recovered_unpinned_access_cannot_use_another_locked_scope() {
    let mut recipe = unplaced_part();
    recipe.defs.insert(
        "sidecar".into(),
        NodeDef::ExternalPart {
            logical_ref: "other.mesh".into(),
        },
    );
    let fixture = Fixture::default();
    let ingest = inline(&[("main.mesh", b"main"), ("other.mesh", b"other")]);
    let locked = fixture
        .prepare(&recipe, None, Some(&ingest), &Host(basic_import))
        .unwrap()
        .lock;
    let probing = Host(|io, path, options| {
        if path.as_str() == "main.mesh" {
            assert!(!io.exists(&AssetPath::new("other.mesh").unwrap()));
        }
        basic_import(io, path, options)
    });
    let error = fixture
        .prepare(&recipe, Some(&locked), None, &probing)
        .err()
        .unwrap();
    assert_eq!(error.kind, Kind::UnpinnedAssetAccess);
    assert_eq!(
        fixture
            .prepare(&recipe, Some(&locked), None, &crate::DefaultSessionHost)
            .err()
            .unwrap()
            .kind,
        Kind::UnsupportedFeature
    );
}

#[test]
fn explicit_ingest_rebuilds_even_with_a_prior_lock_and_checks_the_result() {
    let recipe = unplaced_part();
    let fixture = Fixture::default();
    let host = Host(basic_import);
    let original = inline(&[("main.mesh", b"old")]);
    let prior = fixture
        .prepare(&recipe, None, Some(&original), &host)
        .unwrap()
        .lock;
    let mut changed = inline(&[("main.mesh", b"new")]);
    changed.expected_asset_lock = Some(prior.clone());
    assert_eq!(
        fixture
            .prepare(&recipe, Some(&prior), Some(&changed), &host)
            .err()
            .unwrap()
            .kind,
        Kind::AssetLockMismatch
    );
    let maint = fixture.store.maint(false, &fixture.control).unwrap();
    let rejected_id = store::object_id(ObjectKind::Asset, b"new");
    assert!(maint.get_object(ObjectKind::Asset, &rejected_id).is_err());
    drop(maint);
    changed.expected_asset_lock = None;
    let next = fixture
        .prepare(&recipe, Some(&prior), Some(&changed), &host)
        .unwrap()
        .lock;
    assert_eq!(next.object_ids().next(), Some(rejected_id.as_str()));

    let mut tampered = next;
    tampered
        .assets
        .get_mut("main.mesh")
        .unwrap()
        .files
        .get_mut("main.mesh")
        .unwrap()
        .sha256 = Some("0".repeat(64));
    assert_eq!(
        fixture
            .prepare(&recipe, Some(&tampered), None, &host)
            .err()
            .unwrap()
            .kind,
        Kind::StoreCorrupted
    );
}

#[test]
fn enforces_byte_and_file_budgets_even_when_the_host_recovers() {
    let recipe = unplaced_part();
    let mut fixture = Fixture::default();
    let ingest = inline(&[("main.mesh", b"abc")]);
    fixture.budget.max_asset_bytes = 2;
    assert_eq!(
        fixture
            .prepare(&recipe, None, Some(&ingest), &Host(basic_import))
            .err()
            .unwrap()
            .kind,
        Kind::BudgetExceeded
    );

    fixture.budget.max_asset_bytes = 3;
    fixture.budget.max_asset_files = 1;
    let host = Host(|io, path, options| {
        assert!(matches!(
            io.open(&AssetPath::new("optional.bin").unwrap()),
            Err(IoError::LimitExceeded { .. })
        ));
        basic_import(io, path, options)
    });
    assert_eq!(
        fixture
            .prepare(&recipe, None, Some(&ingest), &host)
            .err()
            .unwrap()
            .kind,
        Kind::BudgetExceeded
    );
}

#[test]
fn rejects_duplicate_inline_keys_before_a_value_can_replace_the_original() {
    for input in [
        r#"{"files":{"main.mesh":[1],"main.mesh":[2]}}"#,
        r#"{"files":{"main.mesh":[1],"main\u002emesh":[2]}}"#,
    ] {
        let error = serde_json::from_str::<AssetIngest>(input).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("duplicate asset key \"main.mesh\"")
        );
    }
    let ingest = inline(&[("main.mesh", b"a"), ("./main.mesh", b"b")]);
    let error = Fixture::default()
        .prepare(&unplaced_part(), None, Some(&ingest), &Host(basic_import))
        .err()
        .unwrap();
    assert_eq!(error.kind, Kind::InvalidRequest);
    assert!(error.message.contains("duplicate normalized asset path"));
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn respects_the_host_grant_and_protects_paths_under_the_selected_subdirectory() {
    use std::fs;

    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    let grant = root.join("grant");
    let selected = grant.join("selected");
    fs::create_dir_all(&selected).unwrap();
    let primary = selected.join("main.mesh");
    fs::write(&primary, b"native").unwrap();
    let recipe = unplaced_part();
    let mut fixture = Fixture::default();
    let host = Host(basic_import);
    let mut ingest = AssetIngest {
        asset_root: Some(selected.clone()),
        ..AssetIngest::default()
    };
    assert_eq!(
        fixture
            .prepare(&recipe, None, Some(&ingest), &host)
            .err()
            .unwrap()
            .kind,
        Kind::PathExcluded
    );

    fixture.control.asset_root = Some(grant);
    ingest.asset_root = Some(root);
    assert_eq!(
        fixture
            .prepare(&recipe, None, Some(&ingest), &host)
            .err()
            .unwrap()
            .kind,
        Kind::PathExcluded
    );

    ingest.asset_root = Some(selected);
    let captured = fixture
        .prepare(&recipe, None, Some(&ingest), &host)
        .unwrap();
    assert_eq!(captured.input_paths, std::slice::from_ref(&primary));
    assert_eq!(
        captured.lock.authorized_root_paths().collect::<Vec<_>>(),
        [PathBuf::from("selected").join("main.mesh")]
    );
    fs::remove_file(primary).unwrap();
    fixture.control.asset_root = None;
    fixture.control.read_only = true;
    let replay = fixture
        .prepare(&recipe, Some(&captured.lock), None, &host)
        .unwrap();
    assert_eq!(replay.lock, captured.lock);
    assert!(replay.input_paths.is_empty());
}

#[cfg(all(feature = "fs", unix))]
#[test]
fn refuses_native_symlinks_even_if_the_importer_ignores_the_error() {
    use std::fs;
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    fs::write(root.join("main.mesh"), b"asset").unwrap();
    symlink("main.mesh", root.join("linked.mesh")).unwrap();
    let fixture = Fixture {
        control: SessionControl {
            asset_root: Some(root),
            ..SessionControl::default()
        },
        ..Fixture::default()
    };
    let host = Host(|io, path, options| {
        assert!(!io.exists(&AssetPath::new("linked.mesh").unwrap()));
        basic_import(io, path, options)
    });
    assert_eq!(
        fixture
            .prepare(&unplaced_part(), None, None, &host)
            .err()
            .unwrap()
            .kind,
        Kind::PathExcluded
    );
}
