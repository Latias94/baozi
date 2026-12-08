use std::{
    borrow::Cow,
    cmp::Reverse,
    collections::HashMap,
    hash::{BuildHasher, Hasher, RandomState},
};

use baozi_core::{ImageId, MaterialId, TextureAddressMode};

use super::{Appearance, Draw, checkpoint, reserved};
use crate::{PassContext, PostProcessError};

const MAX_SIDE: usize = 2048;
const EXTRUSION: usize = 2;
const PADDING: usize = EXTRUSION + 2;

pub(super) struct Tiles<'a> {
    pub(super) unique: Vec<Tile<'a>>,
    pub(super) by_image: HashMap<ImageId, usize>,
    pub(super) encoded: bool,
}

pub(super) struct Tile<'a> {
    image: ImageId,
    pub(super) size: [usize; 2],
    pixels: Cow<'a, [u8]>,
    padding: usize,
    pub(super) origin: [usize; 2],
}

impl<'a> Tiles<'a> {
    pub(super) fn collect(
        draws: &[Draw],
        appearances: &HashMap<MaterialId, Option<Appearance<'a>>>,
        context: &PassContext<'_>,
    ) -> Result<Option<Self>, PostProcessError> {
        let mut unique: Vec<Tile<'_>> = Vec::new();
        let mut by_image = HashMap::new();
        let mut by_content: HashMap<_, Vec<usize>> = HashMap::new();
        let hashing = RandomState::new();
        let (mut encoded, mut area) = (false, 0);
        for draw in draws {
            context.check_cancelled()?;
            let appearance = appearances[&draw.material]
                .as_ref()
                .expect("eligible appearance");
            let image = appearance.image;
            if by_image.contains_key(&image) {
                continue;
            }
            let size = appearance.pixels.size;
            if size.into_iter().any(|side| side > MAX_SIDE) {
                return Ok(None);
            }
            let Some(pixels) = appearance.pixels.decode(context)? else {
                return Ok(None);
            };
            encoded |= appearance.pixels.encoded;
            let mut hash = hashing.build_hasher();
            for block in pixels.chunks(64 * 1024) {
                context.check_cancelled()?;
                hash.write(block);
            }
            by_content.try_reserve(1)?;
            let candidates = by_content.entry((size, hash.finish())).or_default();
            let tile_index =
                if let Some(&index) = candidates.iter().find(|&&i| unique[i].pixels == pixels) {
                    index
                } else {
                    let tile = Tile {
                        image,
                        size,
                        padding: if transparent_edges(&pixels, size) {
                            0
                        } else {
                            PADDING
                        },
                        pixels,
                        origin: [0; 2],
                    };
                    let [width, height] = tile.padded_size();
                    area += width * height;
                    if width > MAX_SIDE || height > MAX_SIDE || area > MAX_SIDE * MAX_SIDE {
                        return Ok(None);
                    }
                    unique.try_reserve(1)?;
                    candidates.try_reserve(1)?;
                    let index = unique.len();
                    unique.push(tile);
                    candidates.push(index);
                    index
                };
            by_image.try_reserve(1)?;
            by_image.insert(image, tile_index);
        }
        Ok((by_image.len() > 1).then_some(Self {
            unique,
            by_image,
            encoded,
        }))
    }

    pub(super) fn layout(
        &mut self,
        context: &PassContext<'_>,
    ) -> Result<Option<[usize; 2]>, PostProcessError> {
        let mut sorted = reserved(self.unique.len())?;
        sorted.extend(self.unique.iter_mut());
        sorted.sort_unstable_by_key(|tile| {
            let [width, height] = tile.padded_size();
            (Reverse(height), Reverse(width), tile.image)
        });
        layout(&mut sorted, context)
    }
}

impl Tile<'_> {
    fn padded_size(&self) -> [usize; 2] {
        self.size.map(|side| side + self.padding * 2)
    }
}

fn transparent_edges(pixels: &[u8], [width, height]: [usize; 2]) -> bool {
    // A zero perimeter supplies the same bilinear taps as extrusion. At a shared
    // edge the neighbor supplies zero too, either from its own perimeter or its gutter.
    let stride = 4 * width;
    let zero = |edge: &[u8]| edge.iter().all(|&byte| byte == 0);
    zero(&pixels[..stride])
        && zero(&pixels[(height - 1) * stride..])
        && pixels
            .chunks_exact(stride)
            .all(|row| zero(&row[..4]) && zero(&row[stride - 4..]))
}

fn layout(
    tiles: &mut [&mut Tile<'_>],
    context: &PassContext<'_>,
) -> Result<Option<[usize; 2]>, PostProcessError> {
    let min_width = tiles
        .iter()
        .map(|tile| tile.padded_size()[0])
        .max()
        .unwrap();
    let mut width = min_width.next_power_of_two();
    let mut best = None;
    while width <= MAX_SIDE {
        if let Some(height) = shelves(tiles, width, context)? {
            let height = height.next_power_of_two();
            let score = (width * height, width.max(height), width);
            if best.is_none_or(|(previous, _)| score < previous) {
                best = Some((score, [width, height]));
            }
        }
        width *= 2;
    }
    let Some((_, size)) = best else {
        return Ok(None);
    };
    shelves(tiles, size[0], context)?;
    Ok(Some(size))
}

fn shelves(
    tiles: &mut [&mut Tile<'_>],
    width: usize,
    context: &PassContext<'_>,
) -> Result<Option<usize>, PostProcessError> {
    let (mut x, mut y, mut shelf_height) = (0, 0, 0);
    for (index, tile) in tiles.iter_mut().enumerate() {
        checkpoint(Some(context), index)?;
        let [w, h] = tile.padded_size();
        if x + w > width {
            x = 0;
            y += shelf_height;
            shelf_height = 0;
        }
        shelf_height = shelf_height.max(h);
        if y + shelf_height > MAX_SIDE {
            return Ok(None);
        }
        tile.origin = [x + tile.padding, y + tile.padding];
        x += w;
    }
    Ok(Some(y + shelf_height))
}

pub(super) fn blit(
    atlas: &mut [u8],
    stride: usize,
    tile: &Tile<'_>,
    [u, v]: [TextureAddressMode; 2],
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    let [width, height] = tile.size;
    let extrusion = tile.padding.min(EXTRUSION);
    let [left, top] = tile.origin;
    // Fill each tile's padding from the source sampler, including transparent texels.
    for y in (top - extrusion)..(top + height + extrusion) {
        context.check_cancelled()?;
        let src = address(y as isize - top as isize, height, v) * width * 4;
        let row = &tile.pixels[src..src + width * 4];
        let dst = (y * stride + left) * 4;
        atlas[dst..dst + row.len()].copy_from_slice(row);
        for offset in 0..extrusion {
            let a = address(-1 - offset as isize, width, u) * 4;
            let b = address((width + offset) as isize, width, u) * 4;
            let left = dst - (offset + 1) * 4;
            let right = dst + row.len() + offset * 4;
            atlas[left..left + 4].copy_from_slice(&row[a..a + 4]);
            atlas[right..right + 4].copy_from_slice(&row[b..b + 4]);
        }
    }
    Ok(())
}

fn address(index: isize, extent: usize, mode: TextureAddressMode) -> usize {
    let extent = extent as isize;
    match mode {
        TextureAddressMode::Repeat => index.rem_euclid(extent) as usize,
        TextureAddressMode::MirroredRepeat => {
            let folded = index.rem_euclid(2 * extent);
            folded.min(2 * extent - folded - 1) as usize
        }
        _ => index.clamp(0, extent - 1) as usize,
    }
}
