use baozi_core::{CancellationToken, MetadataValue, Scene};
use baozi_import::{AssetHandle, AssetIo, AssetObservation, AssetPath, ObservedAsset};
use baozi_model::recipe::{InstanceNode, compute_build_key};

use crate::HostImport;
use crate::store::{MemoryStore, ObjectKind, Store};

use super::lock::model_dep_digest;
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
            prior.map(|lock| (lock, baozi_model::CRATE_VERSION)),
            ingest,
            false,
            &AssetContext {
                host,
                store: &store,
                policy: &ImportPolicyRecord::default(),
                budget: &self.budget,
                control: &self.control,
                persist: true,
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
        nested_format_ids: Vec::new(),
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
    assert!(captured.resolver.assets.is_empty());
    assert_eq!(captured.diagnostics[0].logical_ref, "main.mesh");
    assert_eq!(captured.diagnostics[0].diagnostic.code, "fixture.decode");
    assert!(captured.diagnostics_truncated);
    assert_eq!(
        captured.max_dropped_diagnostic_severity,
        Some(Severity::Error)
    );
    let round_trip: AssetLockManifest =
        serde_json::from_slice(&serde_json::to_vec(lock).unwrap()).unwrap();
    assert_eq!(&round_trip, lock);

    let replay = fixture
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
    assert!(replay.resolver.assets.is_empty());

    recipe.roots.push(InstanceNode::new("first"));
    let mut replay = fixture
        .prepare(
            &recipe,
            Some(&round_trip),
            None,
            &Host(import_with_sidecars),
        )
        .unwrap();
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
fn checks_nested_formats_in_all_surviving_scopes_before_any_replay() {
    let mut recipe = unplaced_part();
    recipe.defs.insert(
        "second".into(),
        NodeDef::ExternalPart {
            logical_ref: "second.mesh".into(),
        },
    );
    let fixture = Fixture::default();
    let ingest = inline(&[("main.mesh", b"a"), ("second.mesh", b"b")]);
    let mut lock = fixture
        .prepare(&recipe, None, Some(&ingest), &Host(basic_import))
        .unwrap()
        .lock;
    lock.assets
        .get_mut("second.mesh")
        .unwrap()
        .nested_format_ids = Some(vec!["absent".into()]);
    assert!(lock.format_ids().any(|id| id == "absent"));
    let never_imports = Host(|_, _, _| panic!("preflight must finish before the first import"));
    let error = fixture
        .prepare(&recipe, Some(&lock), None, &never_imports)
        .err()
        .unwrap();
    assert_eq!(error.kind, Kind::UnsupportedFeature);
    assert!(error.message.contains("absent"));

    recipe.defs.remove("second");
    let kept = fixture
        .prepare(&recipe, Some(&lock), None, &Host(basic_import))
        .unwrap();
    assert_eq!(kept.lock.format_ids().collect::<Vec<_>>(), ["fixture"]);
    recipe.defs.clear();
    let removed = fixture
        .prepare(&recipe, Some(&lock), None, &crate::DefaultSessionHost)
        .unwrap();
    assert!(removed.lock.assets.is_empty());
}

#[test]
fn capture_records_nested_formats_and_the_source_of_each_diagnostic() {
    struct NestedHost;

    impl SessionHost for NestedHost {
        fn supports_import_format(&self, id: &str) -> bool {
            matches!(id, "fixture" | "nested")
        }

        fn import_asset(
            &self,
            io: &dyn AssetIo,
            path: &AssetPath,
            options: &ImportOptions,
        ) -> Result<HostImport, ImportError> {
            let mut report = basic_import(io, path, options);
            report
                .diagnostics
                .push(Diagnostic::warning("fixture.image", "invalid image"));
            report.nested_format_ids = vec!["nested".into(), "nested".into()];
            Ok(report)
        }
    }

    let mut recipe = unplaced_part();
    recipe.defs.insert(
        "other".into(),
        NodeDef::ExternalPart {
            logical_ref: "second.mesh".into(),
        },
    );
    let fixture = Fixture::default();
    let ingest = inline(&[("main.mesh", b"a"), ("second.mesh", b"b")]);
    let captured = fixture
        .prepare(&recipe, None, Some(&ingest), &NestedHost)
        .unwrap();
    assert_eq!(
        captured.lock.format_ids().collect::<Vec<_>>(),
        ["fixture", "nested", "fixture", "nested"]
    );
    assert_eq!(
        captured.diagnostics[0].diagnostic,
        captured.diagnostics[1].diagnostic
    );
    assert_eq!(captured.diagnostics[0].logical_ref, "main.mesh");
    assert_eq!(captured.diagnostics[1].logical_ref, "second.mesh");
}

#[test]
fn replay_accepts_older_lock_json_and_checks_kernel_version_before_legacy_digests() {
    let recipe = unplaced_part();
    let fixture = Fixture::default();
    let ingest = inline(&[("main.mesh", b"old")]);
    let host = Host(basic_import);
    let mut lock = fixture
        .prepare(&recipe, None, Some(&ingest), &host)
        .unwrap()
        .lock;
    lock.assets.get_mut("main.mesh").unwrap().nested_format_ids = None;
    let bytes = serde_json::to_vec(&lock).unwrap();
    let mut legacy: AssetLockManifest = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(legacy, lock);
    assert_eq!(
        fixture
            .prepare(&recipe, Some(&legacy), None, &host)
            .unwrap()
            .lock,
        lock
    );

    legacy
        .assets
        .get_mut("main.mesh")
        .unwrap()
        .files
        .get_mut("main.mesh")
        .unwrap()
        .model_dep_digest = Some("a".repeat(64));
    let store = fixture.store.maint(false, &fixture.control).unwrap();
    let error = prepare(
        &recipe,
        Some((&legacy, "older-version")),
        None,
        false,
        &AssetContext {
            host: &host,
            store: &store,
            policy: &ImportPolicyRecord::default(),
            budget: &fixture.budget,
            control: &fixture.control,
            persist: true,
        },
    )
    .err()
    .unwrap();
    assert_eq!(error.kind, Kind::UnsupportedFeature);
    assert!(error.message.contains("model kernel version"));
    assert!(error.message.contains("older-version"));
}

#[test]
fn capture_can_prepare_an_asset_lock_without_persisting_objects() {
    let fixture = Fixture {
        control: SessionControl {
            read_only: true,
            ..SessionControl::default()
        },
        ..Fixture::default()
    };
    let store = fixture.store.maint(false, &fixture.control).unwrap();
    let ingest = inline(&[("main.mesh", b"dry run")]);
    let assets = prepare(
        &unplaced_part(),
        None,
        Some(&ingest),
        false,
        &AssetContext {
            host: &Host(basic_import),
            store: &store,
            policy: &ImportPolicyRecord::default(),
            budget: &fixture.budget,
            control: &fixture.control,
            persist: false,
        },
    )
    .unwrap();
    let id = assets.lock.object_ids().next().unwrap();
    assert!(store.get_object(ObjectKind::Asset, id).is_err());
}

#[test]
fn decoded_scenes_are_bounded_before_retention_and_each_clone() {
    let mut fixture = Fixture::default();
    fixture.budget.model.max_memory_bytes = 32 * 1024;
    let mut recipe = unplaced_part();
    recipe.defs.insert(
        "second".into(),
        NodeDef::ExternalPart {
            logical_ref: "second.mesh".into(),
        },
    );
    let ingest = inline(&[("main.mesh", b"a"), ("second.mesh", b"b")]);
    let host = Host(|io, path, options| {
        let mut report = basic_import(io, path, options);
        report
            .scene
            .metadata
            .insert("decoded".into(), MetadataValue::Bytes(vec![0; 20 * 1024]));
        report
    });
    let unplaced = fixture
        .prepare(&recipe, None, Some(&ingest), &host)
        .unwrap();
    assert_eq!(unplaced.lock.assets.len(), 2);
    assert_eq!(
        unplaced.resolver.compile_budget(&fixture.budget.model),
        fixture.budget.model
    );

    recipe.roots.push(InstanceNode::new("second"));
    recipe.roots.push(InstanceNode::new("first"));
    let error = fixture
        .prepare(&recipe, None, Some(&ingest), &host)
        .err()
        .unwrap();
    assert_eq!(error.kind, Kind::BudgetExceeded);

    recipe.roots.pop();
    let mut placed = fixture
        .prepare(&recipe, None, Some(&ingest), &host)
        .unwrap();
    let available = placed.resolver.compile_budget(&fixture.budget.model);
    let request = ExternalAssetRequest {
        logical_ref: "second.mesh".into(),
        declaring_asset: None,
    };
    let error = placed
        .resolver
        .resolve(&request, &mut ModelLedger::new(&available))
        .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert!(
        placed
            .resolver
            .resolve(&request, &mut ModelLedger::new(&fixture.budget.model))
            .is_ok()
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
    assert!(!captured.input_protection.is_empty());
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
    assert!(replay.input_protection.is_empty());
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

#[cfg(test)]
mod strict_policy {
    use std::sync::{Arc, Mutex};

    use serde_json::{Value, json};

    use crate::edit::apply_ops;
    use crate::history::{ReceiptIndex, encode_revision};
    use crate::{CommitAction, CommitRecord, EditOp, Session, SessionHead, UndoTarget};

    use super::*;

    type ImportSettings = (ImportMode, Option<GltfStrictPreset>);

    #[derive(Clone, Default)]
    struct PresetHost {
        imports: Arc<Mutex<Vec<ImportSettings>>>,
    }

    impl SessionHost for PresetHost {
        fn supports_import_format(&self, id: &str) -> bool {
            id == "fixture"
        }

        fn import_asset(
            &self,
            io: &dyn AssetIo,
            path: &AssetPath,
            options: &ImportOptions,
        ) -> Result<HostImport, ImportError> {
            let preset = options.option::<GltfStrictPreset>().copied();
            self.imports.lock().unwrap().push((options.mode(), preset));
            Ok(basic_import(io, path, options))
        }
    }

    fn seed_legacy_strict_revision(
        fixture: &Fixture,
        template: &Value,
        ingest: &AssetIngest,
    ) -> (SessionHead, ImportPolicyRecord) {
        let op: EditOp =
            serde_json::from_str(&json!({"op":"replace_recipe", "recipe":template}).to_string())
                .unwrap();
        let candidate = apply_ops(None, &[op], &fixture.budget, None).unwrap();
        let assets = fixture
            .prepare(&candidate.recipe, None, Some(ingest), &Host(basic_import))
            .unwrap();
        let mut policy: ImportPolicyRecord = serde_json::from_str(r#"{"strict":true}"#).unwrap();
        policy.record_formats(&assets.lock);
        let revision = candidate.finish(assets.lock, policy.clone()).unwrap();
        let bytes = encode_revision(&revision, &assets.input_protection).unwrap();
        assert!(
            !std::str::from_utf8(&bytes)
                .unwrap()
                .contains("gltf_strict_preset")
        );

        let store = fixture.store.maint(false, &fixture.control).unwrap();
        let guard = store.commit(true, &fixture.control).unwrap();
        let mut head = guard.read_head().unwrap();
        let mut index = ReceiptIndex::load(&store, &head).unwrap();
        head.public.recipe_rev = Some(store.put_object(ObjectKind::RecipeRev, &bytes).unwrap());
        head.public.commit_seq = 1;
        let commit = CommitRecord {
            store_instance_id: head.public.store_instance_id.clone(),
            commit_seq: head.public.commit_seq,
            parent_commit: None,
            undo_target: Some(UndoTarget::Genesis),
            recipe_rev: head.public.recipe_rev.clone(),
            action: CommitAction::Edit,
            artifacts: Vec::new(),
            build_key: None,
            message: None,
            audit: None,
        };
        head.public.head_commit = Some(store.put_json(ObjectKind::Commit, &commit).unwrap());
        index.bind(&head.public);
        head.receipt_index_object = Some(store.put_json(ObjectKind::ReceiptIndex, &index).unwrap());
        guard.write_head(&head).unwrap();
        (head.public, policy)
    }

    #[test]
    fn legacy_strict_asset_policy_survives_replay_and_inherited_edits() {
        let fixture = Fixture::default();
        let template = json!({
            "schema_version":1, "params":{"width":{"type":"float","default":1.0}},
            "defs":{
                "external":{"op":"external_part","logical_ref":"main.mesh"},
                "block":{"op":"box","size":[{"$param":"width"},1,1]}
            },
            "roots":[{"source":"block"}]
        });
        let ingest = inline(&[("main.mesh", b"asset bytes")]);
        let (head, legacy_policy) = seed_legacy_strict_revision(&fixture, &template, &ingest);
        let host = PresetHost::default();
        let session = Session::new(fixture.store.clone()).with_host(host.clone());
        let run = |request: Value, control: &SessionControl, preset| {
            let receipt = session.execute_json(&request.to_string(), control).unwrap();
            assert!(!receipt.rejected(), "{:?}", receipt.gate_failures);
            assert_eq!(
                std::mem::take(&mut *host.imports.lock().unwrap()),
                [(ImportMode::Strict, Some(preset))]
            );
            receipt
        };
        let policy = || {
            let receipt = session
                .execute_json(r#"{"tool":"query","action":"inspect"}"#, &fixture.control)
                .unwrap();
            receipt.data["revision"]["import_policy"].clone()
        };
        let expected_policy = serde_json::to_value(&legacy_policy).unwrap();
        let build = json!({"tool":"build","revision":{"commit":head.head_commit},"lint":{}});
        let original = run(build.clone(), &fixture.control, GltfStrictPreset::Exact);
        assert!(original.build_key.is_some());

        let edit = |id, op| json!({"tool":"edit","request_id":id,"expected_head":"force_latest","ops":[op]});
        for (id, op) in [
            (
                "param",
                json!({"op":"set_param","name":"width","value":2.0}),
            ),
            ("replace", json!({"op":"replace_recipe","recipe":template})),
        ] {
            let receipt = run(edit(id, op), &fixture.control, GltfStrictPreset::Exact);
            assert!(receipt.committed);
            assert_eq!(policy(), expected_policy);
        }

        #[cfg(all(feature = "fs", not(target_family = "wasm")))]
        {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().canonicalize().unwrap();
            std::fs::write(root.join("main.mesh"), b"refreshed bytes").unwrap();
            let control = SessionControl {
                asset_root: Some(root),
                ..fixture.control.clone()
            };
            let receipt = run(
                edit(
                    "refresh",
                    json!({"op":"replace_recipe","recipe":template,"refresh_assets":true}),
                ),
                &control,
                GltfStrictPreset::Exact,
            );
            assert!(receipt.committed);
            assert_eq!(
                receipt.changed_parts.unwrap().assets.scopes.modified,
                ["main.mesh"]
            );
            assert_eq!(policy(), expected_policy);
        }

        let mut fresh = edit("fresh-strict", json!({"op":"set_name","name":"new strict"}));
        fresh["import_policy"] = json!({"strict":true});
        let committed = run(fresh, &fixture.control, GltfStrictPreset::KhronosValidator);
        assert!(committed.committed);
        assert_eq!(policy()["gltf_strict_preset"], "khronos_validator");
        let historical = run(build, &fixture.control, GltfStrictPreset::Exact);
        assert_eq!(historical.build_key, original.build_key);
        assert_eq!(historical.audit_profile_key, original.audit_profile_key);
    }
}
