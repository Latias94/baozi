use baozi_import::ImportError;
use draco_core::ans::{ANS_L_BASE, AnsDecoder};

use crate::{bitstream::Stream, budget::Budget, invalid};

// A tagged alphabet represents widths in 0..=32. Raw encoding in the
// reference encoder is limited to values of at most 18 bits.
const TAGS: usize = 33;
const TAG_PRECISION: u32 = 1 << 12;
const RAW_SYMBOLS: usize = 1 << 18;

#[derive(Default)]
pub(crate) struct SymbolRange {
    pub(crate) largest: u32,
    pub(crate) has_odd: bool,
}

impl SymbolRange {
    pub(crate) fn observe(&mut self, symbol: u32) {
        self.largest = self.largest.max(symbol);
        self.has_odd |= symbol & 1 != 0;
    }
}

/// Skip a binary rANS stream after validating its size and initial state.
/// Its consumers are bounded by the caller's corner or attribute row count.
pub(crate) fn binary(stream: &mut Stream<'_>) -> Result<(), ImportError> {
    if stream.byte()? == 0 {
        return Err(invalid("invalid binary rANS probability"));
    }
    let len = stream.count()?;
    if !AnsDecoder::new(stream.take(len)?).read_init(ANS_L_BASE, false) {
        return Err(invalid("invalid binary rANS state"));
    }
    Ok(())
}

/// Walk an entropy-coded section before the codec allocates its tables.
/// Raw blocks have a size prefix. Tagged blocks require reading the width of
/// each tuple to locate the end of the following packed values. `max_symbol`
/// also bounds corrections when their predictor needs a restricted integer
/// domain. In that case the observed range is returned for precision checks.
pub(crate) fn symbols(
    stream: &mut Stream<'_>,
    rows: usize,
    components: usize,
    max_symbol: Option<u32>,
    unrequested: bool,
    budget: &mut Budget,
) -> Result<SymbolRange, ImportError> {
    if rows == 0 {
        return Ok(SymbolRange::default());
    }
    match stream.byte()? {
        0 => tagged(stream, rows, components, max_symbol, unrequested, budget),
        1 => raw(stream, max_symbol, unrequested, budget),
        _ => Err(invalid("unknown rANS symbol scheme")),
    }
}

fn raw(
    stream: &mut Stream<'_>,
    max_symbol: Option<u32>,
    unrequested: bool,
    budget: &mut Budget,
) -> Result<SymbolRange, ImportError> {
    let bits = u32::from(stream.byte()?);
    if !(1..=18).contains(&bits) {
        return Err(invalid("invalid raw rANS symbol bit width"));
    }
    let precision = 1 << ((bits * 3 / 2).clamp(12, 20));
    let count = alphabet(stream, RAW_SYMBOLS)?;
    account(count, precision, unrequested, budget)?;
    let mut range = SymbolRange::default();
    let mut previous = 0;
    probabilities(stream, count, precision, |i, end| {
        if end > previous {
            range.observe(i as u32);
            previous = end;
        }
    })?;
    if max_symbol.is_some_and(|max| range.largest > max) {
        return Err(invalid("raw rANS symbol outside the prediction domain"));
    }
    let data = stream.block()?;
    if count > 1 && !AnsDecoder::new(data).read_init(precision * 4, true) {
        return Err(invalid("invalid raw rANS state"));
    }
    Ok(range)
}

