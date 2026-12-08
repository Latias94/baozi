use super::Record;
use crate::recipe::text::{TextError, TextSpan};

#[derive(Clone, Copy, Debug)]
pub(in crate::recipe::text) struct TextureFactor {
    pub(in crate::recipe::text) name: &'static str,
    pub(in crate::recipe::text) wire_key: &'static str,
    min: f64,
    max: f64,
}

impl TextureFactor {
    pub(in crate::recipe::text) fn thousandths(
        self,
        value: f64,
        span: TextSpan,
    ) -> Result<u32, TextError> {
        if !(self.min..=self.max).contains(&value) {
            return Err(TextError::coded(
                "bzi.field_out_of_range",
                span,
                format!(
                    "`{}` must be in {}..={}, found {value}",
                    self.name, self.min, self.max
                ),
            ));
        }
        Ok((value * 1000.0).round() as u32)
    }
}

pub(in crate::recipe::text) fn texture_factor(
    record: Record,
    variant: Option<&str>,
    key: &str,
) -> Option<TextureFactor> {
    let (name, wire_key, min, max) = match (record, variant, key) {
        (Record::Texture | Record::HeightSource, Some("perlin_fbm"), "persistence")
        | (Record::RoughnessNoise, None, "persistence") => {
            ("persistence", "persistence_bp", 0.1, 0.9)
        }
        (Record::Texture, Some("worley_cells"), "jitter")
        | (Record::HeightSource, Some("worley"), "jitter") => ("jitter", "jitter_bp", 0.0, 1.0),
        (Record::HeightSource, Some("diamond_knurl"), "depth") => ("depth", "depth_bp", 0.0, 1.0),
        _ => return None,
    };
    Some(TextureFactor {
        name,
        wire_key,
        min,
        max,
    })
}
