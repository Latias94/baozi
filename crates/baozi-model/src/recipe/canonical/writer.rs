use serde::Serialize;
use serde::ser::{self, SerializeSeq, SerializeStruct};
use std::io::{self, Write};

// Serde supplies the recipe's field names and shape. Derived structs may visit
// fields out of order, so replay just their shallow fields to stream one sorted
// field at a time. Skipped fields never visit their nested values. The recipe's
// dynamic maps are BTreeMaps and can be streamed in their existing key order.
pub(super) fn write_canonical<W: Write, T: Serialize + ?Sized>(
    output: &mut W,
    value: &T,
) -> serde_json::Result<()> {
    let mut writer = CanonicalWriter {
        output,
        key: None,
        next_key: None,
        end: b"",
        first: true,
        in_mimic: false,
    };
    value.serialize(&mut writer)?;
    while let Some(key) = writer.next_key.take() {
        writer.key = Some(key);
        value.serialize(&mut writer)?;
    }
    writer
        .output
        .write_all(writer.end)
        .map_err(serde_json::Error::io)
}

struct CanonicalWriter<'a, W> {
    output: &'a mut W,
    key: Option<&'static str>,
    next_key: Option<&'static str>,
    end: &'static [u8],
    first: bool,
    in_mimic: bool,
}

impl<W: Write> CanonicalWriter<'_, W> {
    fn raw(&mut self, text: &[u8]) -> serde_json::Result<()> {
        self.output.write_all(text).map_err(serde_json::Error::io)
    }

    fn separator(&mut self) -> serde_json::Result<()> {
        if !std::mem::replace(&mut self.first, false) {
            self.raw(b",")?;
        }
        Ok(())
    }

    fn member<T: Serialize + ?Sized>(&mut self, key: &T) -> serde_json::Result<()> {
        self.separator()?;
        serde_json::to_writer(&mut *self.output, key)?;
        self.raw(b":")
    }

    fn variant(&mut self, name: &str) -> serde_json::Result<()> {
        self.raw(b"{")?;
        serde_json::to_writer(&mut *self.output, name)?;
        self.raw(b":")
    }
}

macro_rules! serialize_scalars {
    ($($method:ident($ty:ty)),+ $(,)?) => {$(
        fn $method(self, value: $ty) -> serde_json::Result<()> {
            serde_json::to_writer(&mut *self.output, &value)
        }
    )+};
}

impl<W: Write> ser::Serializer for &mut CanonicalWriter<'_, W> {
    type Ok = ();
    type Error = serde_json::Error;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = ser::Impossible<(), Self::Error>;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    serialize_scalars!(
        serialize_bool(bool),
        serialize_i8(i8),
        serialize_i16(i16),
        serialize_i32(i32),
        serialize_i64(i64),
        serialize_i128(i128),
        serialize_u8(u8),
        serialize_u16(u16),
        serialize_u32(u32),
        serialize_u64(u64),
        serialize_u128(u128),
        serialize_char(char),
        serialize_str(&str),
        serialize_bytes(&[u8]),
    );

    fn serialize_f32(self, value: f32) -> serde_json::Result<()> {
        self.serialize_f64(f64::from(value))
    }

    fn serialize_f64(self, value: f64) -> serde_json::Result<()> {
        if !value.is_finite() {
            return Err(ser::Error::custom("recipe floats must be finite"));
        }
        serde_json::to_writer(&mut *self.output, &if value == 0.0 { 0.0 } else { value })
    }

    fn serialize_none(self) -> serde_json::Result<()> {
        self.serialize_unit()
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> serde_json::Result<()> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> serde_json::Result<()> {
        self.raw(b"null")
    }

    fn serialize_unit_struct(self, _: &'static str) -> serde_json::Result<()> {
        self.serialize_unit()
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        name: &'static str,
    ) -> serde_json::Result<()> {
        self.serialize_str(name)
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> serde_json::Result<()> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        name: &'static str,
        value: &T,
    ) -> serde_json::Result<()> {
        self.variant(name)?;
        write_canonical(self.output, value)?;
        self.raw(b"}")
    }

    fn serialize_seq(self, _: Option<usize>) -> serde_json::Result<Self> {
        self.raw(b"[")?;
        self.end = b"]";
        Ok(self)
    }

    fn serialize_tuple(self, len: usize) -> serde_json::Result<Self> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_struct(self, _: &'static str, len: usize) -> serde_json::Result<Self> {
        self.serialize_tuple(len)
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> serde_json::Result<Self::SerializeTupleVariant> {
        Err(ser::Error::custom(
            "tuple variants are outside the recipe schema",
        ))
    }

    fn serialize_map(self, _: Option<usize>) -> serde_json::Result<Self> {
        self.raw(b"{")?;
        self.end = b"}";
        Ok(self)
    }

    fn serialize_struct(self, name: &'static str, _: usize) -> serde_json::Result<Self> {
        self.in_mimic = name == "JointMimicDef";
        if self.key.is_none() {
            self.raw(b"{")?;
            self.end = b"}";
        }
        Ok(self)
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        name: &'static str,
        _: usize,
    ) -> serde_json::Result<Self> {
        if self.key.is_none() {
            self.variant(name)?;
            self.raw(b"{")?;
            self.end = b"}}";
        }
        Ok(self)
    }
}

impl<W: Write> SerializeSeq for &mut CanonicalWriter<'_, W> {
    type Ok = ();
    type Error = serde_json::Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> serde_json::Result<()> {
        self.separator()?;
        write_canonical(self.output, value)
    }

    fn end(self) -> serde_json::Result<()> {
        Ok(())
    }
}

