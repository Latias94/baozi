use std::io::{self, Write};

use super::PlyEncoding;

#[derive(Clone, Copy)]
pub(super) enum Unsigned {
    U8,
    U16,
    U32,
}

impl Unsigned {
    pub(super) const WIDTHS: [Self; 3] = [Self::U8, Self::U16, Self::U32];

    pub(super) fn for_max(max: u32) -> Self {
        if u8::try_from(max).is_ok() {
            Self::U8
        } else if u16::try_from(max).is_ok() {
            Self::U16
        } else {
            Self::U32
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::U8 => "uchar",
            Self::U16 => "ushort",
            Self::U32 => "uint",
        }
    }

    pub(super) fn max(self) -> u32 {
        match self {
            Self::U8 => u32::from(u8::MAX),
            Self::U16 => u32::from(u16::MAX),
            Self::U32 => u32::MAX,
        }
    }

    pub(super) fn scalar(self, value: u32) -> Scalar {
        match self {
            Self::U8 => Scalar::U8(value as u8),
            Self::U16 => Scalar::U16(value as u16),
            Self::U32 => Scalar::U32(value),
        }
    }
}

pub(super) enum Scalar {
    U8(u8),
    U16(u16),
    U32(u32),
    I32(i32),
    F32(f32),
    F64(f64),
}

pub(super) struct Rows<'a> {
    writer: &'a mut dyn Write,
    encoding: PlyEncoding,
    first: bool,
}

impl<'a> Rows<'a> {
    pub(super) fn new(encoding: PlyEncoding, writer: &'a mut dyn Write) -> Self {
        Self {
            writer,
            encoding,
            first: true,
        }
    }

    pub(super) fn scalar(&mut self, scalar: Scalar) -> io::Result<()> {
        let ascii = self.encoding == PlyEncoding::Ascii;
        if ascii {
            if !self.first {
                self.writer.write_all(b" ")?;
            }
            self.first = false;
        }
        macro_rules! write_value {
            ($value:expr) => {
                if ascii {
                    write!(self.writer, "{}", $value)
                } else {
                    self.writer.write_all(&$value.to_le_bytes())
                }
            };
        }
        match scalar {
            Scalar::U8(value) => write_value!(value),
            Scalar::U16(value) => write_value!(value),
            Scalar::U32(value) => write_value!(value),
            Scalar::I32(value) => write_value!(value),
            Scalar::F32(value) => write_value!(value),
            Scalar::F64(value) => write_value!(value),
        }
    }

    pub(super) fn end(&mut self) -> io::Result<()> {
        if self.encoding == PlyEncoding::Ascii {
            self.writer.write_all(b"\n")?;
            self.first = true;
        }
        Ok(())
    }
}
