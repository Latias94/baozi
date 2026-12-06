use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::sync::{Arc, Mutex};

use baozi_core::Scene;
use baozi_eval::ContactMatingExemption;
use baozi_import::{
    AssetHandle, AssetIo, AssetObservation, AssetPath, ImportError, ImportOptions, ObservedAsset,
};
use baozi_model::ModelBudget;
use baozi_model::recipe::ParamValue;
use baozi_model::recipe::text::{TextParseBudget, parse_recipe_bzi};
use baozi_session::*;
use serde_json::{Value, json};

fn run(session: &Session, request: Value) -> SessionReceipt {
    session
        .execute_json(&request.to_string(), &SessionControl::default())
        .unwrap()
}

fn edit(id: &str, ops: Vec<Value>) -> Value {
    json!({"tool":"edit", "request_id":id, "expected_head":"force_latest", "ops":ops})
}

fn replace(source: &str, params: Value) -> Value {
    json!({"op":"replace_recipe", "recipe":source, "params":params})
}

fn set(name: &str, value: Value) -> Value {
    json!({"op":"set_param", "name":name, "value":value})
}

fn uint(value: u64) -> Value {
    json!({"kind":"uint", "value":value})
}

fn commit(session: &Session, request: Value) -> SessionReceipt {
    let receipt = run(session, request);
    assert!(receipt.committed, "{:#?}", receipt.gate_failures);
    receipt
}

fn inspect(session: &Session) -> RecipeRevision {
    let receipt = run(session, json!({"tool":"query", "action":"inspect"}));
    serde_json::from_str(&receipt.data["revision"].to_string()).unwrap()
}

fn head(session: &Session) -> SessionHead {
    session.head(&SessionControl::default()).unwrap()
}

fn assert_values(left: &BTreeMap<String, ParamValue>, right: &BTreeMap<String, ParamValue>) {
    assert_eq!(left, right);
    for (name, lhs) in left {
        if let ParamValue::Float(lhs) = lhs {
            let ParamValue::Float(rhs) = right[name] else {
                panic!("wrong variant for {name}")
            };
            assert_eq!(lhs.to_bits(), rhs.to_bits(), "{name}");
        }
    }
}

fn checkout(session: &Session, revision: &RecipeRevision, limit: usize) -> String {
    let bytes = revision
        .checkout_with_format(
            true,
            CheckoutRecipeFormat::Bzi,
            &session.budget().model,
            limit,
        )
        .unwrap();
    let receipt = run(
        session,
        json!({
            "tool":"build", "checkout_recipe":{"filename":"template.bzi", "template":true, "format":"bzi"}
        }),
    );
    assert!(!receipt.rejected(), "{:?}", receipt.gate_failures);
    assert_eq!(
        receipt.artifacts[0].object_id,
        object_id(ObjectKind::Artifact, &bytes)
    );
    let source = String::from_utf8(bytes).unwrap();
    let parsed = parse_recipe_bzi(
        &source,
        &session.budget().model,
        &TextParseBudget::default(),
        &session.budget().templates,
    )
    .unwrap();
    assert_eq!(parsed.recipe().digest().unwrap(), revision.recipe_digest);
    assert_values(&parsed.resolved.resolved_params, &revision.resolved_params);
    assert_values(&parsed.param_overrides, &revision.param_overrides);
    source
}

type SceneSnapshot = (Scene, Vec<ContactMatingExemption>);

#[derive(Clone, Default)]
struct SceneProbe {
    snapshot: Arc<Mutex<Option<SceneSnapshot>>>,
    ambiguous: bool,
}

impl SceneProbe {
    fn take(&self) -> SceneSnapshot {
        self.snapshot.lock().unwrap().take().unwrap()
    }
}

impl SessionHost for SceneProbe {
    fn condition_scene(
        &self,
        scene: &mut Scene,
        _: &DeliverySpec,
        mating: &mut Vec<ContactMatingExemption>,
        _: &SessionControl,
    ) -> Result<HostDiagnostics, SessionError> {
        if self.ambiguous {
            // Host-produced scenes can contain duplicate names. Authored placements cannot.
            let duplicate = scene
                .nodes_iter()
                .find(|(_, node)| node.name.as_deref() == Some("near_b"))
                .unwrap()
                .0;
            scene[duplicate].name = Some("near_a".into());
        }
        *self.snapshot.lock().unwrap() = Some((scene.clone(), mating.clone()));
        Ok(HostDiagnostics::default())
    }
}

