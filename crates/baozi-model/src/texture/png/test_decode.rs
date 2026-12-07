//! Independent decoder for generated 8-bit RGB/RGBA PNGs, used only by integration tests.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Stored,
    Fixed,
}

pub struct DecodedPng {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub pixels: Vec<u8>,
    #[allow(dead_code)]
    pub blocks: Vec<BlockKind>,
    #[allow(dead_code)]
    pub filters: Vec<u8>,
}

impl DecodedPng {
    #[allow(dead_code)]
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        assert!(x < self.width && y < self.height);
        let start = (y * self.width + x) * self.channels;
        let mut pixel = [255; 4];
        pixel[..self.channels].copy_from_slice(&self.pixels[start..start + self.channels]);
        pixel
    }
}

pub fn decode_png(input: &[u8]) -> Option<DecodedPng> {
    let mut input = input.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let header = chunk(&mut input, b"IHDR")?;
    let width = u32::from_be_bytes(header.get(..4)?.try_into().ok()?) as usize;
    let height = u32::from_be_bytes(header.get(4..8)?.try_into().ok()?) as usize;
    let channels = match header.get(8..)? {
        [8, 2, 0, 0, 0] => 3,
        [8, 6, 0, 0, 0] => 4,
        _ => return None,
    };
    if width == 0 || height == 0 {
        return None;
    }
    let stride = width.checked_mul(channels)?.checked_add(1)?;
    let payload = chunk(&mut input, b"IDAT")?;
    if !chunk(&mut input, b"IEND")?.is_empty() || !input.is_empty() {
        return None;
    }
    let (stream, checksum) = payload.split_at_checked(payload.len().checked_sub(4)?)?;
    let [cmf, flags, body @ ..] = stream else {
        return None;
    };
    if cmf & 15 != 8
        || cmf >> 4 > 7
        || flags & 32 != 0
        || u16::from_be_bytes([*cmf, *flags]) % 31 != 0
    {
        return None;
    }

    let filtered_len = height.checked_mul(stride)?;
    let (filtered, blocks) = inflate(body, filtered_len)?;
    let (mut sum, mut weighted) = (1u64, filtered.len() as u64);
    for (index, byte) in filtered.iter().enumerate() {
        sum += u64::from(*byte);
        weighted += u64::from(*byte) * (filtered.len() - index) as u64;
    }
    let adler = (((weighted % 65_521) << 16) | (sum % 65_521)) as u32;
    if checksum != adler.to_be_bytes() {
        return None;
    }

    let mut pixels = Vec::with_capacity(filtered_len - height);
    let mut filters = Vec::with_capacity(height);
    for row in filtered.chunks_exact(stride) {
        let (&filter, row) = row.split_first()?;
        filters.push(filter);
        for (x, value) in row.iter().enumerate() {
            let at = pixels.len();
            let prediction = match filter {
                0 => 0,
                1 if x >= channels => pixels[at - channels],
                2 if at >= row.len() => pixels[at - row.len()],
                1 | 2 => 0,
                _ => return None,
            };
            pixels.push(value.wrapping_add(prediction));
        }
    }
    Some(DecodedPng {
        width,
        height,
        channels,
        pixels,
        blocks,
        filters,
    })
}

fn inflate(body: &[u8], limit: usize) -> Option<(Vec<u8>, Vec<BlockKind>)> {
    let mut reader = Bits { body, offset: 0 };
    let mut output = Vec::new();
    let mut blocks = Vec::new();
    loop {
        let last = reader.read(1)? != 0;
        let kind = match reader.read(2)? {
            0 => {
                reader.align();
                let len = reader.read(16)?;
                if len != usize::from(!(reader.read(16)? as u16)) || len > limit - output.len() {
                    return None;
                }
                output.extend_from_slice(reader.aligned_bytes(len)?);
                BlockKind::Stored
            }
            1 => {
                inflate_fixed(&mut reader, &mut output, limit)?;
                BlockKind::Fixed
            }
            _ => return None,
        };
        blocks.push(kind);
        if last {
            break;
        }
    }
    reader.align();
    (output.len() == limit && reader.offset / 8 == body.len()).then_some((output, blocks))
}

fn inflate_fixed(reader: &mut Bits<'_>, output: &mut Vec<u8>, limit: usize) -> Option<()> {
    loop {
        match reader.fixed_symbol()? {
            literal @ 0..=255 if output.len() < limit => output.push(literal as u8),
            256 => return Some(()),
            symbol @ 257..=285 => {
                let (base, extra) = match symbol - 257 {
                    index @ 0..=7 => (3 + index, 0),
                    28 => (258, 0),
                    index => {
                        let bits = index / 4 - 1;
                        (3 + ((4 + index % 4) << bits), bits)
                    }
                };
                let length = base + reader.read(extra)?;
                let code = reader.read_huffman(5)?;
                let (base, extra) = match code {
                    0..=3 => (1 + code, 0),
                    4..=29 => {
                        let bits = code / 2 - 1;
                        (1 + ((2 + code % 2) << bits), bits)
                    }
                    _ => return None,
                };
                let distance = base + reader.read(extra)?;
                if distance > output.len() || length > limit - output.len() {
                    return None;
                }
                for _ in 0..length {
                    output.push(output[output.len() - distance]);
                }
            }
            _ => return None,
        }
    }
}

struct Bits<'a> {
    body: &'a [u8],
    offset: usize,
}

impl<'a> Bits<'a> {
    fn read(&mut self, count: usize) -> Option<usize> {
        let mut value = 0;
        for shift in 0..count {
            let byte = self.body.get(self.offset / 8)?;
            value |= usize::from((byte >> (self.offset % 8)) & 1) << shift;
            self.offset += 1;
        }
        Some(value)
    }

    fn read_huffman(&mut self, count: usize) -> Option<usize> {
        Some(self.read(count)?.reverse_bits() >> (usize::BITS as usize - count))
    }

    fn fixed_symbol(&mut self) -> Option<usize> {
        let first = self.read_huffman(7)?;
        if first < 24 {
            return Some(256 + first);
        }
        let eight = (first << 1) | self.read(1)?;
        match eight {
            48..=191 => Some(eight - 48),
            192..=199 => Some(280 + eight - 192),
            _ => Some(144 + ((eight << 1) | self.read(1)?) - 400),
        }
    }

    fn align(&mut self) {
        self.offset = self.offset.next_multiple_of(8);
    }

    fn aligned_bytes(&mut self, length: usize) -> Option<&'a [u8]> {
        let start = self.offset / 8;
        let bytes = self.body.get(start..start.checked_add(length)?)?;
        self.offset += 8 * length;
        Some(bytes)
    }
}

fn chunk<'a>(input: &mut &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let (length, contents) = input.split_at_checked(4)?;
    let length = u32::from_be_bytes(length.try_into().ok()?) as usize;
    let (covered, trailer) = contents.split_at_checked(length.checked_add(4)?)?;
    let data = covered.strip_prefix(tag)?;
    let (expected, remainder) = trailer.split_at_checked(4)?;
    if expected != crc32(covered).to_be_bytes() {
        return None;
    }
    *input = remainder;
    Some(data)
}

#[allow(dead_code)]
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 0 {
                crc >> 1
            } else {
                (crc >> 1) ^ 0xedb8_8320
            };
        }
    }
    !crc
}
