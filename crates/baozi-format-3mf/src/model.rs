use std::{
    collections::{BTreeMap, HashMap},
    str::FromStr,
};

use baozi_core::{
    Mat4, MetadataMap, MetadataValue, MipmapFilter, Sampler, TexelFilter, TextureAddressMode,
};
use baozi_import::{
    AssetPath, ByteReservation, ImportContext, ImportError, ImportLimits, ImportMode,
    util::xml::StartTag,
};

use crate::{
    STAGING_BYTES, invalid,
    opc::{MODEL_TYPE, Package, Relationships, package_path_required},
    push, put,
    xml::{CORE, MATERIAL, PRODUCTION, Xml, attrs, charge_metadata_bytes, required},
};

const MAX_RESOURCE_SLOTS: usize = 128 * 1024;
// Dense texture tables can store a distinct coordinate for every triangle corner.
const MAX_MATERIAL_PROPERTY_ENTRIES: usize = 16 * 1024 * 1024;
const MAX_METADATA_ENTRIES: usize = 4096;

pub(crate) struct Model<'package> {
    pub(crate) path: AssetPath,
    pub(crate) units: f64,
    pub(crate) metadata: MetadataMap,
    pub(crate) resources: HashMap<u32, Resource>,
    pub(crate) build: Vec<Placement>,
    pub(crate) relationships: Relationships<'package>,
}

pub(crate) enum Resource {
    Object(Box<Object>),
    Bases(Vec<Base>),
    Colors(Vec<[f32; 4]>),
    Texture(Box<TextureDef>),
    Uvs { texture: u32, values: Vec<[f32; 2]> },
    Unsupported,
}

pub(crate) struct Base {
    pub(crate) name: String,
    pub(crate) color: [f32; 4],
}

pub(crate) struct TextureDef {
    pub(crate) path: String,
    pub(crate) media_type: &'static str,
    pub(crate) sampler: Sampler,
}

pub(crate) struct Object {
    pub(crate) name: Option<String>,
    pub(crate) kind: &'static str,
    pub(crate) part_number: Option<String>,
    pub(crate) property: Option<(u32, Option<u32>)>,
    pub(crate) shape: Shape,
}

pub(crate) enum Shape {
    Mesh {
        vertices: Vec<[f64; 3]>,
        triangles: Vec<Triangle>,
    },
    Components(Vec<Placement>),
    Unsupported,
}

pub(crate) struct Triangle {
    pub(crate) vertices: [u32; 3],
    pub(crate) group: Option<u32>,
    pub(crate) properties: [Option<u32>; 3],
}

pub(crate) struct Placement {
    pub(crate) object: u32,
    pub(crate) part: Option<String>,
    pub(crate) transform: Option<Box<Mat4>>,
}

pub(crate) struct ParseCounts {
    resource_slots: usize,
    material_properties: usize,
    placements: usize,
    vertices: usize,
    meshes: usize,
    indices: usize,
    geometry: ByteReservation,
}

impl ParseCounts {
    pub(crate) fn new(context: &ImportContext<'_>) -> Result<Self, ImportError> {
        Ok(Self {
            resource_slots: 0,
            material_properties: 0,
            placements: 0,
            vertices: 0,
            meshes: 0,
            indices: 0,
            geometry: context.budget().reserve(STAGING_BYTES, 0)?,
        })
    }
}

