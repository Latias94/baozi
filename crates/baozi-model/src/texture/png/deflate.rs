use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

pub(super) const BLOCK_LEN: usize = u16::MAX as usize;
// A stored block can need two bytes for its header when it follows a fixed block.
pub(super) const BLOCK_OVERHEAD: usize = 6;
// A trial match can write up to 31 bits before crossing the stored size.
pub(super) const TRIAL_OVERHEAD: usize = 4;
const WINDOW: usize = 32 * 1024;
const END: u16 = u16::MAX;
const MAX_CHAIN: usize = 16;
const MAX_MATCH: usize = 258;

const LENGTH_BASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const DISTANCE_BASE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];

pub(super) struct Writer<'a> {
    output: &'a mut Vec<u8>,
    pending: u32,
    bits: usize,
}

impl<'a> Writer<'a> {
    pub(super) fn new(output: &'a mut Vec<u8>) -> Self {
        Self {
            output,
            pending: 0,
            bits: 0,
        }
    }

    fn write(&mut self, value: u16, bits: usize) {
        self.pending |= u32::from(value) << self.bits;
        self.bits += bits;
        while self.bits >= 8 {
            self.output.push(self.pending as u8);
            self.pending >>= 8;
            self.bits -= 8;
        }
    }

    pub(super) fn align(&mut self) {
        if self.bits != 0 {
            self.write(0, 8 - self.bits);
        }
    }

    fn huffman(&mut self, code: u16, bits: usize) {
        self.write(code.reverse_bits() >> (16 - bits), bits);
    }

    fn symbol(&mut self, symbol: u16) {
        let (code, bits) = match symbol {
            0..=143 => (0x30 + symbol, 8),
            144..=255 => (0x190 + symbol - 144, 9),
            256..=279 => (symbol - 256, 7),
            _ => (0xc0 + symbol - 280, 8),
        };
        self.huffman(code, bits);
    }

    fn match_code(&mut self, length: usize, distance: usize) {
        let len_code = LENGTH_BASE.partition_point(|&base| base <= length) - 1;
        let len_bits = match len_code {
            0..=7 | 28 => 0,
            _ => (len_code - 4) / 4,
        };
        self.symbol(257 + len_code as u16);
        self.write((length - LENGTH_BASE[len_code]) as u16, len_bits);

        let dist_code = DISTANCE_BASE.partition_point(|&base| base <= distance) - 1;
        let dist_bits = (dist_code / 2).saturating_sub(1);
        self.huffman(dist_code as u16, 5);
        self.write((distance - DISTANCE_BASE[dist_code]) as u16, dist_bits);
    }

    fn stored(&mut self, block: &[u8], last: bool) {
        self.write(u16::from(last), 3);
        self.align();
        let len = block.len() as u16;
        self.output.extend_from_slice(&len.to_le_bytes());
        self.output.extend_from_slice(&(!len).to_le_bytes());
        self.output.extend_from_slice(block);
    }
}

pub(super) struct Encoder {
    heads: Vec<u16>,
    links: Vec<u16>,
    hash_shift: u32,
}

impl Encoder {
    fn table_len(block_len: usize) -> usize {
        block_len.next_power_of_two().clamp(2, WINDOW)
    }

    pub(super) fn scratch_bytes(block_len: usize) -> usize {
        2 * Self::table_len(block_len) * size_of::<u16>()
    }

    pub(super) fn new(block_len: usize) -> Result<Self, ModelError> {
        let len = Self::table_len(block_len);
        let table = || -> Result<Vec<u16>, ModelError> {
            let mut table = Vec::new();
            table
                .try_reserve_exact(len)
                .map_err(|err| ModelError::new(ModelErrorKind::BudgetExceeded, err.to_string()))?;
            table.resize(len, END);
            Ok(table)
        };
        Ok(Self {
            heads: table()?,
            links: table()?,
            hash_shift: u32::BITS - len.ilog2(),
        })
    }

    fn hash(&self, triple: &[u8]) -> usize {
        let key = u32::from_le_bytes([triple[0], triple[1], triple[2], 0]);
        (key.wrapping_mul(0x1e35_a7bd) >> self.hash_shift) as usize
    }

    fn insert(&mut self, block: &[u8], position: usize) {
        let hash = self.hash(&block[position..]);
        let index = position & (self.links.len() - 1);
        self.links[index] = self.heads[hash];
        self.heads[hash] = position as u16;
    }

    fn longest_match(&self, block: &[u8], position: usize, work: &mut usize) -> (usize, usize) {
        let limit = MAX_MATCH.min(block.len() - position);
        let mut best = 2;
        let mut distance = 0;
        if limit < 3 {
            return (best, distance);
        }
        let input = &block[position..][..limit];
        let mut candidate = self.heads[self.hash(input)];
        for _ in 0..MAX_CHAIN {
            let from = usize::from(candidate);
            if candidate == END || position - from > WINDOW {
                break;
            }
            *work += 1;
            if block[from + best] == input[best] && block[from..from + 3] == input[..3] {
                let matching = input[3..]
                    .iter()
                    .zip(&block[from + 3..])
                    .take_while(|(a, b)| a == b)
                    .count()
                    + 3;
                *work += matching;
                if matching > best {
                    best = matching;
                    distance = position - from;
                    if best == limit {
                        break;
                    }
                }
            }
            candidate = self.links[from & (self.links.len() - 1)];
        }
        (best, distance)
    }

    pub(super) fn block(
        &mut self,
        block: &[u8],
        last: bool,
        writer: &mut Writer<'_>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        self.heads.fill(END);
        let (start, pending, bits) = (writer.output.len(), writer.pending, writer.bits);
        let stored_end = start + (bits + 3).div_ceil(8) + 4 + block.len();
        writer.write(u16::from(last) | 2, 3);
        let (mut position, mut check_at, mut work) = (0, 0, 0);
        while position < block.len() && writer.output.len() < stored_end {
            if position >= check_at {
                control.check()?;
                ledger.charge_bake_work(work)?;
                work = 0;
                check_at = position + 1024;
            }
            let (length, distance) = self.longest_match(block, position, &mut work);
            let end = if distance == 0 {
                writer.symbol(u16::from(block[position]));
                position + 1
            } else {
                writer.match_code(length, distance);
                position + length
            };
            for at in position..end.min(block.len().saturating_sub(2)) {
                self.insert(block, at);
            }
            position = end;
        }
        ledger.charge_bake_work(work)?;
        if position == block.len() {
            writer.symbol(256);
            if writer.output.len() < stored_end {
                return Ok(());
            }
        }
        writer.output.truncate(start);
        writer.pending = pending;
        writer.bits = bits;
        writer.stored(block, last);
        Ok(())
    }
}