// An extruded profile exercises the through-hole geometry with the default
// session features, which do not include a CSG backend.
const FLANGE: &str = r#"bzi 1
# Machine the flange and its optional boss.
param bolt_count: uint = 6 [4..12]
param with_boss: bool = true
override bolt_count = uint(5)
fn ring(x: length, z: length, radius: length, clockwise: bool) -> [[length; 2]] {
    [for j in 0..32 {
        let a = (if clockwise { -360deg } else { 360deg }) * j / 32
        [x + radius * cos(a), z + radius * sin(a)]
    }]
}
fn section(count: uint) -> profile {
    profile {outer: ring(0, 0, 45mm, false), holes: [for i in 0..count {
        let a = 360deg * i / count
        ring(31mm * cos(a), 31mm * sin(a), 3mm, true)
    }]}
}
part plate(count: uint) -> shape {
    extrude {profile: section(count), height: 10mm} | translate(0, 0, 0)
}
flange = plate(bolt_count)
root {source: flange, name: flange}
if with_boss {
    boss = cylinder(14mm, 10mm, 32) | translate(0, 10mm, 0)
    root {source: boss, name: boss}
}
assert bolt_count >= 5, "at least five bolts"
"#;

type Triangle = [[f64; 3]; 3];

fn flange_triangles(scene: &Scene) -> Vec<Triangle> {
    let world = scene.compute_world_transforms();
    scene
        .mesh_instances
        .iter()
        .flat_map(|instance| {
            let transform = world.get(instance.node).unwrap();
            scene[instance.mesh]
                .primitives
                .iter()
                .flat_map(move |primitive| {
                    (0..primitive.corner_count()).step_by(3).map(move |corner| {
                        [0, 1, 2].map(|offset| {
                            transform.transform_point3_f64(
                                primitive
                                    .positions
                                    .get_f64(primitive.vertex_index(corner + offset)),
                            )
                        })
                    })
                })
        })
        .collect()
}

fn vertical_hit(mesh: &[Triangle], x: f64, z: f64) -> bool {
    mesh.iter().any(|&[a, b, c]| {
        let cross = |u: [f64; 2], v: [f64; 2]| u[0] * v[1] - u[1] * v[0];
        let u = [b[0] - a[0], b[2] - a[2]];
        let v = [c[0] - a[0], c[2] - a[2]];
        let q = [x - a[0], z - a[2]];
        let area = cross(u, v);
        if area.abs() < 1e-15 {
            return false;
        }
        let s = cross(q, v) / area;
        let t = cross(u, q) / area;
        s >= -1e-10 && t >= -1e-10 && s + t <= 1.0 + 1e-10
    })
}

fn check_flange(scene: &Scene, count: usize, has_boss: bool) {
    let mesh = flange_triangles(scene);
    let covered = |r, a: f64| vertical_hit(&mesh, r * a.cos(), r * a.sin());
    let sampled = (0..720)
        .map(|i| covered(0.031, TAU * (f64::from(i) + 0.37) / 720.0))
        .collect::<Vec<_>>();
    assert_eq!(
        (0..720)
            .filter(|&i| !sampled[i] && sampled[(i + 719) % 720])
            .count(),
        count
    );
    for i in 0..count {
        let angle = TAU * (i as f64) / (count as f64);
        assert!(!covered(0.031, angle));
        assert!(covered(0.025, angle) && covered(0.037, angle));
    }
    let top = mesh
        .iter()
        .flatten()
        .map(|p| p[1])
        .max_by(f64::total_cmp)
        .unwrap();
    assert!(
        (top - if has_boss { 0.015 } else { 0.005 }).abs() < 1e-8,
        "{top}"
    );
}