impl<'package> Model<'package> {
    pub(crate) fn read(
        package: &'package Package,
        path: AssetPath,
        context: &mut ImportContext<'_>,
        counts: &mut ParseCounts,
    ) -> Result<Self, ImportError> {
        package.check_content_type(&path, MODEL_TYPE, context)?;
        let bytes = package.bytes(&path)?;
        let relationships = package.relationships(&path, context)?;
        let is_main = path == package.main;
        let mode = context.mode();
        let [mut resources_seen, mut build_seen] = [false; 2];
        let mut metadata = BTreeMap::new();
        let mut metadata_bytes = 0;
        let mut resources = HashMap::new();
        let mut build = Vec::new();
        let units = Xml::parse(&bytes, &path, context, (CORE, "model"), |xml, root| {
            let [unit, extensions] = attrs(&root, ["unit", "requiredextensions"])?;
            let units = unit_scale(unit.as_deref())?;
            let mut materials_required = false;
            for prefix in extensions
                .as_deref()
                .unwrap_or_default()
                .split_ascii_whitespace()
            {
                match xml.extension(prefix) {
                    Some(MATERIAL) => materials_required = true,
                    Some(PRODUCTION) => {}
                    _ => {
                        return Err(invalid(format!(
                            "unsupported required extension {prefix:?}"
                        )));
                    }
                }
            }
            let model = ModelContext {
                mode,
                materials_required,
                is_main,
            };
            xml.children(|xml, start| {
                if xml.is(&start, CORE, "resources") {
                    once(&mut resources_seen, "resources")?;
                    xml.children(|xml, start| {
                        if let Some((id, resource)) = model.resource(xml, &start, counts)?
                            && put(&mut resources, id, resource, "model resource IDs")?.is_some()
                        {
                            return Err(invalid(format!("duplicate resource ID {id}")));
                        }
                        Ok(())
                    })
                } else if xml.is(&start, CORE, "build") {
                    once(&mut build_seen, "build")?;
                    if !is_main {
                        return xml.skip();
                    }
                    build = model.placements(xml, "item", counts)?;
                    Ok(())
                } else if is_main && xml.is(&start, CORE, "metadata") {
                    ImportLimits::check_count(
                        "3MF metadata entries",
                        metadata.len() + 1,
                        MAX_METADATA_ENTRIES,
                    )?;
                    let [name] = attrs(&start, ["name"])?;
                    let name = required(&name, "name")?;
                    charge_metadata_bytes(&mut metadata_bytes, name.len())?;
                    xml.charge_embedded_bytes(name.len())?;
                    let mut key = String::new();
                    key.try_reserve_exact(name.len())
                        .map_err(|_| crate::reserve("metadata name", name.len()))?;
                    key.push_str(name);
                    let text = xml.metadata_text(&mut metadata_bytes)?;
                    if metadata.insert(key, MetadataValue::String(text)).is_some() {
                        return Err(invalid("duplicate model metadata name"));
                    }
                    Ok(())
                } else {
                    xml.skip()
                }
            })?;
            if !resources_seen || is_main && !build_seen {
                return Err(invalid("model is missing resources or build"));
            }
            Ok(units)
        })?;
        Ok(Self {
            path,
            units,
            metadata,
            resources,
            build,
            relationships,
        })
    }
}

enum ResourceKind {
    Object,
    Bases,
    Colors,
    Texture,
    Uvs,
    Unsupported,
}

struct ModelContext {
    mode: ImportMode,
    materials_required: bool,
    is_main: bool,
}

impl ModelContext {
    fn resource(
        &self,
        xml: &mut Xml<'_, '_>,
        start: &StartTag<'_, '_>,
        counts: &mut ParseCounts,
    ) -> Result<Option<(u32, Resource)>, ImportError> {
        let name = start.local_name();
        let namespace = xml.namespace(start);
        let material_namespace = namespace == Some(MATERIAL);
        let kind = match (namespace, name) {
            (Some(CORE), "object") => ResourceKind::Object,
            (Some(CORE), "basematerials") => ResourceKind::Bases,
            (Some(MATERIAL), "colorgroup") => ResourceKind::Colors,
            (Some(MATERIAL), "texture2d") => ResourceKind::Texture,
            (Some(MATERIAL), "texture2dgroup") => ResourceKind::Uvs,
            _ => ResourceKind::Unsupported,
        };
        let [id] = attrs(start, ["id"])?;
        let id = id.as_deref().map(resource_id).transpose()?;
        if id.is_some() {
            counts.resource_slots += 1;
            ImportLimits::check_count(
                "3MF resource slots",
                counts.resource_slots,
                MAX_RESOURCE_SLOTS,
            )?;
        } else if !matches!(kind, ResourceKind::Unsupported) {
            return Err(invalid("missing resource id"));
        }
        if self.materials_required && (material_namespace || matches!(kind, ResourceKind::Bases)) {
            let [display] = attrs(start, ["displaypropertiesid"])?;
            if display.is_some() {
                return Err(invalid(
                    "required Materials display properties are not supported",
                ));
            }
        }
        let resource = match kind {
            ResourceKind::Object => Resource::Object(Box::new(self.object(xml, start, counts)?)),
            ResourceKind::Bases => {
                Resource::Bases(entries(xml, counts, CORE, "base", |xml, start| {
                    let [name, color] = attrs(start, ["name", "displaycolor"])?;
                    let name = required(&name, "name")?;
                    xml.charge_embedded_bytes(name.len())?;
                    Ok(Base {
                        name: name.to_owned(),
                        color: srgb(required(&color, "displaycolor")?)?,
                    })
                })?)
            }
            ResourceKind::Colors => {
                Resource::Colors(entries(xml, counts, MATERIAL, "color", |_, start| {
                    let [color] = attrs(start, ["color"])?;
                    let mut color = srgb(required(&color, "color")?)?;
                    color[3] = 1.0;
                    Ok(color)
                })?)
            }
            ResourceKind::Texture => {
                let texture = self.texture(xml, start)?;
                xml.skip()?;
                Resource::Texture(Box::new(texture))
            }
            ResourceKind::Uvs => {
                let [texture] = attrs(start, ["texid"])?;
                let texture = resource_id(required(&texture, "texid")?)?;
                let values = entries(xml, counts, MATERIAL, "tex2coord", |_, start| {
                    let [u_coord, v_coord] = attrs(start, ["u", "v"])?;
                    Ok([
                        finite_f32(required(&u_coord, "u")?)?,
                        finite_f32(required(&v_coord, "v")?)?,
                    ])
                })?;
                Resource::Uvs { texture, values }
            }
            ResourceKind::Unsupported if material_namespace && self.materials_required => {
                return Err(invalid(format!(
                    "unsupported required Materials resource {name:?}"
                )));
            }
            ResourceKind::Unsupported => {
                xml.skip()?;
                Resource::Unsupported
            }
        };
        Ok(id.map(|id| (id, resource)))
    }

