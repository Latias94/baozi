use baozi_core::{MetadataMap, MetadataValue};

use super::SpaceMap;
use crate::{PassContext, PostProcessError};

const KEY: &str = "baozi_mating_relations_v1";

impl SpaceMap {
    pub(super) fn convert_mating_relations(
        &self,
        metadata: &mut MetadataMap,
        ctx: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        self.convert_mating_array(metadata.get_mut(KEY), ctx)?;
        if let Some(MetadataValue::Map(extras)) = metadata.get_mut("extras") {
            self.convert_mating_array(extras.get_mut(KEY), ctx)?;
        }
        Ok(())
    }

    fn convert_mating_array(
        &self,
        value: Option<&mut MetadataValue>,
        ctx: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let Some(MetadataValue::Array(relations)) = value else {
            return Ok(());
        };
        for relation in relations {
            ctx.check_cancelled()?;
            let MetadataValue::Map(fields) = relation else {
                continue;
            };
            map_coordinates(fields.get_mut("plane_point_local"), |point| {
                self.point(point)
            })?;
            // The inverse transpose of the orthonormal basis is the basis itself,
            // including reflections. Direction vectors have no unit conversion.
            for axis in ["plane_normal_local", "u_axis_local", "v_axis_local"] {
                map_coordinates(fields.get_mut(axis), |axis| self.basis.direction64(axis))?;
            }
            if self.units != 1.0 {
                let scale_uv = |uv: [f64; 2]| uv.map(|coordinate| coordinate * self.units);
                for bound in ["footprint_min_uv", "footprint_max_uv"] {
                    map_coordinates(fields.get_mut(bound), scale_uv)?;
                }
                if let Some(MetadataValue::Array(polygons)) =
                    fields.get_mut("footprint_polygons_uv")
                {
                    for polygon in polygons {
                        ctx.check_cancelled()?;
                        if let MetadataValue::Array(vertices) = polygon {
                            for vertex in vertices {
                                ctx.check_cancelled()?;
                                map_coordinates(Some(vertex), scale_uv)?;
                            }
                        }
                    }
                }
            }
            // The gap and band are already expressed in world meters.
        }
        Ok(())
    }
}

fn map_coordinates<const N: usize>(
    value: Option<&mut MetadataValue>,
    map: impl FnOnce([f64; N]) -> [f64; N],
) -> Result<(), PostProcessError> {
    use MetadataValue::{Array, Float, Int, Uint, Vec2, Vec3};

    let Some(value) = value else {
        return Ok(());
    };
    let mut coordinates = [0.0; N];
    match value {
        Vec2(values) if N == 2 => coordinates
            .iter_mut()
            .zip(*values)
            .for_each(|(a, b)| *a = b.into()),
        Vec3(values) if N == 3 => coordinates
            .iter_mut()
            .zip(*values)
            .for_each(|(a, b)| *a = b.into()),
        Array(values) if values.len() == N => {
            for (out, value) in coordinates.iter_mut().zip(values) {
                *out = match value {
                    Float(number) => *number,
                    Int(number) => *number as f64,
                    Uint(number) => *number as f64,
                    _ => return Ok(()),
                };
            }
        }
        _ => return Ok(()),
    }
    if coordinates.iter().any(|number| !number.is_finite()) {
        return Ok(());
    }
    let converted = map(coordinates);
    if converted.iter().any(|number| !number.is_finite()) {
        return Err(PostProcessError::invalid(
            "mating metadata exceeds the finite range after space conversion",
        ));
    }
    *value = Array(converted.into_iter().map(Float).collect());
    Ok(())
}
