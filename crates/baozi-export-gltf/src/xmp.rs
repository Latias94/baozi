use std::collections::HashMap;

use baozi_core::MetadataValue;
use baozi_export::{ExportContext, ExportError};
use serde_json::{Map, Value, json};

use super::{extension, metadata_value};

pub(super) const EXTENSION: &str = "KHR_xmp_json_ld";

#[derive(Default)]
pub(super) struct XmpRegistry {
    packets: Vec<Value>,
    indices: HashMap<String, usize>,
}

impl XmpRegistry {
    pub(super) fn attach(
        &mut self,
        ctx: &mut ExportContext<'_>,
        owner: &mut Map<String, Value>,
        value: &MetadataValue,
        location: &str,
    ) -> Result<(), ExportError> {
        let json_value = metadata_value(ctx, value)?;
        if !is_valid_packet(&json_value) {
            ctx.warn_loss(
                "gltf.xmp_packet",
                format!(
                    "{location} has an invalid {EXTENSION} packet (expected a JSON object with a string-valued @context map)"
                ),
            )?;
            return Ok(());
        }
        let key = serde_json::to_string(&json_value).map_err(|error| {
            super::invalid(format!("could not serialize {EXTENSION} packet: {error}"))
        })?;
        let index = if let Some(&existing) = self.indices.get(&key) {
            existing
        } else {
            let index = self.packets.len();
            self.packets.push(json_value);
            self.indices.insert(key, index);
            index
        };
        extension(owner, EXTENSION, json!({ "packet": index }));
        Ok(())
    }

    pub(super) fn take_packets(&mut self) -> Vec<Value> {
        self.indices.clear();
        std::mem::take(&mut self.packets)
    }
}

fn is_valid_packet(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    map.get("@context")
        .and_then(Value::as_object)
        .is_some_and(|context| {
            context
                .iter()
                .all(|(prefix, uri)| !prefix.is_empty() && uri.is_string())
        })
}
