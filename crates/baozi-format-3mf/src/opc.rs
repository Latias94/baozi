use baozi_core::SharedBytes;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    io::ErrorKind,
};

use baozi_import::{
    AssetHandle, AssetIo, AssetPath, Diagnostic, ImageLoadPolicy, ImportContext, ImportError,
    ImportLimits, ImportMode, IoError, ZipAssetIo, util::uri::normalize_relative_uri,
};

use crate::{
    invalid, put, reserve,
    xml::{Xml, attrs, required},
};

const OPC_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const MODEL_REL: &str = "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel";
const TEXTURE_REL: &str = "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dtexture";
const ROOT_RELS: &str = "_rels/.rels";
const FALLBACK_MODEL: &str = "3D/3dmodel.model";
const TYPES_PATH: &str = "[Content_Types].xml";
const TYPES_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const TEXTURE_TYPE: &str = "application/vnd.ms-package.3dmanufacturing-3dmodeltexture";
pub(crate) const MODEL_TYPE: &str = "application/vnd.ms-package.3dmanufacturing-3dmodel+xml";
pub(crate) const ZIP_MAGIC: &[u8; 4] = b"PK\x03\x04";

pub(crate) struct Package {
    io: ZipAssetIo,
    part_names: HashMap<String, AssetPath>,
    content_types: Option<ContentTypes>,
    pub(crate) main: AssetPath,
}

#[derive(Default)]
pub(crate) struct Relationships<'package> {
    pub(crate) models: HashSet<Cow<'package, AssetPath>>,
    pub(crate) textures: HashSet<Cow<'package, AssetPath>>,
}

#[derive(Default)]
struct ContentTypes {
    defaults: HashMap<String, String>,
    overrides: HashMap<AssetPath, String>,
}

impl Package {
    pub(crate) fn open(context: &mut ImportContext<'_>) -> Result<Self, ImportError> {
        let io = context.open_primary_zip()?;
        let mut part_names = HashMap::new();
        for path in io.entries() {
            context.check_cancelled()?;
            if put(
                &mut part_names,
                path.as_str().to_ascii_lowercase(),
                path.clone(),
                "OPC part names",
            )?
            .is_some()
            {
                return Err(invalid(format!("equivalent OPC part names for {path}")));
            }
        }
        let mut package = Self {
            io,
            part_names,
            content_types: None,
            main: AssetPath::new(FALLBACK_MODEL)?,
        };
        let relationships = read_relationships(&package, None, context)?;
        if relationships.models.len() > 1 {
            return Err(invalid("multiple package StartPart relationships"));
        }
        if let Some(path) = relationships.models.into_iter().next() {
            package.main = path.into_owned();
        } else {
            if context.mode() == ImportMode::Strict {
                return Err(invalid("missing package StartPart relationship"));
            }
            let Some(fallback) = package.find(&package.main) else {
                return Err(invalid("missing package StartPart relationship"));
            };
            package.main = fallback.clone();
            context.warn(Diagnostic::warning(
                "3mf.missing_start_part",
                "using 3D/3dmodel.model without a StartPart relationship",
            ));
        }
        package.content_types = package.read_content_types(context)?;
        Ok(package)
    }

