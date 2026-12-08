use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{RenderMode, RenderShading};

// The wire can select a separate lighting style while typed RenderSpec callers
// continue to set one render mode, including their existing struct literals.
#[derive(Serialize, Deserialize)]
struct Style {
    #[serde(default, deserialize_with = "present_mode")]
    mode: Option<RenderMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shading: Option<RenderShading>,
}

fn present_mode<'de, D: Deserializer<'de>>(de: D) -> Result<Option<RenderMode>, D::Error> {
    RenderMode::deserialize(de).map(Some)
}

pub(super) fn serialize<S: Serializer>(
    mode: &RenderMode,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let (mode, shading) = match *mode {
        RenderMode::ShadedWith(shading) => (RenderMode::Shaded, Some(shading)),
        mode => (mode, None),
    };
    Style {
        mode: Some(mode),
        shading,
    }
    .serialize(serializer)
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(de: D) -> Result<RenderMode, D::Error> {
    let Style { mode, shading } = Style::deserialize(de)?;
    Ok(match (mode, shading) {
        (None | Some(RenderMode::Shaded), Some(shading)) => RenderMode::ShadedWith(shading),
        (mode, _) => mode.unwrap_or_default(),
    })
}
