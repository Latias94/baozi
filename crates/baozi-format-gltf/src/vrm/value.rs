mod typed;

use std::{fmt, marker::PhantomData, mem::size_of, ops::RangeInclusive};

use baozi_core::{MetadataMap, MetadataValue};
use baozi_import::util::alloc::{try_reserve, try_reserve_exact};
use baozi_import::{ByteReservation, ImportContext, ImportError};
use serde::{
    Deserialize, Deserializer,
    de::{self, DeserializeSeed},
};

use crate::{
    budget::DECODED_BYTES,
    extensions::ImportExtensions,
    schema::{Extensions, JsonKey, JsonPath, supports_extension},
};

use self::typed::TypedDecode;

const RAW_ENTRIES: &str = "VRM named entries";

#[derive(Deserialize)]
#[serde(try_from = "f64")]
pub(crate) struct FiniteF32(pub(crate) f32);

impl TryFrom<f64> for FiniteF32 {
    type Error = &'static str;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        let value = value as f32;
        value
            .is_finite()
            .then_some(Self(value))
            .ok_or("expected a finite f32")
    }
}

pub(super) fn optional_finite_f32<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<f32>, D::Error> {
    Option::<FiniteF32>::deserialize(input).map(|value| value.map(|value| value.0))
}

pub(super) fn finite_array<'de, D: Deserializer<'de>, const N: usize>(
    input: D,
) -> Result<[f32; N], D::Error>
where
    [FiniteF32; N]: Deserialize<'de>,
{
    <[FiniteF32; N]>::deserialize(input).map(|values| values.map(|value| value.0))
}

pub(super) fn optional_finite_array<'de, D: Deserializer<'de>, const N: usize>(
    input: D,
) -> Result<Option<[f32; N]>, D::Error>
where
    [FiniteF32; N]: Deserialize<'de>,
{
    Option::<[FiniteF32; N]>::deserialize(input)
        .map(|values| values.map(|values| values.map(|value| value.0)))
}

pub(super) fn nonnegative_f32<'de, D: Deserializer<'de>>(input: D) -> Result<f32, D::Error> {
    ranged_f32(input, 0.0..=f64::MAX, "VRM value must be nonnegative")
}

pub(crate) fn optional_nonnegative_f32<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<f32>, D::Error> {
    struct NonNegF32(f32);
    impl<'de> Deserialize<'de> for NonNegF32 {
        fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
            nonnegative_f32(input).map(Self)
        }
    }
    Option::<NonNegF32>::deserialize(input).map(|value| value.map(|value| value.0))
}

pub(super) fn unit_f32<'de, D: Deserializer<'de>>(input: D) -> Result<f32, D::Error> {
    ranged_f32(input, 0.0..=1.0, "VRM value must be in [0, 1]")
}

pub(crate) fn optional_unit_f32<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<f32>, D::Error> {
    struct UnitF32(f32);
    impl<'de> Deserialize<'de> for UnitF32 {
        fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
            unit_f32(input).map(Self)
        }
    }
    Option::<UnitF32>::deserialize(input).map(|value| value.map(|value| value.0))
}

pub(super) fn optional_look_at_input_max_f32<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<f32>, D::Error> {
    struct LookAtMaxF32(f32);
    impl<'de> Deserialize<'de> for LookAtMaxF32 {
        fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
            ranged_f32(
                input,
                0.0..=180.0,
                "VRM lookAt inputMaxValue must be in [0, 180]",
            )
            .map(Self)
        }
    }
    Option::<LookAtMaxF32>::deserialize(input).map(|value| value.map(|value| value.0))
}

pub(crate) fn optional_f64_array<'de, const N: usize, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<[f64; N]>, D::Error>
where
    [f64; N]: Deserialize<'de>,
{
    let Some(values) = Option::<[f64; N]>::deserialize(input)? else {
        return Ok(None);
    };
    if !values.into_iter().all(|v| (v as f32).is_finite()) {
        return Err(de::Error::custom("expected finite f32 values"));
    }
    Ok(Some(values))
}

fn ranged_f32<'de, D: Deserializer<'de>>(
    input: D,
    range: RangeInclusive<f64>,
    message: &'static str,
) -> Result<f32, D::Error> {
    let value = f64::deserialize(input)?;
    let narrowed = FiniteF32::try_from(value).map_err(de::Error::custom)?;
    if !range.contains(&value) {
        return Err(de::Error::custom(message));
    }
    Ok(narrowed.0)
}

