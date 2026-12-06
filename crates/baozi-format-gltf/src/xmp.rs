use baozi_core::MetadataValue;
use baozi_import::util::alloc::try_reserve;
use baozi_import::{Diagnostic, ImportContext, ImportError, ImportMode};
use serde::Deserialize;
use serde_json::Value;

use crate::budget::DECODED_BYTES;
use crate::integer;
use crate::resources::DecodeContext;
use crate::schema::{Document, Extensions, metadata_value};

pub(crate) const NAME: &str = "KHR_xmp_json_ld";

#[derive(Default)]
pub(crate) struct XmpPackets {
    packets: Vec<Option<PacketEntry>>,
}

struct PacketEntry {
    value: MetadataValue,
    bytes: u64,
}

#[derive(Deserialize)]
struct RawXmpRoot {
    packets: Option<Vec<Value>>,
    packet: Option<Value>,
}

#[derive(Deserialize)]
struct RawXmpRef {
    #[serde(default, deserialize_with = "integer::optional")]
    packet: Option<usize>,
    packets: Option<Value>,
}

impl XmpPackets {
    pub(crate) fn read(doc: &Document, ctx: &mut ImportContext<'_>) -> Result<Self, ImportError> {
        let mut store = Self::default();
        if let Some(raw) = doc.extensions.as_ref().and_then(|exts| exts.get(NAME)) {
            let root: RawXmpRoot = match serde_json::from_str(raw.get()) {
                Ok(root) => root,
                Err(error) => {
                    report(ctx, format!("{NAME}: invalid root payload ({error})"))?;
                    return Ok(store);
                }
            };
            if root.packet.is_some() {
                report(
                    ctx,
                    format!("{NAME}: root extension must declare packets, not packet"),
                )?;
            }
            let Some(raw_packets) = root.packets else {
                report(ctx, format!("{NAME}: root extension is missing packets"))?;
                return Ok(store);
            };
            if raw_packets.is_empty() {
                report(
                    ctx,
                    format!("{NAME}: root packets array must contain at least one packet"),
                )?;
            }
            try_reserve(&mut store.packets, raw_packets.len(), "glTF XMP packets")?;
            for (index, packet) in raw_packets.into_iter().enumerate() {
                ctx.check_cancelled()?;
                let Some(entry) = parse_packet(index, packet, ctx)? else {
                    store.packets.push(None);
                    continue;
                };
                store.packets.push(Some(entry));
            }
        }
        if ctx.mode() == ImportMode::Strict {
            store.validate_document(doc, ctx)?;
        }
        Ok(store)
    }

    pub(crate) fn resolve(
        &self,
        extensions: Option<&Extensions>,
        ctx: &mut impl DecodeContext,
    ) -> Result<Option<MetadataValue>, ImportError> {
        self.resolve_at(extensions, format_args!(""), ctx)
    }

    pub(crate) fn resolve_at(
        &self,
        extensions: Option<&Extensions>,
        host: std::fmt::Arguments<'_>,
        ctx: &mut impl DecodeContext,
    ) -> Result<Option<MetadataValue>, ImportError> {
        let Some(raw) = extensions.and_then(|exts| exts.get(NAME)) else {
            return Ok(None);
        };
        let Some(index) = parse_reference(raw.get(), host, ctx)? else {
            return Ok(None);
        };
        let Some(slot) = self.packets.get(index) else {
            report(
                ctx,
                format!(
                    "{NAME}{host}: packet index {index} is out of range (have {})",
                    self.packets.len()
                ),
            )?;
            return Ok(None);
        };
        let Some(entry) = slot else {
            return Ok(None);
        };
        let charge = ctx.reserve_decoded(entry.bytes)?;
        let value = entry.value.clone();
        charge.commit();
        Ok(Some(value))
    }