    fn object(
        &self,
        xml: &mut Xml<'_, '_>,
        start: &StartTag<'_, '_>,
        counts: &mut ParseCounts,
    ) -> Result<Object, ImportError> {
        let [name, kind, part_number, group, index] =
            attrs(start, ["name", "type", "partnumber", "pid", "pindex"])?;
        let kind = match kind.as_deref().unwrap_or("model") {
            "model" => "model",
            "solidsupport" => "solidsupport",
            "support" => "support",
            "surface" => "surface",
            "other" => "other",
            _ => return Err(invalid("unknown object type")),
        };
        let group = group.as_deref().map(resource_id).transpose()?;
        let index = index.as_deref().map(resource_index).transpose()?;
        let property = match (group, index) {
            (Some(group), Some(index)) => Some((group, Some(index))),
            (Some(group), None) if self.mode == ImportMode::Lenient => Some((group, None)),
            (None, None) => None,
            _ => return Err(invalid("object property requires both pid and pindex")),
        };
        let name_bytes =
            name.as_deref().map_or(0, str::len) + part_number.as_deref().map_or(0, str::len);
        if name_bytes != 0 {
            xml.charge_embedded_bytes(name_bytes)?;
        }
        let mut shape = None;
        xml.children(|xml, start| {
            let next = if xml.is(&start, CORE, "mesh") {
                counts.meshes += 1;
                ImportLimits::check_count("meshes", counts.meshes, xml.limits().max_meshes)?;
                read_mesh(xml, counts, self.mode)?
            } else if xml.is(&start, CORE, "components") {
                if property.is_some() && self.mode == ImportMode::Strict {
                    return Err(invalid(
                        "component objects cannot declare default properties",
                    ));
                }
                let components = self.placements(xml, "component", counts)?;
                if components.is_empty() {
                    return Err(invalid("component object has no components"));
                }
                Shape::Components(components)
            } else {
                return xml.skip();
            };
            if shape.replace(next).is_some() {
                return Err(invalid("object defines more than one shape"));
            }
            Ok(())
        })?;
        Ok(Object {
            name: name.map(|value| value.into_owned()),
            kind,
            part_number: part_number.map(|value| value.into_owned()),
            property,
            shape: shape.unwrap_or(Shape::Unsupported),
        })
    }