fn tagged(
    stream: &mut Stream<'_>,
    rows: usize,
    components: usize,
    max_symbol: Option<u32>,
    unrequested: bool,
    budget: &mut Budget,
) -> Result<SymbolRange, ImportError> {
    let count = alphabet(stream, TAGS)?;
    account(count, TAG_PRECISION, unrequested, budget)?;
    budget.work(rows as u64 * 8)?;
    let mut ends = [0; TAGS];
    probabilities(stream, count, TAG_PRECISION, |i, end| ends[i] = end)?;
    let data = stream.block()?;
    // The only symbol of a singleton alphabet would be width zero.
    let mut decoder = AnsDecoder::new(data);
    if count <= 1 || !decoder.read_init(TAG_PRECISION * 4, true) {
        return Err(invalid("invalid tagged rANS state"));
    }
    let values = stream.remaining();
    let mut bits = 0u64;
    let mut range = SymbolRange::default();
    for _ in 0..rows {
        decoder.read_normalize();
        if decoder.state < decoder.l_base {
            return Err(invalid("truncated tagged rANS state"));
        }
        let slot = decoder.state % TAG_PRECISION;
        let width = ends[..count].partition_point(|&end| end <= slot);
        if !(1..count).contains(&width) {
            return Err(invalid("invalid tagged rANS width"));
        }
        let start = ends[width - 1];
        decoder.state = (decoder.state / TAG_PRECISION) * (ends[width] - start) + slot - start;
        if let Some(max) = max_symbol {
            for lane in 0..components {
                let symbol = packed_value(values, bits + (lane * width) as u64, width)?;
                if symbol > max {
                    return Err(invalid("tagged rANS symbol outside the prediction domain"));
                }
                range.observe(symbol);
            }
        }
        bits += (width * components) as u64;
    }
    let bytes =
        usize::try_from(bits.div_ceil(8)).map_err(|_| invalid("tagged value size overflow"))?;
    stream.take(bytes)?;
    Ok(range)
}

fn packed_value(bytes: &[u8], offset: u64, width: usize) -> Result<u32, ImportError> {
    let index = usize::try_from(offset / 8).map_err(|_| invalid("tagged value offset overflow"))?;
    let shift = (offset % 8) as usize;
    let count = (shift + width).div_ceil(8);
    let source = bytes
        .get(index..)
        .and_then(|tail| tail.get(..count))
        .ok_or_else(|| invalid("truncated tagged value"))?;
    let mut word = [0; 8];
    word[..count].copy_from_slice(source);
    Ok(((u64::from_le_bytes(word) >> shift) & ((1 << width) - 1)) as u32)
}
fn alphabet(stream: &mut Stream<'_>, max: usize) -> Result<usize, ImportError> {
    let count = stream.count()?;
    if count == 0 || count > max || count.div_ceil(64) > stream.remaining().len() {
        return Err(invalid("invalid rANS alphabet size"));
    }
    Ok(count)
}

fn account(
    count: usize,
    precision: u32,
    unrequested: bool,
    budget: &mut Budget,
) -> Result<(), ImportError> {
    // draco-core 2.5.1 uses an 8-byte probability entry, rounded up to a
    // power of two, plus slot / step lookups and an optional 4096 u64 bucket
    // array. Count both the old and the grown probability allocation.
    let bytes = count as u64 * 24 + u64::from(precision) * 8 + 4096 * 8;
    if unrequested {
        budget.unrequested(bytes)?;
    }
    budget.scratch(bytes)?;
    budget.work(count as u64 * 4 + u64::from(precision) * 3)
}

fn probabilities(
    stream: &mut Stream<'_>,
    count: usize,
    precision: u32,
    mut end_of_symbol: impl FnMut(usize, u32),
) -> Result<(), ImportError> {
    let mut total = 0;
    let mut i = 0;
    while i < count {
        let byte = stream.byte()?;
        let token = byte & 3;
        let mut probability = u32::from(byte >> 2);
        if token == 3 {
            let end = i + probability as usize + 1;
            if end > count {
                return Err(invalid("rANS zero run exceeds its alphabet"));
            }
            for index in i..end {
                end_of_symbol(index, total);
            }
            i = end;
        } else {
            for j in 0..u32::from(token) {
                probability |= u32::from(stream.byte()?) << (6 + j * 8);
            }
            total += probability;
            if total > precision {
                return Err(invalid("rANS probabilities exceed precision"));
            }
            end_of_symbol(i, total);
            i += 1;
        }
    }
    if total != precision {
        return Err(invalid("rANS probabilities do not fill the table"));
    }
    Ok(())
}