macro_rules! forward_elements {
    ($($compound:ident => $method:ident),+ $(,)?) => {$(
        impl<W: Write> ser::$compound for &mut CanonicalWriter<'_, W> {
            type Ok = ();
            type Error = serde_json::Error;

            fn $method<T: Serialize + ?Sized>(&mut self, value: &T) -> serde_json::Result<()> {
                SerializeSeq::serialize_element(self, value)
            }

            fn end(self) -> serde_json::Result<()> {
                Ok(())
            }
        }
    )+};
}

forward_elements!(SerializeTuple => serialize_element, SerializeTupleStruct => serialize_field);

impl<W: Write> ser::SerializeMap for &mut CanonicalWriter<'_, W> {
    type Ok = ();
    type Error = serde_json::Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> serde_json::Result<()> {
        self.member(key)
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> serde_json::Result<()> {
        write_canonical(self.output, value)
    }

    fn end(self) -> serde_json::Result<()> {
        Ok(())
    }
}

impl<W: Write> SerializeStruct for &mut CanonicalWriter<'_, W> {
    type Ok = ();
    type Error = serde_json::Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> serde_json::Result<()> {
        let key = if self.in_mimic && matches!(key, "offset_deg" | "offset_m") {
            let mut probe = [0_u8; 8];
            let written = {
                let mut cursor = io::Cursor::new(&mut probe[..]);
                write_canonical(&mut cursor, value)
                    .ok()
                    .map(|()| cursor.position() as usize)
            };
            if written.is_some_and(|n| matches!(&probe[..n], b"0.0" | b"0")) {
                return Ok(());
            }
            "offset"
        } else {
            key
        };
        if self.key == Some(key) {
            self.member(key)?;
            write_canonical(self.output, value)?;
        } else if self.key.is_none_or(|current| current < key)
            && self.next_key.is_none_or(|next| key < next)
        {
            self.next_key = Some(key);
        }
        Ok(())
    }

    fn end(self) -> serde_json::Result<()> {
        Ok(())
    }
}

impl<W: Write> ser::SerializeStructVariant for &mut CanonicalWriter<'_, W> {
    type Ok = ();
    type Error = serde_json::Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> serde_json::Result<()> {
        SerializeStruct::serialize_field(self, key, value)
    }

    fn end(self) -> serde_json::Result<()> {
        Ok(())
    }
}

pub(super) struct CountingWriter {
    pub(super) remaining: usize,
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
