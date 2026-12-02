//! Budgeted decoding and glTF accessor packing for Draco attributes.
//!
//! Prediction works on portable integer rows. Inverse transforms restore quantized
//! floats and octahedral normals, while integral attributes stay in the integer
//! domain. Admission accounts for decoded rows, temporary storage, and decoder work.

pub(crate) mod compat;
pub(crate) mod decode;
mod dequantize;
mod prediction;

use baozi_format_gltf::{DracoAccessorFormat, DracoAccessorShape, DracoComponentType};
use baozi_import::ImportError;
use draco_core::draco_types::DataType;

pub(crate) struct Layout {
    pub(crate) component_bytes: usize,
    pub(crate) column_bytes: usize,
    pub(crate) rows: usize,
    pub(crate) columns: usize,
}

impl Layout {
    pub(crate) fn new(format: DracoAccessorFormat) -> Result<Self, ImportError> {
        use DracoAccessorShape::*;
        use DracoComponentType::*;
        let (rows, columns) = match format.shape {
            Scalar => (1, 1),
            Vec2 => (2, 1),
            Vec3 => (3, 1),
            Vec4 => (4, 1),
            Mat2 => (2, 2),
            Mat3 => (3, 3),
            Mat4 => (4, 4),
            _ => {
                return Err(ImportError::invalid_data(
                    "unsupported Draco accessor shape",
                ));
            }
        };
        let component_bytes = match format.component_type {
            I8 | U8 => 1,
            I16 | U16 => 2,
            U32 | F32 => 4,
            _ => {
                return Err(ImportError::invalid_data(
                    "unsupported Draco component type",
                ));
            }
        };
        let column_bytes = rows * component_bytes;
        // glTF matrix columns start on four-byte boundaries, even for narrow components.
        let column_bytes = if columns > 1 {
            (column_bytes + 3) & !3
        } else {
            column_bytes
        };
        Ok(Self {
            component_bytes,
            column_bytes,
            rows,
            columns,
        })
    }

    pub(crate) fn stride(&self) -> usize {
        self.columns * self.column_bytes
    }

    pub(crate) fn components(&self) -> usize {
        self.rows * self.columns
    }
}

pub(crate) fn supports(data: DataType, format: DracoAccessorFormat) -> bool {
    match format.component_type {
        DracoComponentType::F32 => data == DataType::Float32,
        DracoComponentType::I8
        | DracoComponentType::U8
        | DracoComponentType::I16
        | DracoComponentType::U16
        | DracoComponentType::U32 => data.is_integral(),
        _ => false,
    }
}
