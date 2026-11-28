use baozi_core::TopologyKind;
use baozi_import::{ImportContext, ImportError};

use crate::draco::{self, DracoAccessorRequest, DracoAttributeRequest, DracoDecodeRequest};
use crate::integer::Integer;
use crate::options::GltfOptions;
use crate::schema::extension;

use super::{MeshReader, RawPrimitive, Semantic};

impl MeshReader<'_, '_> {
    pub(super) fn decode_draco(
        &self,
        raw: &RawPrimitive,
        topology: TopologyKind,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<draco::DracoDecodedPrimitive>, ImportError> {
        let Some(compression) =
            extension::<draco::Compression>(raw.extensions.as_ref(), draco::EXTENSION)?
        else {
            return Ok(None);
        };
        if !matches!(
            topology,
            TopologyKind::Triangles | TopologyKind::TriangleStrip
        ) {
            return Err(ImportError::invalid_data(
                "KHR_draco_mesh_compression requires TRIANGLES or TRIANGLE_STRIP",
            ));
        }
        if compression.attributes.is_empty() {
            return Err(ImportError::invalid_data(
                "KHR_draco_mesh_compression has no attributes",
            ));
        }
        for (name, &Integer(index)) in &raw.attributes {
            self.vertex_accessor(index, Semantic::vertex(name)?, false)?;
        }
        let indices = raw
            .indices
            .map(|index| {
                self.index_accessor(index)
                    .map(|(accessor, _)| (index, accessor))
            })
            .transpose()?;
        let mapped_attributes = compression
            .attributes
            .iter()
            .map(|(name, &Integer(draco_id))| {
                let &Integer(index) = raw.attributes.get(name).ok_or_else(|| {
                    ImportError::invalid_data(format!(
                        "Draco attribute {name} is not declared on the glTF primitive"
                    ))
                })?;
                Ok::<_, ImportError>((
                    name.as_str(),
                    draco_id,
                    index,
                    &self.document.accessors[index],
                ))
            });
        let decoder = ctx
            .option::<GltfOptions>()
            .and_then(|options| options.draco_decoder.as_ref())
            .cloned();
        let Some(decoder) = decoder else {
            let listed = |names: &Option<Vec<String>>| {
                names.iter().flatten().any(|name| name == draco::EXTENSION)
            };
            if listed(&self.document.extensions_required)
                || !listed(&self.document.extensions_used)
                || indices.is_some_and(|(_, accessor)| {
                    !accessor.can_use_backing_data(compression.buffer_view, self.resources)
                })
            {
                return Err(draco::missing_decoder());
            }
            for attribute in mapped_attributes {
                let (_, _, _, accessor) = attribute?;
                if !accessor.can_use_backing_data(compression.buffer_view, self.resources) {
                    return Err(draco::missing_decoder());
                }
            }
            return Ok(None);
        };

        let indices = indices
            .map(|(index, accessor)| DracoAccessorRequest::from_accessor(accessor, index))
            .transpose()?;
        let mut attributes = self
            .budget
            .array(compression.attributes.len(), "Draco attribute requests")?;
        for attribute in mapped_attributes {
            ctx.check_cancelled()?;
            let (semantic, id, index, accessor) = attribute?;
            attributes.push(DracoAttributeRequest {
                semantic,
                id,
                accessor: DracoAccessorRequest::from_accessor(accessor, index)?,
            });
        }
        let max_output_bytes = draco::output_byte_len(&attributes, indices)?;
        let decoded = ctx.reserve_bytes("glTF decoded bytes", max_output_bytes as u64)?;
        let compressed = self.resources.view(compression.buffer_view, ctx)?;
        if compressed.is_empty() {
            return Err(ImportError::invalid_data("empty Draco buffer view"));
        }
        ctx.check_cancelled()?;
        let request = DracoDecodeRequest {
            compressed,
            topology,
            vertex_count: self.vertices,
            attributes: &attributes,
            indices,
            max_output_bytes,
        };
        let output = decoder.decode(request)?;
        ctx.check_cancelled()?;
        output.validate(request)?;
        decoded.commit();
        Ok(Some(output))
    }
}