    fn read_content_types(
        &self,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<ContentTypes>, ImportError> {
        let path = AssetPath::new(TYPES_PATH)?;
        let Some(path) = self.find(&path) else {
            if context.mode() == ImportMode::Strict {
                return Err(missing_part(&path));
            }
            context.warn(Diagnostic::warning(
                "3mf.missing_content_types",
                "package has no [Content_Types].xml",
            ));
            return Ok(None);
        };
        let bytes = self.bytes(path)?;
        let image_policy = context.image_load_policy();
        Xml::parse(&bytes, path, context, (TYPES_NS, "Types"), |xml, _| {
            let mut types = ContentTypes::default();
            xml.children(|xml, start| {
                let duplicate = if xml.is(&start, TYPES_NS, "Default") {
                    ImportLimits::check_count(
                        "OPC default content types",
                        types.defaults.len() + 1,
                        xml.limits().max_files,
                    )?;
                    let [extension, mime] = attrs(&start, ["Extension", "ContentType"])?;
                    let extension = required(&extension, "Extension")?;
                    let mime = required(&mime, "ContentType")?;
                    xml.charge_embedded_bytes(extension.len() + mime.len())?;
                    put(
                        &mut types.defaults,
                        extension.to_ascii_lowercase(),
                        mime.to_owned(),
                        "OPC extension content types",
                    )?
                    .is_some()
                } else if xml.is(&start, TYPES_NS, "Override") {
                    ImportLimits::check_count(
                        "OPC override content types",
                        types.overrides.len() + 1,
                        xml.limits().max_files,
                    )?;
                    let [part, mime] = attrs(&start, ["PartName", "ContentType"])?;
                    let part = required(&part, "PartName")?;
                    package_path_required(part)?;
                    let mime = required(&mime, "ContentType")?;
                    let part = if mime.eq_ignore_ascii_case(TEXTURE_TYPE)
                        || mime
                            .split_once('/')
                            .is_some_and(|(kind, _)| kind.eq_ignore_ascii_case("image"))
                    {
                        self.texture_target(None, part, image_policy)?
                    } else {
                        Cow::Borrowed(self.target(None, part)?)
                    };
                    xml.charge_embedded_bytes(part.as_str().len() + mime.len())?;
                    put(
                        &mut types.overrides,
                        part.into_owned(),
                        mime.to_owned(),
                        "OPC part content types",
                    )?
                    .is_some()
                } else {
                    false
                };
                if duplicate {
                    return Err(invalid("duplicate OPC content type declaration"));
                }
                xml.skip()
            })?;
            Ok(Some(types))
        })
    }

    pub(crate) fn check_content_type(
        &self,
        path: &AssetPath,
        expected: &str,
        context: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let Some(types) = &self.content_types else {
            return Ok(());
        };
        let actual = types.overrides.get(path).or_else(|| {
            path.extension()
                .and_then(|ext| types.defaults.get(&ext.to_ascii_lowercase()))
        });
        if !actual.is_some_and(|mime| {
            mime.eq_ignore_ascii_case(expected)
                || expected.starts_with("image/") && mime.eq_ignore_ascii_case(TEXTURE_TYPE)
        }) {
            let message = format!("unexpected OPC content type for {path}, expected {expected}");
            if context.mode() == ImportMode::Strict {
                return Err(invalid(message));
            }
            context.warn(Diagnostic::warning("3mf.content_type_mismatch", message));
        }
        Ok(())
    }

    pub(crate) fn relationships(
        &self,
        source: &AssetPath,
        context: &mut ImportContext<'_>,
    ) -> Result<Relationships<'_>, ImportError> {
        read_relationships(self, Some(source), context)
    }

    pub(crate) fn target(
        &self,
        source: Option<&AssetPath>,
        reference: &str,
    ) -> Result<&AssetPath, ImportError> {
        match self.part_target(source, reference, false)? {
            Cow::Borrowed(path) => Ok(path),
            Cow::Owned(path) => Err(missing_part(&path)),
        }
    }

    pub(crate) fn texture_target(
        &self,
        source: Option<&AssetPath>,
        reference: &str,
        policy: ImageLoadPolicy,
    ) -> Result<Cow<'_, AssetPath>, ImportError> {
        if matches!(
            policy,
            ImageLoadPolicy::ExternalRefOnly | ImageLoadPolicy::Skip
        ) {
            self.part_target(source, reference, true)
        } else {
            self.target(source, reference).map(Cow::Borrowed)
        }
    }

    fn part_target(
        &self,
        source: Option<&AssetPath>,
        reference: &str,
        preserve_unresolved_uri: bool,
    ) -> Result<Cow<'_, AssetPath>, ImportError> {
        let reference = reference.trim();
        let (source, relative) = reference
            .strip_prefix('/')
            .map_or((source, reference), |path| (None, path));
        if relative.contains('\\') || relative.ends_with('/') {
            return Err(invalid("invalid OPC part path"));
        }
        let normalized = normalize_relative_uri(relative)?;
        let resolve = |path: &str| match source {
            Some(source) => source.resolve_from_file(path),
            None => AssetPath::new(path),
        };
        let decoded = resolve(&normalized)?;
        let mut unresolved = decoded;
        let decoded_part = self.find(&unresolved);
        if relative != normalized {
            let encoded = resolve(relative)?;
            if let Some(path) = self.find(&encoded) {
                return Ok(Cow::Borrowed(path));
            }
            if preserve_unresolved_uri && decoded_part.is_none() {
                unresolved = encoded;
            }
        }
        Ok(decoded_part.map_or(Cow::Owned(unresolved), Cow::Borrowed))
    }

    pub(crate) fn bytes(&self, path: &AssetPath) -> Result<SharedBytes, ImportError> {
        read_part(&self.io, path).map_err(|source| ImportError::asset(path, source))
    }

    pub(crate) fn image_size(&self, path: &AssetPath) -> Result<u64, ImportError> {
        self.io.entry_size(path).ok_or_else(|| missing_part(path))
    }

    fn find(&self, path: &AssetPath) -> Option<&AssetPath> {
        self.part_names.get(&path.as_str().to_ascii_lowercase())
    }
}

pub(crate) fn package_path_required(reference: &str) -> Result<(), ImportError> {
    if reference.starts_with('/') {
        Ok(())
    } else {
        Err(invalid("expected an absolute package part path"))
    }
}

