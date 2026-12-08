use crate::PostProcessError;

use super::invalid;

const MAX_BITS: usize = 15;

pub(super) fn inflate(
    input: &[u8],
    len: usize,
    check: &impl Fn() -> Result<(), PostProcessError>,
) -> Result<Vec<u8>, PostProcessError> {
    let [cmf, flags, ..] = *input else {
        return Err(invalid("truncated zlib header"));
    };
    if cmf & 15 != 8
        || cmf >> 4 > 7
        || flags & 32 != 0
        || !u16::from_be_bytes([cmf, flags]).is_multiple_of(31)
        || input.len() < 6
    {
        return Err(invalid("invalid zlib header"));
    }
    let (body, checksum) = input[2..].split_at(input.len() - 6);
    let mut bits = Bits {
        body,
        next: 0,
        word: 0,
        available: 0,
    };
    let mut output = Vec::new();
    output.try_reserve_exact(len)?;
    let fixed = fixed_trees()?;
    loop {
        check()?;
        let final_block = bits.read(1)? != 0;
        match bits.read(2)? {
            0 => {
                bits.align();
                let count = bits.read(16)?;
                if count != usize::from(!(bits.read(16)? as u16)) || count > len - output.len() {
                    return Err(invalid("invalid stored deflate block length"));
                }
                for _ in 0..count {
                    output.push(bits.read(8)? as u8);
                }
            }
            kind @ (1 | 2) => {
                let dynamic;
                let (literals, distances) = if kind == 1 {
                    &fixed
                } else {
                    dynamic = dynamic_trees(&mut bits)?;
                    &dynamic
                };
                compressed_block(&mut bits, literals, distances, &mut output, len, check)?;
            }
            _ => return Err(invalid("reserved deflate block type")),
        }
        if final_block {
            break;
        }
    }
    bits.align();
    if output.len() != len || bits.next != body.len() || bits.available != 0 {
        return Err(invalid("deflate output size differs from the PNG layout"));
    }
    let (mut sum, mut weighted) = (1u32, 0u32);
    for chunk in output.chunks(4096) {
        check()?;
        for &byte in chunk {
            sum += u32::from(byte);
            weighted += sum;
        }
        sum %= 65_521;
        weighted %= 65_521;
    }
    if checksum != ((weighted << 16) | sum).to_be_bytes() {
        return Err(invalid("invalid zlib checksum"));
    }
    Ok(output)
}

fn compressed_block(
    bits: &mut Bits<'_>,
    literals: &Tree,
    distances: &Tree,
    output: &mut Vec<u8>,
    len: usize,
    check: &impl Fn() -> Result<(), PostProcessError>,
) -> Result<(), PostProcessError> {
    let mut until_check = output.len() + 4096;
    loop {
        if output.len() >= until_check {
            check()?;
            until_check = output.len() + 4096;
        }
        match literals.symbol(bits)? {
            byte @ 0..=255 if output.len() < len => output.push(byte as u8),
            256 => return Ok(()),
            run @ 257..=285 => {
                let index = run - 257;
                let count = match index {
                    0..=7 => 3 + index,
                    28 => 258,
                    _ => {
                        let shift = index / 4 - 1;
                        3 + ((4 + index % 4) << shift) + bits.read(shift)?
                    }
                };
                let distance = match distances.symbol(bits)? {
                    code @ 0..=3 => 1 + code,
                    code @ 4..=29 => {
                        let shift = code / 2 - 1;
                        1 + ((2 + code % 2) << shift) + bits.read(shift)?
                    }
                    _ => return Err(invalid("reserved deflate distance")),
                };
                if distance > output.len() || count > len - output.len() {
                    return Err(invalid("deflate reference exceeds the output bounds"));
                }
                for _ in 0..count {
                    output.push(output[output.len() - distance]);
                }
            }
            _ => return Err(invalid("invalid deflate literal or output overflow")),
        }
    }
}

