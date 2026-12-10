use serde_json::{Value, json};

use super::{array, count, flag, id, nullable, number, object, revision, string_enum, text};

pub(super) fn asset_ingest() -> Value {
    let entry = object(
        json!({
            "status": string_enum(&["present", "decode_failed", "missing"]),
            "byte_len": nullable(count()),
            "sha256": nullable(id()),
            "object_id": nullable(id()),
            "model_dep_digest": nullable(id()),
        }),
        &["status"],
    );
    let lock = object(
        json!({
            "assets": map(object(json!({"format_id": text(), "nested_format_ids": nullable(array(text())), "content_digest": id(), "files": map(entry)}), &["format_id", "content_digest", "files"])),
            "authorized_root_prefix": nullable(text()),
        }),
        &["assets"],
    );
    object(
        json!({
            "asset_root": nullable(text()),
            "files": map(array(json!({"type": "integer", "minimum": 0, "maximum": 255}))),
            "expected_asset_lock": nullable(lock),
        }),
        &[],
    )
}

fn map(value: Value) -> Value {
    json!({ "type": "object", "additionalProperties": value })
}

pub(super) fn import_policy() -> Value {
    object(
        json!({
            "strict": flag(),
            "gltf_strict_preset": nullable(string_enum(&["khronos_validator", "exact"])),
            "image_load_policy": { "const": "load" },
            "required_formats": array(text()),
            "explicit_required_formats": nullable(array(text())),
        }),
        &[],
    )
}

pub(super) fn materialize() -> Value {
    object(
        json!({ "output_dir": text(), "overwrite": flag(), "target_filenames": map(text()) }),
        &["output_dir"],
    )
}

pub(super) fn output_properties() -> Value {
    json!({
        "delivery": delivery(),
        "renders": array(render()),
        "exports": array(object(json!({
            "filename": text(), "format": nullable(text()), "bake_at": nullable(pose()),
            "clip": nullable(json!({"type": "string", "description": "OpenUSD timeline by name or zero-based index. Use name:0 for a numeric name."})),
            "compress": nullable(string_enum(&["none", "quantize", "meshopt"])),
            "usd_physics_dialect": {"enum": ["core", "newton", "physx"], "default": "core"},
        }), &["filename"])),
        "visual_diff": nullable(object(json!({ "against": revision(), "render": visual_diff_render() }), &["against", "render"])),
        "checkout_recipe": nullable(object(json!({
            "filename": text(), "template": flag(), "asset_lock_filename": nullable(text()),
            "format": string_enum(&["json", "bzi"]),
        }), &["filename"])),
    })
}

pub(super) fn delivery() -> Value {
    object(
        json!({
            "target": string_enum(&["none", "unity", "unreal", "godot", "bevy", "web"]),
            "output_format": nullable(text()),
            "optimize": nullable(flag()),
            "pack_uvs": flag(),
            "uv_padding": nullable(count()),
            "uv_resolution": nullable(count()),
            "lightmap_uv": flag(),
            "max_batch_extent": nullable(json!({"type": "number", "exclusiveMinimum": 0, "x-baozi-unit": "m"})),
            "uv_scope": nullable(string_enum(&["per-material", "scene"])),
            "uv_destination": nullable(json!({"oneOf": [
                {"const": "auto"},
                object(json!({"new": count()}), &["new"]),
                object(json!({"replace": count()}), &["replace"]),
            ]})),
            "normal_handedness": string_enum(&["auto", "opengl", "directx"]),
            "compress": nullable(string_enum(&["none", "quantize", "meshopt"])),
            "max_texture_size": nullable(count()),
            "embed_mating_metadata": flag(),
        }),
        &[],
    )
}

fn named_render_view() -> Value {
    string_enum(&["iso", "front", "back", "left", "right", "top", "bottom"])
}

