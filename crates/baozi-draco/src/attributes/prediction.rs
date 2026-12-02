use baozi_import::ImportError;

use crate::{bitstream::Stream, budget::Budget, invalid, rans};

use super::compat::BackendInput;

const MAX_OCTAHEDRAL_CORRECTION: u32 = (1 << 30) - 1;

pub(super) enum IntegerKind {
    Lanes(usize),
    OctahedralNormal,
}

#[derive(Clone, Copy)]
pub(super) enum NormalRange {
    Predicted(u32),
    Unpredicted(u32),
}

impl NormalRange {
    pub(super) fn validate(self, bits: u8) -> Result<(), ImportError> {
        let maximum = (1 << bits) - 1;
        match self {
            Self::Predicted(prediction_max) if prediction_max != maximum => Err(invalid(
                "octahedral prediction range does not match the normal precision",
            )),
            Self::Unpredicted(largest) if largest >= maximum => Err(outside_normal_range()),
            _ => Ok(()),
        }
    }
}

pub(super) struct IntegerPreflight {
    pub(super) scratch: u64,
    pub(super) needs_position: bool,
    pub(super) normal_range: Option<NormalRange>,
}

pub(super) fn integers(
    stream: &mut Stream<'_>,
    rows: usize,
    kind: IntegerKind,
    corners: usize,
    unrequested: bool,
    backend: &mut BackendInput<'_>,
    budget: &mut Budget,
) -> Result<IntegerPreflight, ImportError> {
    let (components, normal) = match kind {
        IntegerKind::Lanes(count) => (count, false),
        IntegerKind::OctahedralNormal => (2, true),
    };
    let method = stream.byte()?;
    let transform = match method {
        0xfe | 0xff => None,
        0 => Some(stream.byte()?),
        1 | 2 | 4 | 5 | 6 if corners > 0 => Some(stream.byte()?),
        _ => return Err(invalid("unsupported attribute prediction method")),
    };
    if !matches!(
        (method, transform, components),
        (_, None, _) | (0 | 1 | 2 | 4, Some(1), _) | (5, Some(1), 2) | (0 | 6, Some(2 | 3), 2)
    ) {
        return Err(invalid(
            "prediction transform does not match its method or width",
        ));
    }

    let values = rows
        .checked_mul(components)
        .ok_or_else(|| invalid("attribute value count overflow"))?;
    budget.work(values as u64 * 12)?;
    let octahedral = matches!(transform, Some(2 | 3));
    if normal && !octahedral && transform.is_some() {
        return Err(invalid(
            "invalid prediction transform for an octahedral normal",
        ));
    }
    let symbol_limit = if octahedral {
        Some(MAX_OCTAHEDRAL_CORRECTION)
    } else {
        normal.then_some((MAX_OCTAHEDRAL_CORRECTION - 1) * 2)
    };
    let symbols = match stream.byte()? {
        0 => {
            let width = usize::from(stream.byte()?);
            if width > 4 {
                return Err(invalid("invalid direct integer width"));
            }
            let raw = stream.take(
                values
                    .checked_mul(width)
                    .ok_or_else(|| invalid("direct integer size overflow"))?,
            )?;
            let mut range = rans::SymbolRange::default();
            if let Some(limit) = symbol_limit
                && width != 0
            {
                for row in raw.chunks_exact(width) {
                    let mut word = [0; 4];
                    word[..width].copy_from_slice(row);
                    range.observe(u32::from_le_bytes(word));
                }
                if range.largest > limit {
                    return Err(outside_normal_range());
                }
            }
            range
        }
        1 => rans::symbols(stream, rows, components, symbol_limit, unrequested, budget)?,
        _ => return Err(invalid("unknown attribute integer encoding")),
    };

    let mut side_bytes = 0;
    match method {
        // Multi-parallelogram and geometric normals each visit the whole fan
        // once for every decoded vertex. A corner belongs to only one fan.
        1 | 2 => budget.work(corners as u64 * (8 + 4 * components as u64))?,
        4 => {
            budget.work(corners as u64 * (12 + 6 * components as u64))?;
            for _ in 0..4 {
                let flags = stream.count()?;
                if flags > corners {
                    return Err(invalid("too many prediction crease flags"));
                }
                if flags > 0 {
                    rans::binary(stream)?;
                    budget.work(flags as u64)?;
                    side_bytes += flags as u64;
                }
            }
        }
        5 => {
            let count = stream.i32()?;
            if count < 0 || count as usize > rows {
                return Err(invalid("invalid texture prediction orientation count"));
            }
            rans::binary(stream)?;
            budget.work(rows as u64 * 32)?;
            side_bytes = count as u64;
        }
        _ => {}
    }

    let mut prediction_max = None;
    match transform {
        None => {}
        Some(1) => {
            let min = i64::from(stream.i32()?);
            let max = i64::from(stream.i32()?);
            if !(0..i64::from(i32::MAX)).contains(&(max - min)) {
                return Err(invalid("invalid wrap prediction range"));
            }
        }
        Some(_) => {
            let max = stream.i32()?;
            if !(3..=(1 << 30) - 1).contains(&max)
                || !((max + 1) as u32).is_power_of_two()
                || (transform == Some(3) && stream.i32()? != max / 2)
            {
                return Err(invalid("invalid octahedral prediction range"));
            }
            if symbols.largest > max as u32 {
                return Err(outside_normal_range());
            }
            prediction_max = Some(max as u32);
            if transform == Some(2) {
                backend.insert_center(*stream, max / 2, budget)?;
            }
        }
    }
    if method == 6 {
        rans::binary(stream)?;
        budget.work(corners as u64 * 24)?;
        side_bytes = rows as u64;
    }
    let normal_range = if !normal {
        None
    } else if let Some(max) = prediction_max {
        Some(NormalRange::Predicted(max))
    } else {
        if symbols.has_odd {
            return Err(outside_normal_range());
        }
        Some(NormalRange::Unpredicted(symbols.largest / 2))
    };
    Ok(IntegerPreflight {
        scratch: values as u64 * 12 + side_bytes,
        needs_position: matches!(method, 5 | 6),
        normal_range,
    })
}

fn outside_normal_range() -> ImportError {
    invalid("octahedral normal symbol outside the declared quantization range")
}
