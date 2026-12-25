use std::{cell::RefCell, fmt, mem::size_of};

use baozi_import::{ByteReservation, CancellationToken, ImportError, ImportErrorKind};
use serde::{Deserializer, de};

use super::{RAW_ENTRIES, RawEntry, allocation_bytes, allocation_overflow, grown_capacity};
use crate::budget::DECODED_BYTES;

pub(super) struct TypedDecode<'a> {
    cancellation: &'a CancellationToken,
    scratch: RefCell<ByteReservation>,
    failure: RefCell<Option<ImportError>>,
}

impl<'a> TypedDecode<'a> {
    pub(super) fn new(cancellation: &'a CancellationToken, scratch: ByteReservation) -> Self {
        Self {
            cancellation,
            scratch: RefCell::new(scratch),
            failure: RefCell::new(None),
        }
    }

    pub(super) fn parse<T: de::DeserializeOwned>(
        self,
        raw: &str,
        json_error: impl FnOnce(serde_json::Error) -> ImportError,
    ) -> Result<(T, ByteReservation), ImportError> {
        let mut input = serde_json::Deserializer::from_str(raw);
        let decoded = T::deserialize(self.wrap(&mut input, DecodeKind::Inline)).and_then(|value| {
            input.end()?;
            self.check()?;
            Ok(value)
        });
        let typed = decoded.map_err(|error| {
            self.failure
                .into_inner()
                .unwrap_or_else(|| json_error(error))
        })?;
        Ok((typed, self.scratch.into_inner()))
    }

    fn wrap<T>(&self, inner: T, kind: DecodeKind) -> Checked<'_, 'a, T> {
        Checked {
            inner,
            decode: self,
            kind,
        }
    }

    fn guard<T, E: de::Error>(&self, result: Result<T, ImportError>) -> Result<T, E> {
        result.map_err(|error| {
            let detail = E::custom(&error);
            *self.failure.borrow_mut() = Some(error);
            detail
        })
    }

    fn check<E: de::Error>(&self) -> Result<(), E> {
        if self.cancellation.is_cancelled() {
            return self.guard(Err(ImportErrorKind::Cancelled.into()));
        }
        Ok(())
    }

    fn reserve<E: de::Error>(&self, bytes: u64) -> Result<(), E> {
        if bytes == 0 {
            return Ok(());
        }
        self.guard(self.scratch.borrow_mut().reserve_more(DECODED_BYTES, bytes))
    }

    fn reserve_vec_slot<E: de::Error>(
        &self,
        len: usize,
        capacity: &mut usize,
        size: usize,
    ) -> Result<(), E> {
        if len != *capacity || size == 0 {
            return Ok(());
        }
        // With no size hint, Vec starts at its minimum capacity and then doubles.
        let next = self.guard(grown_capacity(*capacity, size))?;
        self.reserve(self.guard(allocation_bytes(&[(next - *capacity, size)]))?)?;
        *capacity = next;
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DecodeKind {
    Inline,
    StructObject,
    Text,
    Sequence,
    Dictionary,
    NamedEntries,
    RawValue,
}

// Wrap serde's access to typed storage. Struct fields and fixed arrays are inline;
// dynamic containers reserve their storage before the visitor can insert an element.
struct Checked<'a, 'ctx, T> {
    inner: T,
    decode: &'a TypedDecode<'ctx>,
    kind: DecodeKind,
}

macro_rules! checked_deserialize {
    ($($method:ident($($arg:ident: $ty:ty),*) $(=> $kind:ident)?;)*) => {
        $(fn $method<V: de::Visitor<'de>>(self, $($arg: $ty,)* visitor: V) -> Result<V::Value, Self::Error> {
            self.decode.check()?;
            let visitor = checked_deserialize!(@visitor self, visitor $(, $kind)?);
            self.inner.$method($($arg,)* visitor)
        })*
    };
    (@visitor $self:ident, $visitor:ident) => { $visitor };
    (@visitor $self:ident, $visitor:ident, inherit) => { $self.decode.wrap($visitor, $self.kind) };
    (@visitor $self:ident, $visitor:ident, dictionary) => {
        $self.decode.wrap($visitor, if $self.kind == DecodeKind::NamedEntries {
            DecodeKind::NamedEntries
        } else {
            DecodeKind::Dictionary
        })
    };
    (@visitor $self:ident, $visitor:ident, $kind:ident) => {
        $self.decode.wrap($visitor, DecodeKind::$kind)
    };
}

impl<'de, D: Deserializer<'de>> Deserializer<'de> for Checked<'_, '_, D> {
    type Error = D::Error;