    fn validate_document(
        &self,
        doc: &Document,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        self.validate_host(doc.asset.extensions.as_ref(), "asset", ctx)?;
        for (i, scene) in doc.scenes.iter().enumerate() {
            ctx.check_cancelled()?;
            self.validate_host(scene.extensions.as_ref(), &format!("scenes[{i}]"), ctx)?;
        }
        for (i, node) in doc.nodes.iter().enumerate() {
            ctx.check_cancelled()?;
            self.validate_host(node.extensions.as_ref(), &format!("nodes[{i}]"), ctx)?;
        }
        for (i, mesh) in doc.meshes.iter().enumerate() {
            ctx.check_cancelled()?;
            self.validate_host(mesh.extensions.as_ref(), &format!("meshes[{i}]"), ctx)?;
        }
        for (i, material) in doc.materials.iter().enumerate() {
            ctx.check_cancelled()?;
            self.validate_host(
                material.extensions.as_ref(),
                &format!("materials[{i}]"),
                ctx,
            )?;
        }
        for (i, image) in doc.images.iter().enumerate() {
            ctx.check_cancelled()?;
            self.validate_host(image.extensions.as_ref(), &format!("images[{i}]"), ctx)?;
        }
        for (i, animation) in doc.animations.iter().enumerate() {
            ctx.check_cancelled()?;
            self.validate_host(
                animation.extensions.as_ref(),
                &format!("animations[{i}]"),
                ctx,
            )?;
        }
        Ok(())
    }

    fn validate_host(
        &self,
        extensions: Option<&Extensions>,
        location: &str,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let Some(raw) = extensions.and_then(|exts| exts.get(NAME)) else {
            return Ok(());
        };
        let Some(index) = parse_reference(raw.get(), format_args!(""), ctx)? else {
            return Ok(());
        };
        if index >= self.packets.len() {
            return Err(ImportError::invalid_data(format!(
                "{NAME}: {location} packet index {index} is out of range (have {})",
                self.packets.len()
            )));
        }
        Ok(())
    }
}

fn parse_packet(
    index: usize,
    packet: Value,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<PacketEntry>, ImportError> {
    let Some(map) = packet.as_object() else {
        report(
            ctx,
            format!("{NAME}: packets[{index}] must be a JSON object"),
        )?;
        return Ok(None);
    };
    let context = map.get("@context");
    let valid_context = context.and_then(Value::as_object).is_some_and(|entries| {
        entries
            .iter()
            .all(|(prefix, uri)| !prefix.is_empty() && uri.is_string())
    });
    if !valid_context {
        report(
            ctx,
            format!(
                "{NAME}: packets[{index}].@context must be an object mapping prefixes to URI strings"
            ),
        )?;
    }
    let bytes = estimate_json_bytes(&packet);
    let charge = ctx.reserve_bytes(DECODED_BYTES, bytes)?;
    let value = metadata_value(packet);
    charge.commit();
    Ok(Some(PacketEntry { value, bytes }))
}

fn parse_reference(
    raw: &str,
    host: std::fmt::Arguments<'_>,
    ctx: &mut impl DecodeContext,
) -> Result<Option<usize>, ImportError> {
    let parsed: RawXmpRef = match serde_json::from_str(raw) {
        Ok(parsed) => parsed,
        Err(error) => {
            report(
                ctx,
                format!("{NAME}{host}: invalid host reference ({error})"),
            )?;
            return Ok(None);
        }
    };
    if parsed.packets.is_some() {
        report(
            ctx,
            format!("{NAME}{host}: host reference must declare packet, not packets"),
        )?;
        return Ok(None);
    }
    let Some(index) = parsed.packet else {
        report(
            ctx,
            format!("{NAME}{host}: host reference is missing packet index"),
        )?;
        return Ok(None);
    };
    Ok(Some(index))
}

fn estimate_json_bytes(value: &Value) -> u64 {
    let mut total = size_of::<MetadataValue>() as u64;
    let mut stack = vec![value];
    while let Some(current) = stack.pop() {
        match current {
            Value::String(text) => total = total.saturating_add(text.len() as u64),
            Value::Array(items) => {
                total = total.saturating_add(
                    (items.len() as u64).saturating_mul(size_of::<MetadataValue>() as u64),
                );
                stack.extend(items);
            }
            Value::Object(entries) => {
                for (key, item) in entries {
                    total = total.saturating_add((key.len() as u64).saturating_add(size_of::<(
                        String,
                        MetadataValue,
                    )>(
                    )
                        as u64));
                    stack.push(item);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
    total
}

fn report(ctx: &mut impl DecodeContext, message: String) -> Result<(), ImportError> {
    if ctx.mode() == ImportMode::Strict {
        Err(ImportError::invalid_data(message))
    } else {
        ctx.warn(Diagnostic::warning("gltf-xmp", message));
        Ok(())
    }
}
