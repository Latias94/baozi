use baozi_model::recipe::metadata::RecordKind;
use serde_json::json;

use super::nodes::projection::definitions;
use super::nodes::schema::*;
use super::{Dimension, Operation};

mod payloads;
#[cfg(test)]
mod tests;

pub(crate) fn entries() -> Vec<Operation> {
    let defs = definitions();
    let record = payloads::record;
    let make =
        |name, description, fields, example| entry(name, description, fields, example, &defs);
    let name = || req("name", text());
    let index = || req("index", count());
    let upsert_index = || opt("index", nullable(count()).defaulted(json!(null)));
    let remove = |op, description| make(op, description, vec![name()], json!({"name": "old"}));
    vec![
        make(
            "replace_recipe",
            "Replace the recipe and install its template and explicit overrides",
            vec![
                req("recipe", payloads::recipe()),
                opt("params", map(payloads::param_value()).defaulted(json!({}))),
                opt("refresh_assets", boolean().defaulted(json!(false))),
            ],
            json!({"recipe": {"schema_version": 1, "defs": {"body": {"op": "box", "size": [1, 1, 1]}}}}),
        ),
        make(
            "write_module",
            "Write a relative .bzi file in a bound --recipe workspace. Batch module writes for joint validation and atomic write-through. Unused modules are syntax-checked",
            vec![req("path", text()), req("content", text())],
            json!({"path": "./part.bzi", "content": "bzi 1\npart block() -> shape { box(10mm, 10mm, 20mm) }\n"}),
        ),
        make(
            "set_param",
            "Change one explicit override on the attached template, including the root of a multi-module BZI recipe",
            vec![name(), req("value", payloads::param_value())],
            json!({"name": "width", "value": 1.25}),
        ),
        make(
            "set_compile_profile",
            "Replace the compiler settings while keeping the attached template",
            vec![req("profile", record(RecordKind::CompileProfile))],
            json!({"profile": {"smooth_angle_deg": 30, "normal_weighting": "face_weighted"}}),
        ),
        make(
            "set_name",
            "Set or explicitly clear the recipe display name",
            vec![req("name", nullable(text()))],
            json!({"name": null}),
        ),
        make(
            "upsert_def",
            "Insert or replace a named definition",
            vec![name(), req("def", record(RecordKind::Node))],
            json!({"name": "body", "def": {"op": "box", "size": [1, 1, 2]}}),
        ),
        remove("remove_def", "Remove an existing definition"),
        make(
            "rename_def",
            "Rename a definition and optionally rewrite only definition references",
            vec![
                req("from", text()),
                req("to", text()),
                opt("rewrite_refs", boolean().defaulted(json!(false))),
            ],
            json!({"from": "body", "to": "base", "rewrite_refs": true}),
        ),
        make(
            "patch_def_field",
            "Set a definition field with a JSON Pointer or a simple dot path",
            vec![
                name(),
                req("path", text()),
                req("value", nullable(Schema::new(json!({}), Dimension::Other))),
            ],
            json!({"name": "body", "path": "/size/0", "value": 0.25}),
        ),
        make(
            "upsert_root",
            "Replace a selected root or append a new root",
            vec![
                req("target", record(RecordKind::RootTarget)),
                req("root", record(RecordKind::Placement)),
            ],
            json!({"target": "append", "root": {"source": "body", "name": "model"}}),
        ),
        make(
            "remove_root",
            "Remove an existing root by its current index or unique name",
            vec![req("target", record(RecordKind::ExistingRootTarget))],
            json!({"target": {"index": 0}}),
        ),
        make(
            "set_placement_transform",
            "Replace the transform of a uniquely named authored placement",
            vec![name(), req("transform", record(RecordKind::Transform))],
            json!({"name": "model", "transform": {"translate": [0, 0.25, 0]}}),
        ),
        make(
            "set_placement_material",
            "Set or explicitly clear the material of a uniquely named authored placement",
            vec![name(), req("material", nullable(text()))],
            json!({"name": "model", "material": null}),
        ),
        make(
            "upsert_material",
            "Insert or replace a named material with render and contact properties",
            vec![name(), req("material", record(RecordKind::Material))],
            json!({"name": "steel", "material": {"metallic": 1, "roughness": 0.25,
                "torsional_friction": 0.02, "rolling_friction": 0.001}}),
        ),
        remove(
            "remove_material",
            "Remove an existing material and preserve surviving selector bindings",
        ),
        make(
            "upsert_texture",
            "Insert or replace a named procedural texture",
            vec![name(), req("texture", record(RecordKind::Texture))],
            json!({"name": "checker", "texture": {"kind": "checker", "width": 16, "height": 16,
                "color_a": [1, 1, 1, 1], "color_b": [0, 0, 0, 1], "tiles": [2, 2]}}),
        ),
        remove("remove_texture", "Remove an existing texture"),
        make(
            "upsert_skeleton",
            "Insert or replace a named skeleton",
            vec![name(), req("skeleton", record(RecordKind::Skeleton))],
            json!({"name": "rig", "skeleton": {"joints": [{"name": "hip"}, {"name": "ankle", "parent": "hip"}]}}),
        ),
        remove("remove_skeleton", "Remove an existing skeleton"),
        make(
            "upsert_animation",
            "Replace an animation track by index or append a track",
            vec![
                upsert_index(),
                req("animation", record(RecordKind::Animation)),
            ],
            json!({"animation": {"target": "model", "timestamps": [0, 1], "values": {"translation": [[0, 0, 0], [0, 1, 0]]}}}),
        ),
        make(
            "remove_animation",
            "Remove the animation track at this index",
            vec![index()],
            json!({"index": 0}),
        ),
        make(
            "upsert_motion",
            "Replace a procedural motion by index or append a motion",
            vec![upsert_index(), req("motion", record(RecordKind::Motion))],
            json!({"motion": {"kind": "spin", "target": "model", "axis": [0, 1, 0], "start_time": 0,
            "duration": 1, "start_angle_deg": 0, "angle_deg": 180}}),
        ),
        make(
            "remove_motion",
            "Remove the procedural motion at this index",
            vec![index()],
            json!({"index": 0}),
        ),
    ]
}