pub(super) fn object(value: MetadataValue) -> MetadataMap {
    match value {
        MetadataValue::Map(map) => map,
        _ => MetadataMap::new(),
    }
}

pub(super) fn take_object(metadata: &mut MetadataMap, field: &str) -> MetadataMap {
    metadata.remove(field).map(object).unwrap_or_default()
}

pub(super) fn take_array(
    metadata: &mut MetadataMap,
    field: &str,
) -> std::vec::IntoIter<MetadataValue> {
    match metadata.remove(field) {
        Some(MetadataValue::Array(values)) => values.into_iter(),
        _ => Vec::new().into_iter(),
    }
}

pub(super) fn remove_keys(metadata: &mut MetadataMap, fields: &[&str]) {
    for field in fields {
        metadata.remove(*field);
    }
}

pub(super) struct RawEntries<T>(Vec<RawEntry<T>>);

struct RawEntry<T> {
    name: String,
    value: T,
    position: usize,
}

impl<T> Default for RawEntries<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> RawEntries<T> {
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn into_rows(self) -> impl Iterator<Item = (String, T)> {
        self.0.into_iter().map(|entry| (entry.name, entry.value))
    }
}

/// Reads named bindings from an object whose glTF properties are retained separately.
pub(super) fn named_entries<'de, D, T>(input: D) -> Result<RawEntries<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    input.deserialize_newtype_struct(RAW_ENTRIES, NamedEntries::<T, true>(PhantomData))
}

pub(super) fn custom_entries<'de, D, T>(input: D) -> Result<RawEntries<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    input.deserialize_newtype_struct(RAW_ENTRIES, NamedEntries::<T, false>(PhantomData))
}

struct NamedEntries<T, const SKIP_GLTF_PROPERTIES: bool>(PhantomData<T>);

impl<'de, T: Deserialize<'de>, const SKIP_GLTF_PROPERTIES: bool> de::Visitor<'de>
    for NamedEntries<T, SKIP_GLTF_PROPERTIES>
{
    type Value = RawEntries<T>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a VRM object with named entries")
    }

    fn visit_newtype_struct<D: Deserializer<'de>>(self, input: D) -> Result<Self::Value, D::Error> {
        input.deserialize_map(self)
    }

    fn visit_map<M: de::MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut values = Vec::new();
        while let Some(JsonKey(key)) = map.next_key()? {
            if SKIP_GLTF_PROPERTIES && matches!(key.as_ref(), "extras" | "extensions") {
                map.next_value::<de::IgnoredAny>()?;
            } else {
                let value = map.next_value()?;
                try_reserve(&mut values, 1, "VRM named bindings").map_err(de::Error::custom)?;
                values.push(RawEntry {
                    name: key.into_owned(),
                    value,
                    position: values.len(),
                });
            }
        }
        // The former B-tree walked names in order and retained the last occurrence.
        values.sort_unstable_by(|left, right| {
            left.name
                .cmp(&right.name)
                .then_with(|| right.position.cmp(&left.position))
        });
        values.dedup_by(|later, earlier| later.name == earlier.name);
        Ok(RawEntries(values))
    }
}

pub(crate) fn read_payload<T: de::DeserializeOwned>(
    extensions: Option<&Extensions>,
    name: &str,
    registry: &ImportExtensions,
    ctx: &ImportContext<'_>,
) -> Result<Option<(T, MetadataValue, PayloadScratch)>, ImportError> {
    let Some(raw) = extensions.and_then(|extensions| extensions.get(name)) else {
        return Ok(None);
    };
    let json_error =
        |error: serde_json::Error| ImportError::invalid_data(format!("{name}: {error}"));
    // Both serde_json passes can buffer escaped strings and the stack used to skip raw
    // values. Only one parser is alive at a time, and neither buffer survives this call.
    let _parser_scratch = ctx.reserve_bytes(DECODED_BYTES, parser_bytes(raw.get(), ctx)?)?;
    let mut metadata = ctx.reserve_bytes(DECODED_BYTES, size_of::<MetadataValue>() as u64)?;
    let mut failure = None;
    let extensions_path = JsonPath::Field(&JsonPath::Root, "extensions");
    let value = Reader {
        metadata: &mut metadata,
        ctx,
        registry,
        path: (!registry.is_empty()).then_some(JsonPath::Field(&extensions_path, name)),
        failure: &mut failure,
    }
    .deserialize(&mut serde_json::Deserializer::from_str(raw.get()))
    .map_err(|error| failure.unwrap_or_else(|| json_error(error)))?
    .expect("the built-in payload remains after filtering its extension maps");
    let decode = TypedDecode::new(ctx.cancellation(), ctx.reserve_bytes(DECODED_BYTES, 0)?);
    let (typed, scratch) = decode.parse(raw.get(), json_error)?;
    Ok(Some((
        typed,
        value,
        PayloadScratch {
            typed: scratch,
            metadata: Some(metadata),
        },
    )))
}