    fn texture(
        &self,
        xml: &mut Xml<'_, '_>,
        start: &StartTag<'_, '_>,
    ) -> Result<TextureDef, ImportError> {
        let [path, media_type, wrap_u, wrap_v, filter] = attrs(
            start,
            ["path", "contenttype", "tilestyleu", "tilestylev", "filter"],
        )?;
        let reference = required(&path, "path")?.trim();
        if self.mode == ImportMode::Strict {
            package_path_required(reference)?;
        }
        let media_type = match required(&media_type, "contenttype")? {
            "image/png" => "image/png",
            "image/jpeg" => "image/jpeg",
            _ => return Err(invalid("unsupported texture content type")),
        };
        let (filter, mipmap) = match filter.as_deref().unwrap_or("auto") {
            "auto" => (TexelFilter::Linear, MipmapFilter::Linear),
            "linear" => (TexelFilter::Linear, MipmapFilter::None),
            "nearest" => (TexelFilter::Nearest, MipmapFilter::None),
            _ => return Err(invalid("unknown 3MF texture filter")),
        };
        xml.charge_embedded_bytes(reference.len())?;
        let mut sampler = Sampler::default();
        sampler.minification = filter;
        sampler.magnification = filter;
        sampler.mipmap = mipmap;
        sampler.address_u = tiling(wrap_u.as_deref())?;
        sampler.address_v = tiling(wrap_v.as_deref())?;
        Ok(TextureDef {
            path: reference.to_owned(),
            media_type,
            sampler,
        })
    }

    fn placements(
        &self,
        xml: &mut Xml<'_, '_>,
        kind: &str,
        counts: &mut ParseCounts,
    ) -> Result<Vec<Placement>, ImportError> {
        let mut placements = Vec::new();
        xml.children(|xml, start| {
            if xml.is(&start, CORE, kind) {
                counts.placements = counts.placements.saturating_add(1);
                ImportLimits::check_count(
                    "3MF parsed placements",
                    counts.placements,
                    xml.limits().max_nodes,
                )?;
                let [object, matrix] = attrs(&start, ["objectid", "transform"])?;
                let reference = xml.production_path(&start)?;
                let part = reference
                    .as_deref()
                    .map(|path| {
                        if !self.is_main {
                            return Err(invalid(
                                "only the root model can reference an external model part",
                            ));
                        }
                        let path = path.trim();
                        package_path_required(path)?;
                        xml.charge_embedded_bytes(path.len())?;
                        Ok(path.to_owned())
                    })
                    .transpose()?;
                push(
                    &mut placements,
                    Placement {
                        object: resource_id(required(&object, "objectid")?)?,
                        part,
                        transform: matrix.as_deref().map(transform).transpose()?.map(Box::new),
                    },
                    "object placements",
                )?;
            }
            xml.skip()
        })?;
        Ok(placements)
    }
}

fn read_mesh(
    xml: &mut Xml<'_, '_>,
    counts: &mut ParseCounts,
    mode: ImportMode,
) -> Result<Shape, ImportError> {
    let limits = *xml.limits();
    let [mut vertices_seen, mut triangles_seen] = [false; 2];
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    xml.children(|xml, start| {
        if xml.is(&start, CORE, "vertices") {
            once(&mut vertices_seen, "vertices")?;
            xml.children(|xml, start| {
                if xml.is(&start, CORE, "vertex") {
                    counts.vertices += 1;
                    ImportLimits::check_count("vertices", counts.vertices, limits.max_vertices)?;
                    counts
                        .geometry
                        .reserve_more(STAGING_BYTES, size_of::<[f64; 3]>() as u64)?;
                    let [x_coord, y_coord, z_coord] = attrs(&start, ["x", "y", "z"])?;
                    push(
                        &mut vertices,
                        [
                            finite::<f64>(required(&x_coord, "x")?)?,
                            finite::<f64>(required(&y_coord, "y")?)?,
                            finite::<f64>(required(&z_coord, "z")?)?,
                        ],
                        "mesh vertices",
                    )?;
                }
                xml.skip()
            })
        } else if xml.is(&start, CORE, "triangles") {
            once(&mut triangles_seen, "triangles")?;
            xml.children(|xml, start| {
                if xml.is(&start, CORE, "triangle") {
                    counts.indices = counts.indices.saturating_add(3);
                    ImportLimits::check_count("indices", counts.indices, limits.max_indices)?;
                    counts
                        .geometry
                        .reserve_more(STAGING_BYTES, size_of::<Triangle>() as u64)?;
                    push(
                        &mut triangles,
                        read_triangle(&start, mode)?,
                        "mesh triangles",
                    )?;
                }
                xml.skip()
            })
        } else {
            xml.skip()
        }
    })?;
    if vertices.is_empty() || triangles.is_empty() {
        return Err(invalid("mesh is missing vertices or triangles"));
    }
    if triangles
        .iter()
        .flat_map(|triangle| triangle.vertices)
        .any(|index| index as usize >= vertices.len())
    {
        return Err(invalid("triangle vertex index is out of bounds"));
    }
    Ok(Shape::Mesh {
        vertices,
        triangles,
    })
}