    checked_deserialize! {
        deserialize_any() => inherit;
        deserialize_bool();
        deserialize_i8();
        deserialize_i16();
        deserialize_i32();
        deserialize_i64();
        deserialize_i128();
        deserialize_u8();
        deserialize_u16();
        deserialize_u32();
        deserialize_u64();
        deserialize_u128();
        deserialize_f32();
        deserialize_f64();
        deserialize_char();
        deserialize_str() => inherit;
        deserialize_string() => Text;
        deserialize_bytes();
        deserialize_byte_buf();
        deserialize_option() => inherit;
        deserialize_unit();
        deserialize_unit_struct(name: &'static str);
        deserialize_seq() => Sequence;
        deserialize_tuple(len: usize) => Inline;
        deserialize_tuple_struct(name: &'static str, len: usize) => Inline;
        deserialize_map() => dictionary;
        deserialize_struct(name: &'static str, fields: &'static [&'static str]) => StructObject;
        deserialize_enum(name: &'static str, variants: &'static [&'static str]);
        deserialize_identifier() => inherit;
        deserialize_ignored_any();
    }

    fn deserialize_newtype_struct<V: de::Visitor<'de>>(
        self,
        name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.decode.check()?;
        // serde_json presents RawValue as a synthetic one-entry map. Keep its
        // original token, including exact number spellings used by glTF integers.
        let kind = if name == RAW_ENTRIES {
            DecodeKind::NamedEntries
        } else if self.kind == DecodeKind::Text {
            DecodeKind::Text
        } else {
            DecodeKind::RawValue
        };
        self.inner
            .deserialize_newtype_struct(name, self.decode.wrap(visitor, kind))
    }
}

impl<'de, T: de::DeserializeSeed<'de>> de::DeserializeSeed<'de> for Checked<'_, '_, T> {
    type Value = T::Value;

    fn deserialize<D: Deserializer<'de>>(self, input: D) -> Result<Self::Value, D::Error> {
        self.inner.deserialize(self.decode.wrap(input, self.kind))
    }
}

impl<'de, V: de::Visitor<'de>> de::Visitor<'de> for Checked<'_, '_, V> {
    type Value = V::Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.expecting(formatter)
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        self.check_text(value)?;
        self.inner.visit_str(value)
    }

    fn visit_borrowed_str<E: de::Error>(self, value: &'de str) -> Result<Self::Value, E> {
        self.check_text(value)?;
        self.inner.visit_borrowed_str(value)
    }

    fn visit_some<D: Deserializer<'de>>(self, input: D) -> Result<Self::Value, D::Error> {
        self.inner.visit_some(self.decode.wrap(input, self.kind))
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        self.inner.visit_none()
    }

    fn visit_newtype_struct<D: Deserializer<'de>>(self, input: D) -> Result<Self::Value, D::Error> {
        let kind = if self.kind == DecodeKind::RawValue {
            DecodeKind::Inline
        } else {
            self.kind
        };
        self.inner
            .visit_newtype_struct(self.decode.wrap(input, kind))
    }

    fn visit_seq<A: de::SeqAccess<'de>>(self, access: A) -> Result<Self::Value, A::Error> {
        if self.kind == DecodeKind::StructObject {
            return Err(de::Error::invalid_type(
                de::Unexpected::Seq,
                &"a JSON object",
            ));
        }
        self.inner.visit_seq(Sequence {
            inner: self.decode.wrap(access, self.kind),
            len: 0,
            capacity: 0,
        })
    }

    fn visit_map<A: de::MapAccess<'de>>(self, access: A) -> Result<Self::Value, A::Error> {
        self.inner.visit_map(Dictionary {
            inner: self.decode.wrap(access, self.kind),
            entries: 0,
            capacity: 0,
            hash_bytes: 0,
        })
    }
}

impl<T> Checked<'_, '_, T> {
    fn check_text<E: de::Error>(&self, value: &str) -> Result<(), E> {
        self.decode.check()?;
        if self.kind == DecodeKind::Text {
            self.decode.reserve(value.len() as u64)?;
        }
        Ok(())
    }
}