/// Holds both input representations until the scene takes ownership of their retained fields.
pub(crate) struct PayloadScratch {
    typed: ByteReservation,
    metadata: Option<ByteReservation>,
}

impl PayloadScratch {
    pub(crate) fn retain(&mut self, arrays: &[(usize, usize)]) -> Result<(), ImportError> {
        if !self.typed.commit_bytes(allocation_bytes(arrays)?) {
            return Err(ImportError::invalid_data(
                "VRM retained bytes exceed the typed decode reservation",
            ));
        }
        Ok(())
    }

    pub(crate) fn retain_metadata(
        &mut self,
        metadata: &MetadataMap,
        ctx: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let bytes = metadata_map_bytes(metadata, ctx)?;
        if !self
            .metadata
            .as_mut()
            .is_some_and(|guard| guard.commit_bytes(bytes))
        {
            return Err(ImportError::invalid_data(
                "VRM retained metadata exceeds the metadata decode reservation",
            ));
        }
        Ok(())
    }

    pub(crate) fn retain_all_metadata(&mut self) {
        if let Some(metadata) = self.metadata.take() {
            metadata.commit();
        }
    }
}

fn metadata_map_bytes(metadata: &MetadataMap, ctx: &ImportContext<'_>) -> Result<u64, ImportError> {
    metadata.iter().try_fold(0u64, |total, (key, value)| {
        let counts = [
            (1, size_of::<(String, MetadataValue)>()),
            (key.capacity(), 1),
        ];
        let contents = metadata_contents_bytes(value, ctx)?;
        total
            .checked_add(allocation_bytes(&counts)?)
            .and_then(|total| total.checked_add(contents))
            .ok_or_else(allocation_overflow)
    })
}

fn metadata_contents_bytes(
    value: &MetadataValue,
    ctx: &ImportContext<'_>,
) -> Result<u64, ImportError> {
    ctx.check_cancelled()?;
    match value {
        MetadataValue::String(value) => Ok(value.capacity() as u64),
        MetadataValue::Array(values) => {
            let slots = allocation_bytes(&[(values.capacity(), size_of::<MetadataValue>())])?;
            values.iter().try_fold(slots, |total, value| {
                total
                    .checked_add(metadata_contents_bytes(value, ctx)?)
                    .ok_or_else(allocation_overflow)
            })
        }
        MetadataValue::Map(values) => metadata_map_bytes(values, ctx),
        _ => Ok(0),
    }
}

fn allocation_bytes(arrays: &[(usize, usize)]) -> Result<u64, ImportError> {
    arrays
        .iter()
        .try_fold(0u64, |total, &(count, size)| {
            (count as u64)
                .checked_mul(size as u64)
                .and_then(|bytes| total.checked_add(bytes))
        })
        .ok_or_else(allocation_overflow)
}

fn allocation_overflow() -> ImportError {
    ImportError::invalid_data("VRM payload byte count overflow")
}

fn grown_capacity(capacity: usize, size: usize) -> Result<usize, ImportError> {
    let minimum = match size {
        1 => 8,
        2..=1024 => 4,
        _ => 1,
    };
    capacity
        .checked_mul(2)
        .map(|next| next.max(minimum))
        .ok_or_else(allocation_overflow)
}

fn parser_bytes(raw: &str, ctx: &ImportContext<'_>) -> Result<u64, ImportError> {
    const CHECKPOINT_BYTES: usize = 16 * 1024;
    let mut maximum = 0;
    let mut depth = 0usize;
    let mut string_start = None;
    let mut escaped = false;
    let mut has_escape = false;
    for (index, chunk) in raw.as_bytes().chunks(CHECKPOINT_BYTES).enumerate() {
        ctx.check_cancelled()?;
        for (offset, &byte) in chunk.iter().enumerate() {
            let position = index * CHECKPOINT_BYTES + offset;
            if let Some(start) = string_start {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                    has_escape = true;
                } else if byte == b'"' {
                    if has_escape {
                        maximum = maximum.max(position - start - 1);
                    }
                    string_start = None;
                    has_escape = false;
                }
                continue;
            }
            match byte {
                b'"' => string_start = Some(position),
                b'[' | b'{' => {
                    depth += 1;
                    maximum = maximum.max(depth.saturating_sub(1));
                }
                b']' | b'}' => depth -= 1,
                _ => {}
            }
        }
    }
    // A scratch buffer's geometric growth can round up an extension by up to 2x.
    (maximum as u64)
        .checked_mul(2)
        .map(|bytes| if bytes == 0 { 0 } else { bytes.max(8) })
        .ok_or_else(allocation_overflow)
}