fn render() -> Value {
    let view = json!({"oneOf": [named_render_view(), object(json!({"orbit": object(json!({
        "azimuth_deg": {"type":"number", "minimum":-180, "maximum":180},
        "elevation_deg": {"type":"number", "minimum":-90, "maximum":90},
    }), &["azimuth_deg", "elevation_deg"])}), &["orbit"])]});
    let mut mode = string_enum(&[
        "clay",
        "normals",
        "wireframe",
        "meshlets",
        "albedo",
        "shaded",
        "pbr",
        "contact",
        "part_id",
        "depth",
    ]);
    mode["description"] = json!(
        "Depth encodes visible surfaces as linear grayscale from 40 (far) to 255 (near), with a black background and no display overlays."
    );
    object(
        json!({
            "filename": text(),
            "mode": mode,
            "shading": nullable(string_enum(crate::RenderShading::NAMES)),
            "view": nullable(view),
            "size": nullable(count()),
            "show_grid": nullable(flag()),
            "show_overlay": nullable(flag()),
            "focus_part": nullable(text()),
            "ghost_alpha": nullable(json!({"type":"number", "minimum":0, "maximum":1})),
            "clip_plane": nullable(object(json!({
                "normal": {"type":"array", "minItems":3, "maxItems":3, "items":number()},
                "offset_m": {"type":"number", "x-baozi-unit":"m"},
            }), &["normal", "offset_m"])),
            "ssao": nullable(flag()),
            "studio_ibl": nullable(flag()),
            "show_dimensions": nullable(flag()),
            "vlm_hud": nullable(flag()),
        }),
        &["filename"],
    )
}

pub(super) fn render_query() -> Value {
    let render = render();
    let fields = &render["properties"];
    json!({
        "revision": revision(),
        "mode": fields["mode"],
        "shading": fields["shading"],
        "pose_at": nullable(json!({"type":"number", "x-baozi-unit":"s"})),
        "clip": nullable(text()),
        "layout": nullable(string_enum(&["quad", "ortho-quad", "ortho_quad", "single"])),
        "view": fields["view"],
        "size": nullable(json!({"type":"integer", "minimum":2, "maximum":2048})),
        "vlm_hud": flag(),
        "section_plane": nullable(json!({"type":"string", "description":"World cut coordinate such as +z=12.5mm"})),
        "focus_part": fields["focus_part"],
        "ghost_alpha": fields["ghost_alpha"],
        "ssao": flag(),
        "no_grid": flag(),
        "no_overlay": flag(),
    })
}

fn visual_diff_render() -> Value {
    let disabled = nullable(json!({"const": false}));
    object(
        json!({
            "filename": text(),
            "mode": string_enum(&["clay", "normals", "albedo"]),
            "view": nullable(named_render_view()),
            "size": nullable(count()),
            "ssao": disabled,
            "show_dimensions": disabled,
            "vlm_hud": disabled,
        }),
        &["filename"],
    )
}

pub(super) fn verify() -> Value {
    object(
        json!({
            "fail_on": string_enum(&["info", "warning", "error"]),
            "strict": {"type": "boolean", "default": crate::VerifySpec::default().strict},
            "max_texture_size": nullable(count()),
            "for_export": nullable(text()),
            "contact_config": object(json!({
                "enabled": flag(), "contact_tolerance_meters": number(), "near_gap_threshold_meters": number(),
                "warn_on_near_gap": flag(), "fail_on_unknown": flag(), "max_bodies": count(),
                "max_candidate_pairs": count(), "max_triangle_checks": count(), "max_reported_pairs": count(),
                "max_memory_bytes": count(),
                "role_filter": nullable(string_enum(&["all", "collision_only", "visual_only", "manufacturable", "structural_visual"])),
            }), &[]),
            "pose": pose(),
            "kinematic_sweep": nullable(object(json!({
                "samples_per_joint": {"type": "integer", "minimum": 2, "maximum": 33},
                "check_pairs": flag(),
                "exempt_direct_joint_neighbors": flag(),
            }), &[])),
        }),
        &[],
    )
}

pub(super) fn pose() -> Value {
    json!({"oneOf": [
        object(json!({"kind": {"const": "rest"}}), &["kind"]),
        object(json!({
            "kind": {"const": "at_time"},
            "clip": {"oneOf": [
                {"const": "default_first"},
                object(json!({"index": count()}), &["index"]),
                object(json!({"name": text()}), &["name"]),
            ]},
            "time_seconds": number(),
        }), &["kind", "time_seconds"]),
    ]})
}
