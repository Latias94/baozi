use baozi_model::csg::CsgControl;
use baozi_model::external::ResolvedImageSource;
use baozi_model::recipe::text::parse_recipe_bzi;
use serde_json::json;

use crate::{RecipeRevision, Session};

use super::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\rIDAT\x78\x9c\x63\xe0\x51\xb2\xf0\x03\0\x01\x59\0\xb5\x46\xcb\x2a\x07\0\0\0\0IEND\xae\x42\x60\x82";
const SVG: &str = "<svg width='2' height='2'><circle cx='1' cy='1' r='1' fill='red'/></svg>";
const RECIPE: &str = r#"bzi 1
option up_axis = +Y
texture raster = image { path: "./dot.png" }
texture vector = svg { path: "dot.svg", width: 12, height: 12 }
material paint { base_color_texture: {texture: raster} }
part = box(2, 1, 2)
label = part | project_decal(top, planar {origin: [0, 0.5, 0], u_axis: [1, 0, 0], v_axis: [0, 0, -1], width: 1, height: 1, max_depth: 0.1, front_facing_only: true}, svg { path: "dot.svg" }, 64, 2)
root { source: label, material: paint }
"#;

#[test]
fn snapshots_and_replays_images_without_an_importer_and_invalidates_changed_bytes() {
    let fixture = Fixture::default();
    let host = Host(|_, _, _| panic!("image assets use built-in decoding"));
    let recipe = parse_recipe_bzi(
        RECIPE,
        &Default::default(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    let recipe = recipe.recipe();
    let captured = fixture
        .prepare(
            recipe,
            None,
            Some(&inline(&[("dot.png", PNG), ("dot.svg", SVG.as_bytes())])),
            &host,
        )
        .unwrap();
    assert!(captured.lock.format_ids().next().is_none());
    assert_eq!(
        captured.lock.assets["./dot.png"].content_digest,
        store::sha256_hex(PNG)
    );
    assert_eq!(
        captured.lock.assets["dot.svg"].content_digest,
        store::sha256_hex(SVG.as_bytes())
    );
    let resolve = |resolver: &mut LockedAssetResolver, logical_ref: &str| {
        resolver
            .resolve_image(
                &ExternalAssetRequest {
                    logical_ref: logical_ref.into(),
                    declaring_asset: None,
                },
                &mut ModelLedger::new(&Default::default()),
            )
            .unwrap()
    };
    let mut replay = fixture
        .prepare(recipe, Some(&captured.lock), None, &host)
        .unwrap();
    assert_eq!(replay.lock, captured.lock);
    assert!(
        matches!(resolve(&mut replay.resolver, "./dot.png").source, ResolvedImageSource::Rgba8 { width: 1, height: 1, pixels } if pixels == [12, 34, 56, 78])
    );
    assert!(
        matches!(resolve(&mut replay.resolver, "dot.svg").source, ResolvedImageSource::Svg(text) if text == SVG)
    );
    let build = |assets: &mut PreparedAssets| {
        baozi_model::compile_recipe(
            recipe,
            &Default::default(),
            &Default::default(),
            &mut assets.resolver,
            CsgControl::default(),
        )
        .unwrap()
    };
    let baseline = build(&mut replay);
    assert_eq!(baseline.external_assets["dot.png"], store::sha256_hex(PNG));
    let updated = format!("{SVG}\n");
    let mut ingest = inline(&[("dot.png", PNG), ("dot.svg", updated.as_bytes())]);
    let mut changed = fixture
        .prepare(recipe, Some(&captured.lock), Some(&ingest), &host)
        .unwrap();
    assert_ne!(baseline.build_key, build(&mut changed).build_key);
    ingest.expected_asset_lock = Some(captured.lock);
    assert_eq!(
        fixture
            .prepare(recipe, None, Some(&ingest), &host)
            .err()
            .unwrap()
            .kind,
        Kind::AssetLockMismatch
    );
}

#[test]
fn session_edit_pins_authored_images_for_a_standalone_build() {
    let session = Session::new(MemoryStore::new());
    let control = SessionControl::default();
    let edit = json!({
        "tool":"edit", "request_id":"images", "expected_head":"force_latest",
        "ops":[{"op":"replace_recipe", "recipe":RECIPE}],
        "asset_ingest":{"files":{"dot.png":PNG,"dot.svg":SVG.as_bytes()}}
    });
    let receipt = session.execute_json(&edit.to_string(), &control).unwrap();
    assert!(receipt.committed, "{:?}", receipt.gate_failures);
    let inspected = session
        .execute_json(r#"{"tool":"query","action":"inspect"}"#, &control)
        .unwrap();
    let revision: RecipeRevision =
        serde_json::from_value(inspected.data["revision"].clone()).unwrap();
    assert_eq!(revision.asset_lock.assets.len(), 2);
    let receipt = session
        .execute_json(r#"{"tool":"build"}"#, &control)
        .unwrap();
    assert!(!receipt.rejected(), "{:?}", receipt.gate_failures);
}

#[cfg(all(feature = "fs", unix))]
#[test]
fn native_image_snapshots_reject_parent_segments_and_symlink_escapes() {
    use std::{fs, os::unix::fs::symlink};

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let grant = root.join("grant");
    fs::create_dir(&grant).unwrap();
    fs::write(grant.join("dot.png"), PNG).unwrap();
    fs::write(root.join("dot.svg"), SVG).unwrap();
    symlink(root.join("dot.svg"), grant.join("dot.svg")).unwrap();
    let fixture = Fixture {
        control: SessionControl {
            asset_root: Some(grant.clone()),
            ..SessionControl::default()
        },
        ..Fixture::default()
    };
    let host = Host(|_, _, _| panic!("image assets use built-in decoding"));
    for source in [RECIPE.to_owned(), RECIPE.replace("dot.svg", "../dot.svg")] {
        let parsed = parse_recipe_bzi(
            &source,
            &Default::default(),
            &Default::default(),
            &Default::default(),
        )
        .unwrap();
        assert_eq!(
            fixture
                .prepare(parsed.recipe(), None, None, &host)
                .err()
                .unwrap()
                .kind,
            Kind::PathExcluded
        );
    }
    fs::remove_file(grant.join("dot.svg")).unwrap();
    fs::write(grant.join("dot.svg"), SVG).unwrap();
    let parsed = parse_recipe_bzi(
        RECIPE,
        &Default::default(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    let captured = fixture.prepare(parsed.recipe(), None, None, &host).unwrap();
    assert!(!captured.input_protection.is_empty());
    assert_eq!(captured.lock.object_ids().count(), 2);
}
