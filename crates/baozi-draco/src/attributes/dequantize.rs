use baozi_import::ImportError;

use crate::{bitstream::Stream, invalid};

pub(super) fn quantization(stream: &mut Stream<'_>, components: usize) -> Result<(), ImportError> {
    for _ in 0..components {
        if !f32::from_bits(stream.i32()? as u32).is_finite() {
            return Err(invalid("non-finite quantization origin"));
        }
    }
    let range = f32::from_bits(stream.i32()? as u32);
    if !range.is_finite() || range < 0.0 || !(1..=30).contains(&stream.byte()?) {
        return Err(invalid("invalid attribute quantization range or precision"));
    }
    Ok(())
}

pub(super) fn octahedral(stream: &mut Stream<'_>) -> Result<u8, ImportError> {
    let bits = stream.byte()?;
    if !(2..=30).contains(&bits) {
        return Err(invalid("invalid octahedral normal precision"));
    }
    Ok(bits)
}