#[test]
fn flange_reexpands_after_each_set_and_checks_out_the_authored_template() {
    let probe = SceneProbe::default();
    let session = Session::new(MemoryStore::new()).with_host(probe.clone());
    commit(
        &session,
        edit("six", vec![replace(FLANGE, json!({"bolt_count":uint(6)}))]),
    );
    check_flange(&probe.take().0, 6, true);
    let start = head(&session);
    let failed = run(
        &session,
        edit(
            "invalid-intermediate",
            vec![set("bolt_count", uint(4)), set("bolt_count", uint(8))],
        ),
    );
    assert!(
        failed
            .gate_failures
            .iter()
            .any(|gate| gate.message.contains("at least five bolts")),
        "{:?}",
        failed.gate_failures
    );
    assert_eq!(head(&session), start);

    let preview = inspect(&session)
        .preview_bzi_expansion(
            &BTreeMap::from([
                ("bolt_count".into(), ParamValue::Uint(8)),
                ("with_boss".into(), ParamValue::Bool(false)),
            ]),
            session.budget(),
            &SessionControl::default(),
        )
        .unwrap();
    commit(
        &session,
        edit(
            "eight",
            vec![set("bolt_count", uint(8)), set("with_boss", json!(false))],
        ),
    );
    check_flange(&probe.take().0, 8, false);
    let eight = inspect(&session);
    assert_eq!(eight.recipe_digest, preview.recipe().digest().unwrap());
    let eight_text = checkout(&session, &eight, usize::MAX);
    assert!(eight_text.contains("override bolt_count = uint(8)"));
    assert!(eight_text.contains("override with_boss = false"));

    commit(&session, edit("default", vec![set("bolt_count", uint(6))]));
    check_flange(&probe.take().0, 6, false);
    let revision = inspect(&session);
    assert_eq!(revision.param_overrides["bolt_count"], ParamValue::Uint(6));
    let text = checkout(&session, &revision, usize::MAX);
    assert_eq!(
        text,
        FLANGE.replace("uint(5)", "uint(6)") + "override with_boss = false\n"
    );
}

#[test]
fn checkout_preserves_five_byte_header_comments_crlf_and_exact_override_bits() {
    let session = Session::new(MemoryStore::new());
    commit(&session, edit("minimal", vec![replace("bzi 1", json!({}))]));
    assert_eq!(checkout(&session, &inspect(&session), 5), "bzi 1");

    let source = "\u{feff}bzi 1\r\nparam n:uint = 1\r\nparam p:length = 0mm\r\nparam m:angle = 0deg\r\nparam z:float = 0\r\noverride n = uint( # keep\r\n 1)\r\n# EOF";
    commit(&session, edit("embedded", vec![replace(source, json!({}))]));
    assert_eq!(inspect(&session).param_overrides["n"], ParamValue::Uint(1));
    let request = edit(
        "bits",
        vec![
            set("n", uint(8)),
            set("p", json!("positive")),
            set("m", json!("negative")),
            set("z", json!("zero")),
        ],
    );
    let request = request
        .to_string()
        .replace("\"positive\"", "5e-324")
        .replace("\"negative\"", "-5e-324")
        .replace("\"zero\"", "-0.0");
    let receipt = session
        .execute_json(&request, &SessionControl::default())
        .unwrap();
    assert!(receipt.committed, "{:?}", receipt.gate_failures);
    let revision = inspect(&session);
    let text = checkout(&session, &revision, usize::MAX);
    assert!(text.starts_with('\u{feff}'));
    assert_eq!(text.lines().count(), text.matches("\r\n").count());
    for fragment in [
        "uint( # keep\r\n 8)",
        "# EOF\r\n",
        "float(5e-324)",
        "float(-5e-324)",
        "float(-0.0)",
    ] {
        assert!(text.contains(fragment), "missing {fragment:?} in {text:?}");
    }
    let envelope = String::from_utf8(revision.checkout(true).unwrap()).unwrap();
    #[derive(serde::Deserialize)]
    struct Envelope {
        template_bzi: String,
        param_overrides: Box<serde_json::value::RawValue>,
    }
    let wire: Envelope = serde_json::from_str(&envelope).unwrap();
    assert_eq!(wire.template_bzi, source);
    let replay = Session::new(MemoryStore::new());
    let frame = format!(
        r#"{{"tool":"edit","request_id":"import","expected_head":"force_latest","ops":[{{"op":"replace_recipe","recipe":{},"params":{}}}]}}"#,
        serde_json::to_string(&wire.template_bzi).unwrap(),
        wire.param_overrides
    );
    assert!(
        replay
            .execute_json(&frame, &SessionControl::default())
            .unwrap()
            .committed
    );
    let restored = inspect(&replay);
    assert_values(&restored.param_overrides, &revision.param_overrides);
    assert_values(&restored.resolved_params, &revision.resolved_params);
    assert_eq!(restored.recipe_digest, revision.recipe_digest);
}