fn fixed_trees() -> Result<(Tree, Tree), PostProcessError> {
    let mut lengths = [8; 288];
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    Ok((Tree::new(&lengths, true)?, Tree::new(&[5; 32], true)?))
}

fn dynamic_trees(bits: &mut Bits<'_>) -> Result<(Tree, Tree), PostProcessError> {
    let literals = 257 + bits.read(5)?;
    let distances = 1 + bits.read(5)?;
    let count = 4 + bits.read(4)?;
    if literals > 286 {
        return Err(invalid("invalid deflate literal count"));
    }
    let order = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let mut codes = [0; 19];
    for &code in &order[..count] {
        codes[code] = bits.read(3)? as u8;
    }
    let tree = Tree::new(&codes, true)?;
    let mut lengths = [0; 318];
    let mut at = 0;
    while at < literals + distances {
        let (length, repeat) = match tree.symbol(bits)? {
            length @ 0..=15 => (length as u8, 1),
            16 if at > 0 => (lengths[at - 1], 3 + bits.read(2)?),
            17 => (0, 3 + bits.read(3)?),
            18 => (0, 11 + bits.read(7)?),
            _ => return Err(invalid("invalid deflate code length repeat")),
        };
        if at + repeat > literals + distances {
            return Err(invalid("deflate code length repeat exceeds the table"));
        }
        lengths[at..at + repeat].fill(length);
        at += repeat;
    }
    if lengths[256] == 0 {
        return Err(invalid("deflate end-of-block code is missing"));
    }
    Ok((
        Tree::new(&lengths[..literals], false)?,
        Tree::new(&lengths[literals..at], false)?,
    ))
}

struct Tree {
    counts: [usize; MAX_BITS + 1],
    symbols: [u16; 288],
}

impl Tree {
    fn new(lengths: &[u8], require_complete: bool) -> Result<Self, PostProcessError> {
        let mut tree = Self {
            counts: [0; MAX_BITS + 1],
            symbols: [0; 288],
        };
        for &len in lengths {
            tree.counts[len as usize] += 1;
        }
        let mut remaining = 1usize;
        let mut offsets = [0; MAX_BITS + 1];
        for (len, &count) in tree.counts.iter().enumerate().skip(1) {
            remaining = (remaining * 2)
                .checked_sub(count)
                .ok_or_else(|| invalid("oversubscribed deflate tree"))?;
            if len < MAX_BITS {
                offsets[len + 1] = offsets[len] + count;
            }
        }
        if remaining != 0
            && (require_complete || tree.counts[1] != 1 && tree.counts[0] != lengths.len())
        {
            return Err(invalid("incomplete deflate tree"));
        }
        for (symbol, &length) in lengths.iter().enumerate() {
            if length != 0 {
                let offset = &mut offsets[length as usize];
                tree.symbols[*offset] = symbol as u16;
                *offset += 1;
            }
        }
        Ok(tree)
    }

    fn symbol(&self, bits: &mut Bits<'_>) -> Result<usize, PostProcessError> {
        let (mut code, mut first, mut index) = (0, 0, 0);
        for &count in &self.counts[1..] {
            code = code * 2 + bits.read(1)?;
            if (first..first + count).contains(&code) {
                return Ok(self.symbols[index + code - first] as usize);
            }
            index += count;
            first = (first + count) * 2;
        }
        Err(invalid("unknown deflate symbol"))
    }
}

struct Bits<'a> {
    body: &'a [u8],
    next: usize,
    word: u32,
    available: usize,
}

impl Bits<'_> {
    fn read(&mut self, count: usize) -> Result<usize, PostProcessError> {
        while self.available < count {
            let byte = *self
                .body
                .get(self.next)
                .ok_or_else(|| invalid("truncated deflate block"))?;
            self.word |= u32::from(byte) << self.available;
            self.available += 8;
            self.next += 1;
        }
        let value = self.word & ((1 << count) - 1);
        self.word >>= count;
        self.available -= count;
        Ok(value as usize)
    }

    fn align(&mut self) {
        self.word = 0;
        self.available = 0;
    }
}
