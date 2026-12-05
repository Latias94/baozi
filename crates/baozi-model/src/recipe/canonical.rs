use serde::Serialize;
use serde_json::ser::{CompactFormatter, Formatter};
use serde_json::value::RawValue;
use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};
use std::io::{self, Write};

use super::{InstanceNode, NodeDef, Recipe, SCHEMA_VERSION, TrackValues, TransformDef};
use crate::budget::ModelLedger;
use crate::error::{ModelError, ModelErrorKind};
use crate::ops::DeformKind;
use crate::profile::Profile2D;
use crate::selector::{EdgeSelector, FaceSelector};

pub(super) fn parse_raw(
    bytes: &[u8],
    ledger: &mut ModelLedger,
    max_params: usize,
) -> Result<Value, ModelError> {
    ledger.charge_recipe_bytes(bytes.len())?;
    ledger.charge_memory(bytes.len())?;
    let mut parser = JsonParser {
        remaining: bytes,
        ledger,
        max_params,
    };
    let value = parser.value(0, false)?;
    parser.space();
    if !parser.remaining.is_empty() {
        return Err(parser.invalid());
    }
    Ok(value)
}

pub(super) fn finish(value: Value, ledger: &mut ModelLedger) -> Result<Recipe, ModelError> {
    if let Some(version) = value.get("schema_version").and_then(Value::as_u64) {
        check_version(version)?;
    }
    let recipe: Recipe = serde_json::from_value(value).map_err(invalid_json)?;
    charge_recipe_structure(&recipe, ledger)?;
    normalize(recipe)
}

pub(crate) fn charge_recipe_structure(
    recipe: &Recipe,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    ledger.charge_nodes(recipe.defs.len())?;
    charge_placements(&recipe.roots, 1, ledger)?;
    for node in recipe.defs.values() {
        if let NodeDef::Group { children } = node {
            charge_placements(children, 1, ledger)?;
        }
    }
    Ok(())
}

fn charge_placements(
    placements: &[InstanceNode],
    depth: usize,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    if placements.is_empty() {
        return Ok(());
    }
    ledger.check_depth(depth)?;
    ledger.charge_nodes(placements.len())?;
    for placement in placements {
        charge_placements(&placement.children, depth + 1, ledger)?;
    }
    Ok(())
}

fn invalid_json(error: serde_json::Error) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, error.to_string())
}

fn check_version(version: u64) -> Result<(), ModelError> {
    if version == u64::from(SCHEMA_VERSION) {
        Ok(())
    } else {
        Err(ModelError::new(
            ModelErrorKind::UnsupportedSchemaVersion,
            format!("recipe schema version {version}; supported version is {SCHEMA_VERSION}"),
        ))
    }
}

// Scan the input once, preserving integer tokens and correctly rounded decimal values.
struct JsonParser<'a, 'b> {
    remaining: &'a [u8],
    ledger: &'b mut ModelLedger,
    max_params: usize,
}

impl JsonParser<'_, '_> {
    fn invalid(&self) -> ModelError {
        ModelError::new(ModelErrorKind::InvalidRecipe, "invalid recipe JSON syntax")
    }

    fn space(&mut self) {
        while self
            .remaining
            .first()
            .is_some_and(|b| matches!(b, b' ' | b'\n' | b'\r' | b'\t'))
        {
            self.remaining = &self.remaining[1..];
        }
    }

    fn take(&mut self, byte: u8) -> bool {
        self.space();
        if self.remaining.first() == Some(&byte) {
            self.remaining = &self.remaining[1..];
            true
        } else {
            false
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), ModelError> {
        if self.take(byte) {
            Ok(())
        } else {
            Err(self.invalid())
        }
    }

    fn string(&mut self) -> Result<String, ModelError> {
        self.space();
        if self.remaining.first() != Some(&b'"') {
            return Err(self.invalid());
        }
        let mut escaped = false;
        for (index, &byte) in self.remaining.iter().enumerate().skip(1) {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                let (token, rest) = self.remaining.split_at(index + 1);
                self.ledger.charge_memory(token.len())?;
                self.remaining = rest;
                return serde_json::from_slice(token).map_err(invalid_json);
            }
        }
        Err(self.invalid())
    }