struct Sequence<'a, 'ctx, A> {
    inner: Checked<'a, 'ctx, A>,
    len: usize,
    capacity: usize,
}

impl<'de, A: de::SeqAccess<'de>> de::SeqAccess<'de> for Sequence<'_, '_, A> {
    type Error = A::Error;

    fn next_element_seed<T: de::DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Self::Error> {
        let decode = self.inner.decode;
        decode.check()?;
        let row = self
            .inner
            .inner
            .next_element_seed(decode.wrap(seed, DecodeKind::Inline))?;
        if self.inner.kind == DecodeKind::Sequence && row.is_some() {
            decode.reserve_vec_slot(self.len, &mut self.capacity, size_of::<T::Value>())?;
            self.len += 1;
        }
        Ok(row)
    }
}

struct Dictionary<'a, 'ctx, A> {
    inner: Checked<'a, 'ctx, A>,
    entries: usize,
    capacity: usize,
    hash_bytes: u64,
}

impl<'de, A: de::MapAccess<'de>> de::MapAccess<'de> for Dictionary<'_, '_, A> {
    type Error = A::Error;

    fn next_key_seed<K: de::DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Self::Error> {
        let decode = self.inner.decode;
        decode.check()?;
        let kind = if matches!(
            self.inner.kind,
            DecodeKind::Dictionary | DecodeKind::NamedEntries
        ) {
            DecodeKind::Text
        } else {
            DecodeKind::Inline
        };
        self.inner.inner.next_key_seed(decode.wrap(seed, kind))
    }

    fn next_value_seed<V: de::DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, Self::Error> {
        let decode = self.inner.decode;
        decode.check()?;
        let kind = if self.inner.kind == DecodeKind::RawValue {
            DecodeKind::Text
        } else {
            DecodeKind::Inline
        };
        let value = self.inner.inner.next_value_seed(decode.wrap(seed, kind))?;
        if size_of::<V::Value>() != 0 {
            match self.inner.kind {
                DecodeKind::NamedEntries => {
                    decode.reserve_vec_slot(
                        self.entries,
                        &mut self.capacity,
                        size_of::<RawEntry<V::Value>>(),
                    )?;
                    self.entries += 1;
                }
                DecodeKind::Dictionary => {
                    self.entries += 1;
                    let bytes = decode.guard(hash_table_bytes::<V::Value>(self.entries))?;
                    decode.reserve(bytes - self.hash_bytes)?;
                    self.hash_bytes = bytes;
                }
                _ => {}
            }
        }
        Ok(value)
    }
}

fn hash_table_bytes<V>(entries: usize) -> Result<u64, ImportError> {
    // MToon's texture extensions use a HashMap. Allow for empty buckets and
    // control bytes, including the previous table while growing.
    let word = size_of::<usize>();
    let row = size_of::<(String, V)>();
    let buckets = entries
        .checked_next_power_of_two()
        .and_then(|count| count.checked_mul(2))
        .ok_or_else(allocation_overflow)?
        .max(4);
    allocation_bytes(&[(buckets + buckets / 2, row + 1), (2, 16 + word)])
}

#[cfg(test)]
mod tests {
    use baozi_import::SharedByteBudget;
    use serde::Deserialize;

    use super::super::{PayloadScratch, RawEntries, custom_entries, named_entries};
    use super::*;

    #[derive(Deserialize)]
    struct OwnedPayload {
        names: Vec<String>,
        temporary: String,
    }

    #[test]
    fn typed_payload_keeps_only_transferred_bytes_charged() {
        const RAW: &str = r#"{"names":["first","s\u0065cond"],"temporary":"temporary"}"#;
        const METADATA_BYTES: u64 = 128;
        let cancellation = CancellationToken::new();
        let ledger = SharedByteBudget::new(4096);
        let metadata = ledger.reserve(DECODED_BYTES, METADATA_BYTES).unwrap();
        let scratch = ledger.reserve(DECODED_BYTES, 0).unwrap();
        let (raw, typed) = TypedDecode::new(&cancellation, scratch)
            .parse::<OwnedPayload>(RAW, |error| ImportError::invalid_data(error.to_string()))
            .unwrap();
        let mut scratch = PayloadScratch {
            typed,
            metadata: None,
        };
        assert_eq!(raw.names, ["first", "second"]);
        let names = [
            (raw.names.capacity(), size_of::<String>()),
            (raw.names.iter().map(String::capacity).sum(), 1),
        ];
        let retained_bytes = allocation_bytes(&names).unwrap();
        assert_eq!(
            ledger.used(),
            METADATA_BYTES + retained_bytes + raw.temporary.capacity() as u64
        );

        scratch.retain(&names).unwrap();
        drop(raw.temporary);
        drop(scratch);
        assert_eq!(ledger.used(), METADATA_BYTES + retained_bytes);
        drop(metadata);
        assert_eq!(ledger.used(), retained_bytes);
    }