fn wire_edit(raw_recipe: &str) -> String {
    format!(
        r#"{{"tool":"edit","request_id":"same","expected_head":"force_latest","ops":[{{"op":"replace_recipe","recipe":{raw_recipe}}}]}}"#
    )
}

#[test]
fn request_identity_normalizes_only_bzi_leaves_and_comment_edits_change_revision() {
    let session = Session::new(MemoryStore::new());
    let control = SessionControl::default();
    let execute = |recipe| session.execute_json(&wire_edit(recipe), &control);
    let json = execute(r#"{"schema_version":1}"#).unwrap();
    assert!(json.committed);
    for conflict in [r#"{ "schema_version":1}"#, r#""bzi 1\n""#] {
        assert_eq!(
            execute(conflict).unwrap_err().kind,
            SessionErrorKind::IdempotencyConflict
        );
    }
    let session = Session::new(MemoryStore::new());
    for raw in ["null", "0", "true", "[]"] {
        assert_eq!(
            session
                .execute_json(&wire_edit(raw), &control)
                .unwrap_err()
                .kind,
            SessionErrorKind::InvalidRequest
        );
    }
    let first = session
        .execute_json(&wire_edit(r#""bzi 1\n# caf\u00e9""#), &control)
        .unwrap();
    let replay = session
        .execute_json(&wire_edit(r#""bzi 1\u000a# café""#), &control)
        .unwrap();
    assert!(first.committed && !first.replayed && replay.replayed);
    assert_eq!(first.head, replay.head);
    let original = inspect(&session);
    let later = commit(
        &session,
        edit("comment", vec![replace("bzi 1\n# edited", json!({}))]),
    );
    assert_ne!(later.head.recipe_rev, first.head.recipe_rev);
    assert_eq!(inspect(&session).recipe_digest, original.recipe_digest);
    assert!(later.changed_parts.unwrap().template_changed);
    assert_eq!(
        run(&session, json!({"tool":"query","action":"summary"})).data["template_attached"],
        true
    );
    let profile = serde_json::to_value(CompileProfile::default()).unwrap();
    commit(
        &session,
        edit(
            "profile",
            vec![json!({"op":"set_compile_profile", "profile":profile})],
        ),
    );
    assert_eq!(
        inspect(&session).template_bzi_source.as_deref(),
        Some("bzi 1\n# edited")
    );
    let detached = commit(
        &session,
        edit(
            "detach",
            vec![
                json!({"op":"set_name","name":"first"}),
                json!({"op":"set_name","name":"second"}),
            ],
        ),
    );
    assert_eq!(
        detached
            .new_findings
            .iter()
            .filter(|finding| finding.code == "session.template_detached")
            .count(),
        1
    );
    assert!(!inspect(&session).template_attached());
    assert!(inspect(&session).param_overrides.is_empty());
}

struct InlineAsset;

impl SessionHost for InlineAsset {
    fn supports_import_format(&self, id: &str) -> bool {
        id == "fixture"
    }

    fn import_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        _: &ImportOptions,
    ) -> Result<HostImport, ImportError> {
        let AssetHandle::Bytes(bytes) = io.open(path).unwrap() else {
            panic!("expected CAS bytes")
        };
        assert_eq!(&*bytes, &[1, 2, 3]);
        Ok(HostImport {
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
        })
    }
}

#[test]
fn reexpansion_locks_even_unplaced_refs_and_prunes_them_on_disable() {
    let session = Session::new(MemoryStore::new()).with_host(InlineAsset);
    let source = r#"bzi 1
param active:bool = false
stable = external_part("stable.mesh")
if active { unused = external_part("source.mesh") }
"#;
    let mut attach = edit("attach", vec![replace(source, json!({}))]);
    attach["asset_ingest"] = json!({"files":{"stable.mesh":[1,2,3]}});
    commit(&session, attach);
    for cycle in 0..2 {
        let baseline = head(&session);
        let before = inspect(&session).asset_lock;
        assert_eq!(before.assets.len(), 1);
        assert!(before.assets.contains_key("stable.mesh"));
        let mut request = edit(&format!("on-{cycle}"), vec![set("active", json!(true))]);
        let error = session
            .execute_json(&request.to_string(), &SessionControl::default())
            .unwrap_err();
        assert_eq!(error.kind, SessionErrorKind::UnpinnedAssetAccess);
        assert_eq!(head(&session), baseline);
        assert_eq!(inspect(&session).asset_lock, before);
        request["asset_ingest"] = json!({"files":{"source.mesh":[1,2,3], "stable.mesh":[1,2,3]}});
        commit(&session, request);
        let active = inspect(&session);
        assert!(active.asset_lock.assets.contains_key("source.mesh"));
        assert!(
            active
                .recipe(&ModelBudget::default())
                .unwrap()
                .roots
                .is_empty()
        );
        commit(
            &session,
            edit(&format!("off-{cycle}"), vec![set("active", json!(false))]),
        );
        assert_eq!(inspect(&session).asset_lock, before);
    }
}

#[test]
fn bzi_work_budget_carries_across_ops_and_edit_checkout_readback() {
    let session = Session::new(MemoryStore::new()).with_budget(SessionBudget {
        model: ModelBudget {
            max_nodes: 3,
            ..ModelBudget::default()
        },
        ..SessionBudget::default()
    });
    let source = "bzi 1\nparam x: bool = false\nbase = box(1,1,1)\nif x { extra = box(1,1,1) }";
    commit(&session, edit("initial", vec![replace(source, json!({}))]));
    let baseline = head(&session);
    let mut checkout = edit("checkout", vec![set("x", json!(true))]);
    checkout["outputs"] =
        json!({"checkout_recipe":{"filename":"template.bzi","template":true,"format":"bzi"}});
    let batch = edit("batch", vec![set("x", json!(true)); 3]);
    for request in [batch, checkout] {
        let failed = run(&session, request);
        assert!(
            failed
                .gate_failures
                .iter()
                .any(|gate| gate.code == "budget_exceeded"),
            "{:?}",
            failed.gate_failures
        );
        assert!(!failed.committed && failed.artifacts.is_empty());
        assert_eq!(head(&session), baseline);
    }
    commit(&session, edit("single", vec![set("x", json!(true))]));
}

const CONTACTS: &str = r#"bzi 1
param leading:bool = false
block = box(1m,1m,1m)
cap = box(200mm,200mm,200mm)
base = define_sockets {source: block, sockets: [{name: eccentric, origin: [250mm,500mm,-100mm], up: [0,1,0], forward: [0,0,1]}]}
if leading { root {source: block, name: extra, transform: {translate: [-10m,0,0]}} }
root {source: block, name: near_a}
root {source: block, name: near_b, transform: {translate: [1.002m,200mm,100mm]}}
root {source: base, name: base, transform: {translate: [10m,0,0]}, children: [
    {source: cap, name: mounted, attach: socket(named(eccentric), anchor(bottom_center), 20mm)}
]}
"#;

#[test]
fn contact_ids_survive_a_leading_branch_and_named_socket_pose_is_recomputed() {
    let contact_edit = |id, ops| {
        let mut request = edit(id, ops);
        request["verify"] = json!({"contact_config":{"enabled":true,"fail_on_unknown":false}});
        request
    };
    for names in ["unique", "anonymous", "ambiguous"] {
        let probe = SceneProbe {
            ambiguous: names == "ambiguous",
            ..SceneProbe::default()
        };
        let session = Session::new(MemoryStore::new()).with_host(probe.clone());
        let source = match names {
            "anonymous" => CONTACTS.replace(", name: near_a", ""),
            _ => CONTACTS.to_owned(),
        };
        let before = commit(
            &session,
            contact_edit("before", vec![replace(&source, json!({}))]),
        );
        let a = probe.take();
        let after = commit(
            &session,
            contact_edit("after", vec![set("leading", json!(true))]),
        );
        let b = probe.take();
        for (scene, mating) in [a, b] {
            let (mounted, _) = scene
                .nodes_iter()
                .find(|(_, node)| node.name.as_deref() == Some("mounted"))
                .unwrap();
            let world = scene.compute_world_transforms();
            let center = world.get(mounted).unwrap().transform_point3_f64([0.0; 3]);
            for (actual, expected) in center.into_iter().zip([10.25, 0.52, -0.1]) {
                assert!((actual - expected).abs() < 1e-6, "{center:?}");
            }
            assert_eq!(mating.len(), 1);
            let patch = &mating[0];
            let plane = world
                .get(patch.reference_node)
                .unwrap()
                .transform_point3_f64(patch.plane_point_local);
            for (actual, expected) in plane.into_iter().zip([10.25, 0.5, -0.1]) {
                assert!((actual - expected).abs() < 1e-6, "{plane:?}");
            }
            assert_eq!(patch.child_leaf_nodes, scene[mounted].children);
        }
        if names == "unique" {
            assert_eq!(after.delta_mode, DeltaMode::Delta, "{after:#?}");
            assert_eq!(after.resolved_count, 0);
            let get_id = |receipt: SessionReceipt| {
                receipt
                    .new_findings
                    .into_iter()
                    .find(|f| f.code == "contact.near_gap")
                    .unwrap()
                    .diagnostic_id()
            };
            let id = get_id(before);
            let audit = run(
                &session,
                json!({"tool":"query","action":"lint","verify":{"contact_config":{"enabled":true,"fail_on_unknown":false}}}),
            );
            assert_eq!(get_id(audit), id);
        } else {
            assert_eq!(after.delta_mode, DeltaMode::Partial, "{names}");
            assert!(!after.finding_set_complete);
        }
    }
}

#[test]
fn reexpansion_shares_private_materials_and_preserves_numeric_selector_hits() {
    let probe = SceneProbe::default();
    let session = Session::new(MemoryStore::new()).with_host(probe.clone());
    let source = r#"bzi 1
param private:bool = false
material "é" {base_color: [1,0,0,1]}
material "雪" {base_color: [0,1,0,1]}
part ornament() -> shape {
    material coat {base_color: [0,0,1,1]}
    box(5mm, 5mm, 5mm) | paint(all, coat)
}
blank = box(10mm, 10mm, 10mm)
top = paint(blank, {facing: {dir: [0,1,0], angle_tol_deg: 1deg}}, "é")
selected = paint_material {source: top, selector: {material: 1}, material: "雪", assertion: {exact_count: 1}}
root {source: selected}
if private {
    for index in 0..200 { unit_{index} = ornament() }
    root {source: unit_0, transform: {translate: [20mm,0,0]}}
}
"#;
    commit(
        &session,
        edit("materials", vec![replace(source, json!({}))]),
    );
    let before = probe.take().0;
    commit(&session, edit("private", vec![set("private", json!(true))]));
    let after = probe.take().0;
    let graph = inspect(&session).recipe(&ModelBudget::default()).unwrap();
    assert_eq!(
        graph
            .materials
            .keys()
            .filter(|name| name.starts_with("~__mat__"))
            .count(),
        1
    );
    assert_eq!(
        graph
            .defs
            .keys()
            .filter(|name| name.starts_with("unit_") && !name.contains('.'))
            .count(),
        200
    );
    for scene in [before, after] {
        let mesh = &scene[scene.mesh_instances[0].mesh];
        let mut repainted = 0;
        for primitive in &mesh.primitives {
            let name = primitive.material.and_then(|id| scene[id].name.as_deref());
            assert_ne!(name, Some("é"));
            if name == Some("雪") {
                repainted += primitive.corner_count() / 3;
            }
        }
        assert_eq!(repainted, 2);
    }
}