fn read_triangle(start: &StartTag<'_, '_>, mode: ImportMode) -> Result<Triangle, ImportError> {
    let [first, second, third, group, prop1, prop2, prop3] =
        attrs(start, ["v1", "v2", "v3", "pid", "p1", "p2", "p3"])?;
    let vertices = [
        resource_index(required(&first, "v1")?)?,
        resource_index(required(&second, "v2")?)?,
        resource_index(required(&third, "v3")?)?,
    ];
    let [first, second, third] = vertices;
    if mode == ImportMode::Strict && (first == second || second == third || first == third) {
        return Err(invalid("triangle corners must reference distinct vertices"));
    }
    let property =
        |value: Option<std::borrow::Cow<'_, str>>| value.as_deref().map(resource_index).transpose();
    Ok(Triangle {
        vertices,
        group: group.as_deref().map(resource_id).transpose()?,
        properties: [property(prop1)?, property(prop2)?, property(prop3)?],
    })
}

fn entries<T>(
    xml: &mut Xml<'_, '_>,
    counts: &mut ParseCounts,
    namespace: &str,
    item: &str,
    mut parse: impl FnMut(&mut Xml<'_, '_>, &StartTag<'_, '_>) -> Result<T, ImportError>,
) -> Result<Vec<T>, ImportError> {
    let mut values = Vec::new();
    xml.children(|xml, start| {
        if xml.is(&start, namespace, item) {
            counts.material_properties = counts.material_properties.saturating_add(1);
            ImportLimits::check_count(
                "3MF material property entries",
                counts.material_properties,
                MAX_MATERIAL_PROPERTY_ENTRIES,
            )?;
            xml.charge_embedded_bytes(size_of::<T>())?;
            push(&mut values, parse(xml, &start)?, "material properties")?;
        }
        xml.skip()
    })?;
    Ok(values)
}

fn unit_scale(unit: Option<&str>) -> Result<f64, ImportError> {
    match unit.map(str::trim).unwrap_or("millimeter") {
        "micron" => Ok(1e-6),
        "millimeter" => Ok(1e-3),
        "centimeter" => Ok(1e-2),
        "inch" => Ok(0.0254),
        "foot" => Ok(0.3048),
        "meter" => Ok(1.0),
        value => Err(invalid(format!("unknown model unit {value:?}"))),
    }
}

fn once(seen: &mut bool, name: &str) -> Result<(), ImportError> {
    if std::mem::replace(seen, true) {
        return Err(invalid(format!("duplicate {name} element")));
    }
    Ok(())
}

fn resource_index(value: &str) -> Result<u32, ImportError> {
    value
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|&number| number <= i32::MAX as u32)
        .ok_or_else(|| invalid("invalid resource index"))
}

fn resource_id(value: &str) -> Result<u32, ImportError> {
    let value = resource_index(value)?;
    if value == 0 {
        return Err(invalid("resource IDs must be positive"));
    }
    Ok(value)
}

fn finite<T: FromStr + Copy + Into<f64>>(value: &str) -> Result<T, ImportError> {
    value
        .trim()
        .parse::<T>()
        .ok()
        .filter(|&number| number.into().is_finite())
        .ok_or_else(|| invalid("invalid finite 3MF number"))
}

fn finite_f32(value: &str) -> Result<f32, ImportError> {
    finite(value)
}

fn transform(value: &str) -> Result<Mat4, ImportError> {
    let mut numbers = value.split_ascii_whitespace();
    let mut columns = [[0.; 4]; 4];
    for column in &mut columns {
        for lane in &mut column[..3] {
            *lane = finite_f32(
                numbers
                    .next()
                    .ok_or_else(|| invalid("expected 12 transform values"))?,
            )?;
        }
    }
    if numbers.next().is_some() {
        return Err(invalid("expected 12 transform values"));
    }
    columns[3][3] = 1.0;
    Ok(Mat4::from_cols_array_2d(columns))
}

