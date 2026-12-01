use std::io::{BufWriter, Write};

use flate2::{Compression, write::DeflateEncoder};
use rawzip::{CompressionMethod, ZipArchiveWriter};

use baozi_export::{ExportContext, ExportError};

use super::{Model, ThreeMfCompression, ThreeMfExportOptions, Xml};

const MODEL: &str = "3D/3dmodel.model";
const MODEL_TARGET: &str = "/3D/3dmodel.model";
const MODEL_TYPE: &str = "application/vnd.ms-package.3dmanufacturing-3dmodel+xml";
const TEXTURE_TYPE: &str = "application/vnd.ms-package.3dmanufacturing-3dmodeltexture";
const TYPES_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const MODEL_REL: &str = "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel";
const TEXTURE_REL: &str = "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dtexture";

pub(super) fn encode(model: &Model<'_>, ctx: &ExportContext<'_>) -> Result<Vec<u8>, ExportError> {
    ctx.check_cancelled()?;
    let options = ctx
        .option::<ThreeMfExportOptions>()
        .copied()
        .unwrap_or_default();
    let compression = match options.compression {
        ThreeMfCompression::Fast => Compression::fast(),
        ThreeMfCompression::Balanced => Compression::default(),
        ThreeMfCompression::Best => Compression::best(),
    };
    let mut zip = ZipArchiveWriter::new(Vec::new());
    // Put the model name in the first local header so extensionless probes can see it.
    xml_entry(&mut zip, MODEL, compression, |writer| {
        model.write(writer, ctx)
    })?;
    xml_entry(&mut zip, "[Content_Types].xml", compression, |writer| {
        let mut xml = Xml::new(writer)?;
        xml.start("Types", &[("xmlns", TYPES_NS)])?;
        for (extension, mime) in [
            (
                "rels",
                "application/vnd.openxmlformats-package.relationships+xml",
            ),
            ("model", MODEL_TYPE),
        ] {
            xml.empty(
                "Default",
                &[("Extension", extension), ("ContentType", mime)],
            )?;
        }
        for image in model.appearance.images() {
            ctx.check_cancelled()?;
            xml.empty(
                "Override",
                &[("PartName", &image.target), ("ContentType", TEXTURE_TYPE)],
            )?;
        }
        xml.end("Types")
    })?;
    xml_entry(&mut zip, "_rels/.rels", compression, |writer| {
        let mut xml = Xml::new(writer)?;
        xml.start("Relationships", &[("xmlns", REL_NS)])?;
        relationship(&mut xml, "rel1", MODEL_TARGET, MODEL_REL)?;
        xml.end("Relationships")
    })?;
    let images = model.appearance.images();
    if !images.is_empty() {
        xml_entry(
            &mut zip,
            "3D/_rels/3dmodel.model.rels",
            compression,
            |writer| {
                let mut xml = Xml::new(writer)?;
                xml.start("Relationships", &[("xmlns", REL_NS)])?;
                for (index, image) in images.iter().enumerate() {
                    ctx.check_cancelled()?;
                    relationship(
                        &mut xml,
                        &format!("rel{}", index + 1),
                        &image.target,
                        TEXTURE_REL,
                    )?;
                }
                xml.end("Relationships")
            },
        )?;
        for image in images {
            ctx.check_cancelled()?;
            let (mut entry, config) = zip
                .new_file(&image.target[1..])
                .start()
                .map_err(zip_error)?;
            let mut data = config.wrap(&mut entry);
            for chunk in image.bytes.chunks(64 * 1024) {
                ctx.check_cancelled()?;
                data.write_all(chunk)?;
            }
            let (_, descriptor) = data.finish().map_err(zip_error)?;
            entry.finish(descriptor).map_err(zip_error)?;
        }
    }
    ctx.check_cancelled()?;
    let bytes = zip.finish().map_err(zip_error)?;
    ctx.check_cancelled()?;
    Ok(bytes)
}

fn relationship<W: Write>(
    xml: &mut Xml<W>,
    id: &str,
    target: &str,
    kind: &str,
) -> Result<(), ExportError> {
    xml.empty(
        "Relationship",
        &[("Id", id), ("Target", target), ("Type", kind)],
    )
}

fn xml_entry(
    zip: &mut ZipArchiveWriter<Vec<u8>>,
    path: &str,
    compression: Compression,
    write: impl FnOnce(&mut dyn Write) -> Result<(), ExportError>,
) -> Result<(), ExportError> {
    let (mut entry, config) = zip
        .new_file(path)
        .compression_method(CompressionMethod::DEFLATE)
        .start()
        .map_err(zip_error)?;
    let mut data = config.wrap(DeflateEncoder::new(&mut entry, compression));
    {
        let mut writer = BufWriter::new(&mut data);
        write(&mut writer)?;
        writer.flush()?;
    }
    let (encoder, descriptor) = data.finish().map_err(zip_error)?;
    encoder.finish()?;
    entry.finish(descriptor).map_err(zip_error)?;
    Ok(())
}

fn zip_error(error: rawzip::Error) -> ExportError {
    ExportError::invalid_data(format!("could not encode 3MF ZIP: {error}"))
}