    fn value(&mut self, depth: usize, params: bool) -> Result<Value, ModelError> {
        if depth >= 256 {
            return Err(ModelError::new(
                ModelErrorKind::BudgetExceeded,
                "recipe JSON nesting exceeds 256 levels",
            ));
        }
        self.ledger.charge_memory(size_of::<Value>())?;
        self.space();
        match self.remaining.first() {
            Some(b'{') => self.object(depth, params),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.string().map(Value::String),
            Some(b'-' | b'0'..=b'9') => {
                let end = self
                    .remaining
                    .iter()
                    .position(|byte| {
                        !matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                    })
                    .unwrap_or(self.remaining.len());
                let (token, rest) = self.remaining.split_at(end);
                self.remaining = rest;
                let token = std::str::from_utf8(token).map_err(|_| self.invalid())?;
                // Validate JSON number grammar before parsing the original decimal token.
                let _: &RawValue = serde_json::from_str(token).map_err(invalid_json)?;
                parse_number(token).map(Value::Number)
            }
            Some(b't') => self.literal(b"true", Value::Bool(true)),
            Some(b'f') => self.literal(b"false", Value::Bool(false)),
            Some(b'n') => self.literal(b"null", Value::Null),
            _ => Err(self.invalid()),
        }
    }

    fn literal(&mut self, token: &[u8], value: Value) -> Result<Value, ModelError> {
        self.remaining = self
            .remaining
            .strip_prefix(token)
            .ok_or_else(|| self.invalid())?;
        Ok(value)
    }

    fn object(&mut self, depth: usize, params: bool) -> Result<Value, ModelError> {
        self.expect(b'{')?;
        let mut object = Map::new();
        if !self.take(b'}') {
            loop {
                if params && object.len() >= self.max_params {
                    return Err(ModelError::new(
                        ModelErrorKind::BudgetExceeded,
                        "parameter declaration count exceeds limit",
                    ));
                }
                let key = self.string()?;
                if object.contains_key(&key) {
                    return Err(ModelError::new(
                        ModelErrorKind::DuplicateName,
                        format!("duplicate recipe key {key:?}"),
                    ));
                }
                self.expect(b':')?;
                self.ledger.charge_memory(size_of::<String>())?;
                let value = self.value(depth + 1, depth == 0 && key == "params")?;
                object.insert(key, value);
                if self.take(b'}') {
                    break;
                }
                self.expect(b',')?;
            }
        }
        Ok(Value::Object(object))
    }

    fn array(&mut self, depth: usize) -> Result<Value, ModelError> {
        self.expect(b'[')?;
        let mut array = Vec::new();
        if !self.take(b']') {
            loop {
                array.push(self.value(depth + 1, false)?);
                if self.take(b']') {
                    break;
                }
                self.expect(b',')?;
            }
        }
        Ok(Value::Array(array))
    }
}

fn parse_number(token: &str) -> Result<Number, ModelError> {
    if let Ok(value) = token.parse::<u64>() {
        return Ok(value.into());
    }
    if let Ok(value) = token.parse::<i64>() {
        return Ok(value.into());
    }
    // Parse decimal tokens directly so roundtrips do not depend on serde_json's float features.
    token
        .parse::<f64>()
        .ok()
        .and_then(|value| Number::from_f64(if value == 0.0 { 0.0 } else { value }))
        .ok_or_else(nonfinite)
}

pub(super) fn json(recipe: &Recipe) -> Result<String, ModelError> {
    let normalized = normalize(recipe.clone())?;
    let mut value = serde_json::to_value(normalized).map_err(invalid_json)?;
    value.sort_all_objects();
    serde_json::to_string(&value).map_err(invalid_json)
}

pub(super) fn json_bounded(
    recipe: &Recipe,
    ledger: &mut ModelLedger,
) -> Result<String, ModelError> {
    // Key ordering does not affect compact JSON length. Match the canonical
    // Value representation of floating-point numbers during a counting pass.
    let remaining = ledger
        .budget()
        .max_recipe_bytes
        .saturating_sub(ledger.usage().recipe_bytes)
        .min(
            ledger
                .budget()
                .max_memory_bytes
                .saturating_sub(ledger.usage().memory_bytes),
        );
    let mut preflight = CountingWriter { remaining };
    recipe
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut preflight,
            CanonicalNumbers,
        ))
        .map_err(bounded_json_error)?;
    let size = remaining - preflight.remaining;
    ledger.charge_recipe_bytes(size)?;
    ledger.charge_memory(size)?;
    json(recipe)
}

struct CanonicalNumbers;

impl Formatter for CanonicalNumbers {
    fn write_f32<W: ?Sized + Write>(&mut self, writer: &mut W, value: f32) -> io::Result<()> {
        self.write_f64(writer, f64::from(value))
    }