    #[test]
    fn typed_named_entries_keep_the_last_value_in_name_order() {
        #[derive(Deserialize)]
        struct Entries {
            #[serde(deserialize_with = "named_entries")]
            named: RawEntries<u32>,
            #[serde(deserialize_with = "custom_entries")]
            custom: RawEntries<u32>,
        }

        let cancellation = CancellationToken::new();
        let ledger = SharedByteBudget::new(4096);
        let scratch = ledger.reserve(DECODED_BYTES, 0).unwrap();
        let (entries, scratch) = TypedDecode::new(&cancellation, scratch)
            .parse::<Entries>(
                r#"{
                "named": {"b": 1, "extras": {}, "a": 2, "\u0062": 3},
                "custom": {"extras": 1, "a": 2, "extensions": 3, "extras": 4}
            }"#,
                |error| ImportError::invalid_data(error.to_string()),
            )
            .unwrap();
        let entry_bytes =
            (entries.named.0.capacity() + entries.custom.0.capacity()) * size_of::<RawEntry<u32>>();
        assert!(ledger.used() >= entry_bytes as u64);
        let named: Vec<_> = entries.named.into_rows().collect();
        let custom: Vec<_> = entries.custom.into_rows().collect();
        drop(scratch);
        assert_eq!(named, [("a".to_owned(), 2), ("b".to_owned(), 3)]);
        assert_eq!(
            custom,
            [
                ("a".to_owned(), 2),
                ("extensions".to_owned(), 3),
                ("extras".to_owned(), 4)
            ]
        );
        assert_eq!(ledger.used(), 0);
    }

    #[test]
    fn typed_payload_checks_the_live_budget_and_rolls_back_on_failure() {
        let cancellation = CancellationToken::new();
        let ledger = SharedByteBudget::new(128);
        let _metadata = ledger.reserve(DECODED_BYTES, 120).unwrap();
        let scratch = ledger.reserve(DECODED_BYTES, 0).unwrap();
        let result = TypedDecode::new(&cancellation, scratch)
            .parse::<Vec<String>>(r#"["one","two"]"#, |error| {
                ImportError::invalid_data(error.to_string())
            });
        let error = result.err().unwrap();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: DECODED_BYTES,
                maximum: 128,
                ..
            }
        ));
        assert_eq!(ledger.used(), 120);
    }

    #[test]
    fn typed_payload_polls_cancellation_between_array_elements() {
        struct CancelAfterFirst<'a>(&'a CancellationToken);

        impl<'de> de::Visitor<'de> for CancelAfterFirst<'_> {
            type Value = ();

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a sequence of strings")
            }

            fn visit_seq<A: de::SeqAccess<'de>>(self, mut access: A) -> Result<(), A::Error> {
                assert_eq!(access.next_element::<String>()?.as_deref(), Some("one"));
                self.0.cancel();
                access.next_element::<String>()?;
                Ok(())
            }
        }

        let cancellation = CancellationToken::new();
        let ledger = SharedByteBudget::new(4096);
        let mut json = serde_json::Deserializer::from_str(r#"["one","two"]"#);
        let decode = TypedDecode::new(&cancellation, ledger.reserve(DECODED_BYTES, 0).unwrap());
        assert!(
            decode
                .wrap(&mut json, DecodeKind::Inline)
                .deserialize_seq(CancelAfterFirst(&cancellation))
                .is_err()
        );
        assert!(matches!(
            decode.failure.borrow().as_ref().map(ImportError::kind),
            Some(ImportErrorKind::Cancelled)
        ));
        drop(decode);
        assert_eq!(ledger.used(), 0);
    }
}
