mod properties;
mod textures;

use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    hash::Hash,
    io::Write,
};

use baozi_core::{
    ColorChannel, ImageId, MaterialId, SamplerId, Scene, TexcoordChannel, TextureId,
    TextureTransform,
};

use baozi_export::{ExportContext, ExportError};

use super::{MAX_COUNT, Xml};

const BASE_GROUP: u32 = 1;
const COLOR_GROUP: u32 = 2;

#[derive(Clone, Copy)]
pub(super) struct Property {
    pub(super) group: u32,
    pub(super) indices: [u32; 3],
}

pub(super) enum Style<'a> {
    Plain,
    Base(Property),
    Colors(&'a ColorChannel),
    Texture(usize, &'a TexcoordChannel, TextureTransform),
}

#[derive(Default)]
pub(super) struct FaceLosses {
    color_precision: bool,
    color_alpha: bool,
    uv_precision: bool,
}

impl FaceLosses {
    pub(super) fn report(
        &self,
        label: &str,
        ctx: &mut ExportContext<'_>,
    ) -> Result<(), ExportError> {
        for (lost, code, reason) in [
            (
                self.color_alpha,
                "3mf.color_alpha",
                "3MF single-layer corner colors are opaque",
            ),
            (
                self.color_precision,
                "3mf.color_precision",
                "3MF corner colors were quantized to 8-bit sRGB",
            ),
            (
                self.uv_precision,
                "3mf.uv_precision",
                "3MF bottom-left V coordinates lost precision in f32",
            ),
        ] {
            if lost {
                ctx.warn_loss(code, format!("{label}: {reason}"))?;
            }
        }
        Ok(())
    }
}

struct Base<'a> {
    name: &'a str,
    rgba: [u8; 4],
}

struct TextureDef {
    image: usize,
    id: u32,
    group: u32,
    sampler: SamplerDef,
    uv: Table<[u32; 2]>,
}

struct SamplerDef {
    u: &'static str,
    v: &'static str,
    filter: &'static str,
}

pub(super) struct PackedImage<'a> {
    pub(super) target: String,
    pub(super) bytes: &'a [u8],
    mime: &'static str,
}

struct Table<K> {
    index: HashMap<K, u32>,
    values: Vec<K>,
}

impl<K: Copy + Eq + Hash> Table<K> {
    fn new() -> Self {
        Self {
            index: HashMap::new(),
            values: Vec::new(),
        }
    }

    fn get_or_insert(&mut self, key: K) -> Result<u32, ExportError> {
        Ok(match self.index.entry(key) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let index = table_index(self.values.len())?;
                self.values.push(key);
                *entry.insert(index)
            }
        })
    }
}

pub(super) struct Appearance<'a> {
    scene: &'a Scene,
    bases: Vec<Base<'a>>,
    base_indices: HashMap<MaterialId, u32>,
    colors: Table<[u8; 3]>,
    textures: Vec<TextureDef>,
    texture_indices: HashMap<TextureId, Option<usize>>,
    images: Vec<PackedImage<'a>>,
    image_indices: HashMap<ImageId, usize>,
    used_materials: HashSet<MaterialId>,
    used_samplers: HashSet<SamplerId>,
}

impl<'a> Appearance<'a> {
    pub(super) fn new(scene: &'a Scene) -> Self {
        Self {
            scene,
            bases: Vec::new(),
            base_indices: HashMap::new(),
            colors: Table::new(),
            textures: Vec::new(),
            texture_indices: HashMap::new(),
            images: Vec::new(),
            image_indices: HashMap::new(),
            used_materials: HashSet::new(),
            used_samplers: HashSet::new(),
        }
    }

    pub(super) fn finish(&self, ctx: &mut ExportContext<'_>) -> Result<(), ExportError> {
        for (represented, defined, resource) in [
            (
                self.used_materials.len(),
                self.scene.materials.len(),
                "materials",
            ),
            (
                self.texture_indices.len(),
                self.scene.textures.len(),
                "textures",
            ),
            (self.image_indices.len(), self.scene.images.len(), "images"),
            (
                self.used_samplers.len(),
                self.scene.samplers.len(),
                "samplers",
            ),
        ] {
            if represented < defined {
                ctx.warn_loss(
                    "3mf.unused_resources",
                    format!("3MF omitted unreferenced or unsupported {resource}"),
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn uses_extension(&self) -> bool {
        !self.colors.values.is_empty() || !self.textures.is_empty()
    }

    pub(super) fn images(&self) -> &[PackedImage<'a>] {
        &self.images
    }

    pub(super) fn write<W: Write>(
        &self,
        xml: &mut Xml<W>,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        if !self.bases.is_empty() {
            xml.start("basematerials", &[("id", &BASE_GROUP.to_string())])?;
            for base in &self.bases {
                ctx.check_cancelled()?;
                let [r, g, b, a] = base.rgba;
                xml.empty(
                    "base",
                    &[
                        ("name", base.name),
                        ("displaycolor", &format!("#{r:02X}{g:02X}{b:02X}{a:02X}")),
                    ],
                )?;
            }
            xml.end("basematerials")?;
        }
        if !self.colors.values.is_empty() {
            xml.start("m:colorgroup", &[("id", &COLOR_GROUP.to_string())])?;
            for (index, &[r, g, b]) in self.colors.values.iter().enumerate() {
                if index.is_multiple_of(1024) {
                    ctx.check_cancelled()?;
                }
                xml.empty("m:color", &[("color", &format!("#{r:02X}{g:02X}{b:02X}"))])?;
            }
            xml.end("m:colorgroup")?;
        }
        for texture in &self.textures {
            ctx.check_cancelled()?;
            let image = &self.images[texture.image];
            let id = texture.id.to_string();
            xml.empty(
                "m:texture2d",
                &[
                    ("id", &id),
                    ("path", &image.target),
                    ("contenttype", image.mime),
                    ("tilestyleu", texture.sampler.u),
                    ("tilestylev", texture.sampler.v),
                    ("filter", texture.sampler.filter),
                ],
            )?;
            xml.start(
                "m:texture2dgroup",
                &[("id", &texture.group.to_string()), ("texid", &id)],
            )?;
            for (index, &[u, v]) in texture.uv.values.iter().enumerate() {
                if index.is_multiple_of(1024) {
                    ctx.check_cancelled()?;
                }
                let [u, v] = [u, v].map(|bits| f32::from_bits(bits).to_string());
                xml.empty("m:tex2coord", &[("u", &u), ("v", &v)])?;
            }
            xml.end("m:texture2dgroup")?;
        }
        Ok(())
    }
}

fn table_index(len: usize) -> Result<u32, ExportError> {
    if len >= MAX_COUNT {
        return Err(ExportError::invalid_data(
            "3MF property index limit exceeded",
        ));
    }
    Ok(len as u32)
}