fn srgb(value: &str) -> Result<[f32; 4], ImportError> {
    let invalid_hex = || invalid("expected a #RRGGBB or #RRGGBBAA color");
    let hex = value
        .trim()
        .strip_prefix('#')
        .ok_or_else(invalid_hex)?
        .as_bytes();
    if !matches!(hex.len(), 6 | 8) || !hex.iter().all(u8::is_ascii_hexdigit) {
        return Err(invalid_hex());
    }
    let mut color = [1.0; 4];
    for (lane, pair) in color.iter_mut().zip(hex.as_chunks::<2>().0) {
        let digit = |byte: u8| (byte as char).to_digit(16).unwrap_or_default();
        *lane = (digit(pair[0]) * 16 + digit(pair[1])) as f32 / 255.0;
    }
    // Keep the transfer in f32 to preserve the decoded channel values.
    for lane in &mut color[..3] {
        *lane = if *lane <= 0.04045 {
            *lane / 12.92
        } else {
            ((*lane + 0.055) / 1.055).powf(2.4)
        };
    }
    Ok(color)
}

fn tiling(value: Option<&str>) -> Result<TextureAddressMode, ImportError> {
    match value.unwrap_or("wrap") {
        "wrap" => Ok(TextureAddressMode::Repeat),
        "mirror" => Ok(TextureAddressMode::MirroredRepeat),
        "clamp" | "none" => Ok(TextureAddressMode::ClampToEdge),
        _ => Err(invalid("unknown 3MF texture tile style")),
    }
}

#[cfg(test)]
mod tests {
    use baozi_core::Scene;
    use baozi_import::{
        FormatImporter, FormatInfo, FormatRegistry, ImportContext, ImportError, ImportErrorKind,
        Importer,
    };

    use super::{CORE, MATERIAL, MAX_MATERIAL_PROPERTY_ENTRIES, ModelContext, ParseCounts, Xml};

    #[test]
    fn caps_retained_property_entries_across_xml_parts() {
        struct PropertyImporter;

        impl FormatImporter for PropertyImporter {
            fn info(&self) -> FormatInfo {
                FormatInfo::new("3mf-properties", "3MF property XML", &["xml"])
            }

            fn import(&self, context: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
                let bases = format!(
                    r##"<basematerials xmlns="{CORE}" id="1">
                        <base name="Ink" displaycolor="#123456"/>
                    </basematerials>"##
                );
                let colors = format!(
                    r##"<colorgroup xmlns="{MATERIAL}" id="2"><color color="#123456"/></colorgroup>"##
                );
                let uvs = context.read_primary()?;
                let path = context.source_path().clone();
                let model = ModelContext {
                    mode: context.mode(),
                    materials_required: false,
                    is_main: true,
                };
                let mut counts = ParseCounts {
                    material_properties: MAX_MATERIAL_PROPERTY_ENTRIES - 2,
                    ..ParseCounts::new(context)?
                };
                for (bytes, root) in [
                    (bases.as_bytes(), (CORE, "basematerials")),
                    (colors.as_bytes(), (MATERIAL, "colorgroup")),
                    (uvs.as_ref(), (MATERIAL, "texture2dgroup")),
                ] {
                    Xml::parse(bytes, &path, context, root, |xml, start| {
                        model.resource(xml, &start, &mut counts).map(|_| ())
                    })?;
                }
                Ok(Scene::default())
            }
        }

        let mut registry = FormatRegistry::new();
        registry.register(PropertyImporter).unwrap();
        let importer = Importer::new(registry);
        let group = |entries: &str| {
            format!(
                r#"<texture2dgroup xmlns="{MATERIAL}" id="3" texid="4">{entries}</texture2dgroup>"#
            )
        };
        importer
            .read_bytes("uvs.xml", group("").as_bytes())
            .unwrap();
        let error = importer
            .read_bytes("uvs.xml", group(r#"<tex2coord u="0" v="0"/>"#).as_bytes())
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded { resource: "3MF material property entries", actual, maximum }
                if *maximum == MAX_MATERIAL_PROPERTY_ENTRIES as u64 && *actual == *maximum + 1
        ));
    }
}
