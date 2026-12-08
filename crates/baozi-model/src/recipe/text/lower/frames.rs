use super::*;
use serde_json::json;

impl Lowerer<'_, '_> {
    pub(super) fn lower_frame_operation(
        &mut self,
        node: &mut Json,
        original_bytes: usize,
        span: TextSpan,
    ) -> Result<(), TextError> {
        let node = node.as_object_mut().expect("shape operation record");
        match node.get("op").and_then(Json::as_str) {
            Some("cut_on" | "boss_on") => self.frame_feature(node, span)?,
            Some("socket_frames") => {
                let sockets = take(node, "sockets", span)?;
                let operation =
                    self.frame_record([("kind", json!("define_sockets")), ("sockets", sockets)])?;
                self.set_face_operation(node, operation)?;
            }
            Some("project_decal") if node.contains_key("on") => self.frame_decal(node, span)?,
            _ => return Ok(()),
        }
        self.json_bytes.len = original_bytes;
        self.json_bytes.value(node)?;
        Ok(())
    }

    fn frame_feature(
        &mut self,
        node: &mut Map<String, Json>,
        span: TextSpan,
    ) -> Result<(), TextError> {
        let kind = if node["op"] == "cut_on" {
            "cut_extrude"
        } else {
            "boss_extrude"
        };
        let mut frame = take(node, "frame", span)?;
        if let Some(offset) = node.remove("offset").filter(|value| !value.is_null()) {
            self.ledger.charge_buffer(3, size_of::<Json>())?;
            frame = self.frame_record([
                ("kind", json!("transform")),
                ("base", frame),
                (
                    "translate_local",
                    Json::Array(vec![json!(0), json!(0), offset]),
                ),
            ])?;
        }
        let mut operation = Map::new();
        self.insert_fixed(&mut operation, "kind", Json::from(kind))?;
        for key in [
            "profile",
            "depth",
            "height",
            "through_margin",
            "embed_margin",
            "top_chamfer",
            "top_fillet_m",
            "fillet_segments",
        ] {
            if let Some(value) = node.remove(key) {
                self.insert_fixed(&mut operation, key, value)?;
            }
        }
        let operation = self.frame_record([
            ("kind", json!("in_frame")),
            ("frame", frame),
            ("operation", Json::Object(operation)),
        ])?;
        self.set_face_operation(node, operation)
    }

    fn set_face_operation(
        &mut self,
        node: &mut Map<String, Json>,
        operation: Json,
    ) -> Result<(), TextError> {
        node.remove("op");
        self.insert_fixed(node, "op", Json::from("face_feature"))?;
        self.insert_fixed(node, "selector", Json::from("all"))?;
        self.insert_fixed(node, "operation", operation)?;
        Ok(())
    }

    fn frame_decal(
        &mut self,
        node: &mut Map<String, Json>,
        span: TextSpan,
    ) -> Result<(), TextError> {
        if node.contains_key("frame") || node.contains_key("projection") {
            return Err(TextError::coded(
                "bzi.duplicate_field",
                span,
                "project_decal `on` supplies the frame and projection",
            ));
        }
        let frame = take(node, "on", span)?;
        let width = take(node, "width_m", span)?;
        let height = take(node, "height_m", span)?;
        let max_depth = node
            .remove("max_depth_m")
            .filter(|value| !value.is_null())
            .unwrap_or_else(|| json!(0.001));
        let mut at = match node.remove("at") {
            Some(Json::Array(at)) => at,
            None | Some(Json::Null) => {
                self.ledger.charge_buffer(2, size_of::<Json>())?;
                vec![json!(0), json!(0)]
            }
            _ => {
                return Err(TextError::invalid(
                    span,
                    "decal `at` requires a pair of lengths",
                ));
            }
        };
        push(&mut at, json!(0), self.ledger)?;
        self.ledger.charge_buffer(6, size_of::<Json>())?;
        let projection = self.frame_record([
            ("kind", json!("planar")),
            ("origin", Json::Array(at)),
            ("u_axis", json!([1, 0, 0])),
            ("v_axis", json!([0, 1, 0])),
            ("width_m", width),
            ("height_m", height),
            ("max_depth_m", max_depth),
            ("front_facing_only", Json::Bool(true)),
        ])?;
        self.insert_fixed(node, "frame", frame)?;
        self.insert_fixed(node, "projection", projection)?;
        if node.get("face_selector").is_none_or(Json::is_null) {
            self.insert_fixed(node, "face_selector", Json::from("all"))?;
        }
        Ok(())
    }

    fn frame_record<const N: usize>(
        &mut self,
        fields: [(&str, Json); N],
    ) -> Result<Json, ModelError> {
        let mut record = Map::new();
        for (key, value) in fields {
            self.insert_fixed(&mut record, key, value)?;
        }
        Ok(Json::Object(record))
    }
}

fn take(node: &mut Map<String, Json>, key: &str, span: TextSpan) -> Result<Json, TextError> {
    node.remove(key)
        .filter(|value| !value.is_null())
        .ok_or_else(|| {
            TextError::coded(
                "bzi.missing_field",
                span,
                format!("missing required field `{key}`"),
            )
        })
}