struct Reader<'a, 'ctx> {
    metadata: &'a mut ByteReservation,
    ctx: &'a ImportContext<'ctx>,
    registry: &'a ImportExtensions,
    // Extras and unrecognized extension payloads are opaque to extension filtering.
    path: Option<JsonPath<'a>>,
    failure: &'a mut Option<ImportError>,
}

impl<'ctx> Reader<'_, 'ctx> {
    fn child<'a>(&'a mut self, path: Option<JsonPath<'a>>) -> Reader<'a, 'ctx> {
        Reader {
            metadata: self.metadata,
            ctx: self.ctx,
            registry: self.registry,
            path,
            failure: self.failure,
        }
    }

    fn guard<T, E: de::Error>(&mut self, result: Result<T, ImportError>) -> Result<T, E> {
        result.map_err(|error| {
            let detail = E::custom(&error);
            *self.failure = Some(error);
            detail
        })
    }

    fn charge<E: de::Error>(&mut self, arrays: &[(usize, usize)]) -> Result<(), E> {
        let result = allocation_bytes(arrays)
            .and_then(|bytes| self.metadata.reserve_more(DECODED_BYTES, bytes));
        self.guard(result)
    }
}

impl<'de> DeserializeSeed<'de> for Reader<'_, '_> {
    type Value = Option<MetadataValue>;

    fn deserialize<D: de::Deserializer<'de>>(mut self, input: D) -> Result<Self::Value, D::Error> {
        self.guard(self.ctx.check_cancelled())?;
        input.deserialize_any(self)
    }
}

impl<'de> de::Visitor<'de> for Reader<'_, '_> {
    type Value = Option<MetadataValue>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Some(MetadataValue::Null))
    }
    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
        Ok(Some(MetadataValue::Bool(value)))
    }
    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        Ok(Some(MetadataValue::Int(value)))
    }
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
        Ok(Some(MetadataValue::Uint(value)))
    }
    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
        Ok(Some(MetadataValue::Float(value)))
    }
    fn visit_str<E: de::Error>(mut self, value: &str) -> Result<Self::Value, E> {
        self.charge(&[(value.len(), 1)])?;
        Ok(Some(MetadataValue::String(value.to_owned())))
    }
    fn visit_seq<S: de::SeqAccess<'de>>(mut self, mut seq: S) -> Result<Self::Value, S::Error> {
        let mut values = Vec::new();
        let path = self.path;
        for index in 0.. {
            let Some(value) = seq
                .next_element_seed(self.child(path.as_ref().map(|p| JsonPath::Index(p, index))))?
            else {
                break;
            };
            if values.len() == values.capacity() {
                let size = size_of::<MetadataValue>();
                let capacity = self.guard(grown_capacity(values.capacity(), size))?;
                let extra = capacity - values.len();
                self.charge(&[(extra, size)])?;
                self.guard(try_reserve_exact(&mut values, extra, "VRM metadata array"))?;
            }
            values.push(value.expect("only a filtered extension map can be absent"));
        }
        Ok(Some(MetadataValue::Array(values)))
    }
    fn visit_map<M: de::MapAccess<'de>>(mut self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut values = MetadataMap::new();
        let path = self.path;
        let is_extensions = path.is_some_and(|path| path.extensions_parent().is_some());
        let mut filtered = false;
        while let Some(JsonKey(key)) = map.next_key()? {
            if is_extensions && self.registry.contains(&key) {
                self.guard(self.ctx.check_cancelled())?;
                map.next_value::<de::IgnoredAny>()?;
                filtered = true;
                continue;
            }
            self.charge(&[(1, size_of::<(String, MetadataValue)>()), (key.len(), 1)])?;
            let child = path
                .as_ref()
                .map(|p| JsonPath::Field(p, &key))
                .filter(|p| !p.is_extras() && (!is_extensions || supports_extension(&key)));
            if let Some(value) = map.next_value_seed(self.child(child))? {
                values.insert(key.into_owned(), value);
            }
        }
        Ok((!filtered || !values.is_empty()).then_some(MetadataValue::Map(values)))
    }
}
