use baozi_import::ImportError;

use crate::{bitstream::Stream, budget::Budget, invalid, rans};

use super::compat::BackendInput;

const MAX_OCTAHEDRAL_CORRECTION: u32 = (1 << 30) - 1;

pub(super) fn integers(
    stream: &mut Stream<'_>,
    rows: usize,
    components: usize,
    corners: usize,
    unrequested: bool,
    backend: &mut BackendInput<'_>,
    budget: &mut Budget,
) -> Result<(u64, bool), ImportError> {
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
    match stream.byte()? {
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
            if width == 4 && octahedral && raw.as_chunks::<4>().0.iter().any(|word| word[3] > 0x3f)
            {
                return Err(invalid(
                    "direct octahedral correction outside the prediction domain",
                ));
            }
        }
        1 => rans::symbols(
            stream,
            rows,
            components,
            octahedral.then_some(MAX_OCTAHEDRAL_CORRECTION),
            unrequested,
            budget,
        )?,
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
    Ok((values as u64 * 12 + side_bytes, matches!(method, 5 | 6)))
}