    fn write_f64<W: ?Sized + Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        CompactFormatter.write_f64(writer, if value == 0.0 { 0.0 } else { value })
    }
}

struct CountingWriter {
    remaining: usize,
}

impl Write for CountingWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.remaining = self
            .remaining
            .checked_sub(bytes.len())
            .ok_or_else(|| io::Error::other("canonical recipe exceeds byte budget"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn bounded_json_error(error: serde_json::Error) -> ModelError {
    if error.is_io() {
        ModelError::new(ModelErrorKind::BudgetExceeded, error.to_string())
    } else {
        invalid_json(error)
    }
}

fn nonfinite() -> ModelError {
    ModelError::new(
        ModelErrorKind::InvalidRecipe,
        "recipe floats must be finite",
    )
}

// Visit the typed numbers before serde_json can encode a non-finite Option as null.
fn normalize_numbers<'a, T: 'a + Copy + Into<f64> + From<f32>>(
    values: impl IntoIterator<Item = &'a mut T>,
) -> Result<(), ModelError> {
    for value in values {
        let n = (*value).into();
        if !n.is_finite() {
            return Err(nonfinite());
        }
        if n == 0.0 {
            *value = T::from(0.0);
        }
    }
    Ok(())
}

pub(super) fn normalize(mut recipe: Recipe) -> Result<Recipe, ModelError> {
    check_version(u64::from(recipe.schema_version))?;
    for (name, material) in &mut recipe.materials {
        material.validate().map_err(|error| error.at_node(name))?;
        normalize_numbers(
            material
                .base_color
                .iter_mut()
                .chain(&mut material.emissive)
                .chain([&mut material.metallic, &mut material.roughness]),
        )?;
    }
    for (name, node) in &mut recipe.defs {
        normalize_node(node).map_err(|error| error.at_node(name))?;
    }
    normalize_placements(&mut recipe.roots)?;
    for track in &mut recipe.animations {
        normalize_numbers(&mut track.timestamps)?;
        match &mut track.values {
            TrackValues::Translation(values) | TrackValues::Scale(values) => {
                normalize_numbers(values.iter_mut().flatten())?
            }
            TrackValues::Rotation(values) => normalize_numbers(values.iter_mut().flatten())?,
        }
    }
    Ok(recipe)
}

fn normalize_transform(transform: &mut TransformDef) -> Result<(), ModelError> {
    normalize_numbers(
        transform
            .translate
            .iter_mut()
            .chain(&mut transform.rotate_deg)
            .chain(&mut transform.scale),
    )
}

fn normalize_placements(placements: &mut [InstanceNode]) -> Result<(), ModelError> {
    for placement in placements {
        normalize_transform(&mut placement.transform)?;
        normalize_placements(&mut placement.children)?;
    }
    Ok(())
}

fn normalize_selector(selector: &mut FaceSelector) -> Result<(), ModelError> {
    match selector {
        FaceSelector::Facing { dir, angle_tol_deg } => {
            normalize_numbers(dir.iter_mut().chain([angle_tol_deg]))
        }
        FaceSelector::InBox { min, max } => normalize_numbers(min.iter_mut().chain(max)),
        FaceSelector::AreaGt(area) => normalize_numbers([area]),
        FaceSelector::And(selectors) | FaceSelector::Or(selectors) => {
            selectors.iter_mut().try_for_each(normalize_selector)
        }
        FaceSelector::Not(selector) => normalize_selector(selector),
        FaceSelector::All | FaceSelector::Tag(_) | FaceSelector::Material(_) => Ok(()),
    }
}

fn normalize_edge_selector(selector: &mut EdgeSelector) -> Result<(), ModelError> {
    match selector {
        EdgeSelector::DihedralAngleGt(angle) => normalize_numbers([angle]),
        EdgeSelector::And(selectors) | EdgeSelector::Or(selectors) => {
            selectors.iter_mut().try_for_each(normalize_edge_selector)
        }
        EdgeSelector::Not(inner) => normalize_edge_selector(inner),
        EdgeSelector::All
        | EdgeSelector::Convex
        | EdgeSelector::Concave
        | EdgeSelector::FaceTag { .. } => Ok(()),
    }
}

fn normalize_profile(profile: &mut Profile2D) -> Result<(), ModelError> {
    normalize_numbers(
        profile
            .outer
            .iter_mut()
            .chain(profile.holes.iter_mut().flatten())
            .flatten(),
    )
}

fn normalize_node(node: &mut NodeDef) -> Result<(), ModelError> {
    match node {
        NodeDef::Box { size } => normalize_numbers(size),
        NodeDef::ChamferedBox { size, chamfer } => {
            normalize_numbers(size.iter_mut().chain([chamfer]))
        }
        NodeDef::Cylinder {
            radius_bottom,
            radius_top,
            height,
            ..
        } => normalize_numbers([radius_bottom, radius_top, height]),
        NodeDef::Cone { radius, height, .. } => normalize_numbers([radius, height]),
        NodeDef::Sphere { radius, .. } => normalize_numbers([radius]),
        NodeDef::Capsule {
            radius,
            cylinder_height,
            ..
        } => normalize_numbers([radius, cylinder_height]),
        NodeDef::Torus {
            major_radius,
            minor_radius,
            ..
        } => normalize_numbers([major_radius, minor_radius]),
        NodeDef::Extrude {
            profile,
            height,
            top_chamfer,
            bottom_chamfer,
        } => {
            normalize_profile(profile)?;
            normalize_numbers(
                [height]
                    .into_iter()
                    .chain(top_chamfer)
                    .chain(bottom_chamfer),
            )
        }
        NodeDef::Sweep {
            profile,
            path,
            scale_end,
        } => {
            normalize_profile(profile)?;
            normalize_numbers(
                path.points
                    .iter_mut()
                    .chain(&mut path.up_hint)
                    .flatten()
                    .chain([&mut path.twist_deg])
                    .chain(scale_end),
            )
        }
        NodeDef::Loft { sections, .. } => sections.iter_mut().try_for_each(|section| {
            normalize_profile(&mut section.profile)?;
            normalize_transform(&mut section.transform)
        }),
        NodeDef::Shell {
            thickness,
            open_faces,
            ..
        } => {
            normalize_numbers([thickness])?;
            if let Some(selector) = open_faces {
                normalize_selector(selector)?;
            }
            Ok(())
        }
        NodeDef::Deform { deform, .. } => match deform {
            DeformKind::Bend { angle_deg, .. } | DeformKind::Twist { angle_deg, .. } => {
                normalize_numbers([angle_deg])
            }
            DeformKind::Taper {
                scale_start,
                scale_end,
                ..
            } => normalize_numbers(scale_start.iter_mut().chain(scale_end)),
        },
        NodeDef::BevelEdges {
            selector, width, ..
        } => {
            normalize_numbers([width])?;
            normalize_edge_selector(selector)
        }
        NodeDef::Revolve { points_rz, .. } => normalize_numbers(points_rz.iter_mut().flatten()),
        NodeDef::Transform { transform, .. } => normalize_transform(transform),
        NodeDef::PaintMaterial { selector, .. } | NodeDef::TagFaces { selector, .. } => {
            normalize_selector(selector)
        }
        NodeDef::ArrayLinear { step, .. } => normalize_numbers(step),
        NodeDef::ArrayRadial {
            axis, angle_deg, ..
        } => normalize_numbers(axis.iter_mut().chain([angle_deg])),
        NodeDef::DefineSockets { sockets, .. } => sockets.iter_mut().try_for_each(|socket| {
            normalize_numbers(
                socket
                    .origin
                    .iter_mut()
                    .chain(&mut socket.up)
                    .chain(&mut socket.forward),
            )
        }),
        NodeDef::Group { children } => normalize_placements(children),
        NodeDef::PlaceOnTop { gap, .. } => normalize_numbers([gap]),
        NodeDef::Mirror { .. }
        | NodeDef::Boolean { .. }
        | NodeDef::AttachSocket { .. }
        | NodeDef::ExternalPart { .. }
        | NodeDef::ExternalSolid { .. } => Ok(()),
    }
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    super::hex_digest(&Sha256::digest(bytes))
}

/// Hashes the canonical recipe identity, ordered dependency identities, kernel version, and options.
/// Each field is length-prefixed to keep distinct input tuples unambiguous.
pub fn compute_build_key(
    recipe_digest: &str,
    dep_digests: &std::collections::BTreeMap<String, String>,
    options_tag: &str,
) -> String {
    let mut digest = Sha256::new();
    let mut field = |value: &str| {
        digest.update((value.len() as u64).to_le_bytes());
        digest.update(value.as_bytes());
    };
    field("baozi-model build key v1");
    field(env!("CARGO_PKG_VERSION"));
    field(recipe_digest);
    field(options_tag);
    for (logical_ref, content_digest) in dep_digests {
        field(logical_ref);
        field(content_digest);
    }
    super::hex_digest(&digest.finalize())
}