pub(crate) fn require_relationship(
    paths: &HashSet<Cow<'_, AssetPath>>,
    target: &AssetPath,
    owner: &AssetPath,
    context: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    if !paths.contains(target) {
        let message = format!("{owner} does not declare a relationship to {target}");
        if context.mode() == ImportMode::Strict {
            return Err(invalid(message));
        }
        context.warn(Diagnostic::warning("3mf.missing_relationship", message));
    }
    Ok(())
}

fn read_part(io: &ZipAssetIo, path: &AssetPath) -> Result<SharedBytes, IoError> {
    match io.open(path)? {
        AssetHandle::Bytes(bytes) => Ok(bytes),
        _ => Err(std::io::Error::other("ZIP part is not buffered").into()),
    }
}

fn missing_part(path: &AssetPath) -> ImportError {
    ImportError::asset(path, std::io::Error::from(ErrorKind::NotFound))
}

fn read_relationships<'package>(
    package: &'package Package,
    source: Option<&AssetPath>,
    context: &mut ImportContext<'_>,
) -> Result<Relationships<'package>, ImportError> {
    let path = match source.map(AssetPath::as_str) {
        None => AssetPath::new(ROOT_RELS)?,
        Some(source) => match source.rsplit_once('/') {
            Some((parent, name)) => AssetPath::new(format!("{parent}/_rels/{name}.rels"))?,
            None => AssetPath::new(format!("_rels/{source}.rels"))?,
        },
    };
    let bytes = match read_part(&package.io, package.find(&path).unwrap_or(&path)) {
        Ok(bytes) => bytes,
        Err(IoError::Io(error)) if error.kind() == ErrorKind::NotFound => {
            return Ok(Relationships::default());
        }
        Err(error) => return Err(ImportError::asset(&path, error)),
    };
    let image_policy = context.image_load_policy();
    Xml::parse(
        &bytes,
        &path,
        context,
        (OPC_REL, "Relationships"),
        |xml, _| {
            let mut result = Relationships::default();
            xml.children(|xml, start| {
                if xml.is(&start, OPC_REL, "Relationship") {
                    let [kind, reference, mode] = attrs(&start, ["Type", "Target", "TargetMode"])?;
                    let texture = match required(&kind, "Type")? {
                        MODEL_REL => false,
                        TEXTURE_REL if source.is_some() => true,
                        _ => return xml.skip(),
                    };
                    if mode.is_some_and(|mode| mode != "Internal") {
                        return Err(invalid("external OPC model or texture relationship"));
                    }
                    let reference = required(&reference, "Target")?;
                    let (destinations, path) = if texture {
                        (
                            &mut result.textures,
                            package.texture_target(source, reference, image_policy)?,
                        )
                    } else {
                        (
                            &mut result.models,
                            Cow::Borrowed(package.target(source, reference)?),
                        )
                    };
                    if let Cow::Owned(path) = &path {
                        xml.charge_embedded_bytes(path.as_str().len())?;
                    }
                    destinations
                        .try_reserve(1)
                        .map_err(|_| reserve("OPC relationships", 1))?;
                    if !destinations.insert(path) {
                        return Err(invalid("duplicate OPC relationship target"));
                    }
                }
                xml.skip()
            })?;
            Ok(result)
        },
    )
}

pub(crate) fn fits_zip_entry(header: &[u8], length: u64) -> bool {
    const LOCAL: u64 = 30;
    const CENTRAL: u64 = 46;
    const END: u64 = 22;
    let minimum = LOCAL + CENTRAL + END;
    let Some(fields) = header.get(18..30) else {
        return length >= minimum;
    };
    let compressed = u32::from_le_bytes([fields[0], fields[1], fields[2], fields[3]]);
    let compressed = if compressed == u32::MAX {
        // The ZIP64 local extra field contains the actual size.
        0
    } else {
        u64::from(compressed)
    };
    let name = u64::from(u16::from_le_bytes([fields[8], fields[9]]));
    let extra = u64::from(u16::from_le_bytes([fields[10], fields[11]]));
    name != 0 && length >= minimum + name * 2 + extra + compressed
}

pub(crate) fn has_model_hint(header: &[u8]) -> bool {
    header
        .windows(ZIP_MAGIC.len())
        .enumerate()
        .any(|(offset, magic)| {
            if magic != ZIP_MAGIC {
                return false;
            }
            let Some(fields) = header.get(offset + 26..offset + 30) else {
                return false;
            };
            let name_end = offset + 30 + u16::from_le_bytes([fields[0], fields[1]]) as usize;
            let Some(name) = header.get(offset + 30..name_end) else {
                return false;
            };
            (name.len() > 6
                && name[..3].eq_ignore_ascii_case(b"3D/")
                && name[name.len() - 6..].eq_ignore_ascii_case(b".model"))
                || name.eq_ignore_ascii_case(ROOT_RELS.as_bytes())
                    && header[name_end..]
                        .windows(MODEL_REL.len())
                        .any(|value| value == MODEL_REL.as_bytes())
        })
}
