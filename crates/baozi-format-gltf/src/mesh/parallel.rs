//! Batch glTF primitive decoding on the caller's Rayon pool.
//! Only resident, conservatively budgeted work enters a batch. Results and
//! diagnostics are replayed in source order through the first failed primitive.

use baozi_core::SharedBytes;
use std::mem::size_of;

use baozi_core::{
    ColorChannel, CustomAttribute, MaterialId, MaterialVariantId, MorphTargetDeltas, Primitive,
    TexcoordChannel,
};
use baozi_import::{
    ByteReservation, CancellationToken, Diagnostic, ImportContext, ImportError, ImportErrorKind,
    ImportMode, Severity, SharedByteBudget,
};
use rayon::ThreadPool;
use rayon::prelude::*;

use crate::GltfStrictTolerances;
use crate::accessor::Accessor;
use crate::budget::{DECODED_BYTES, DecodeBudget};
use crate::draco::{self, Compression, DracoAttributeRequest};
use crate::resources::{Buffers, DecodeContext};
use crate::schema::extension;

use super::{Integer, MeshDecode, RawPrimitive, Semantic, position};

const MAX_BATCH: usize = 8;

pub(super) fn read(
    mesh: &MeshDecode<'_>,
    mut primitives: &[RawPrimitive],
    output: &mut Vec<Primitive>,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
    pool: &ThreadPool,
) -> Result<(), ImportError> {
    let maximum = pool.current_num_threads().min(MAX_BATCH);
    let limits = *ctx.limits();
    let bytes = ctx.budget();
    let mode = ctx.mode();
    let strict_tolerances = ctx.strict_tolerances();
    let cancellation = ctx.cancellation().clone();
    while let Some((first, rest)) = primitives.split_first() {
        ctx.check_cancelled()?;
        let mut remaining = limits.max_total_bytes - bytes.used();
        let mut draco_slots = mesh
            .draco
            .as_ref()
            .map_or(0, |decoder| decoder.parallel_work_capacity());
        let mut width = 0;
        for raw in primitives.iter().take(maximum) {
            // Bound the whole prefix, including overlapping scratch use, so
            // workers do not race each other for byte budget or decoder slots.
            let Some((bound, uses_draco)) = allocation_bound(mesh, raw, &cancellation) else {
                break;
            };
            let Some(next) = remaining.checked_sub(bound) else {
                break;
            };
            if uses_draco {
                let Some(slots) = draco_slots.checked_sub(1) else {
                    break;
                };
                draco_slots = slots;
            }
            remaining = next;
            width += 1;
        }
        let start = output.len();
        if width < 2 {
            output.push(mesh.primitive(first, start, budget, ctx)?);
            primitives = rest;
            continue;
        }
        let mut results: [_; MAX_BATCH] = std::array::from_fn(|_| None);
        pool.install(|| {
            // An ordered search completes every earlier slot even when a
            // later failure is found first by a worker.
            primitives[..width]
                .par_iter()
                .zip(results[..width].par_iter_mut())
                .enumerate()
                .find_map_first(|(index, (raw, slot))| {
                    let mut worker = Worker {
                        bytes: &bytes,
                        mode,
                        strict_tolerances: &strict_tolerances,
                        cancellation: &cancellation,
                        max_diagnostics: limits.max_diagnostics,
                        diagnostics: Vec::new(),
                        max_dropped_severity: None,
                    };
                    let budget =
                        DecodeBudget::new(limits, bytes.clone()).with_resource(DECODED_BYTES);
                    let result = mesh.primitive(raw, start + index, &budget, &mut worker);
                    let failed = result.is_err();
                    *slot = Some((result, worker.diagnostics, worker.max_dropped_severity));
                    failed.then_some(())
                });
        });
        for result in results.into_iter().take(width) {
            let (primitive, diagnostics, max_dropped_severity) =
                result.expect("decoded prefix before the first error");
            for diagnostic in diagnostics {
                ctx.warn(diagnostic);
            }
            if let Some(severity) = max_dropped_severity {
                ctx.record_dropped_diagnostic(severity);
            }
            output.push(primitive?);
        }
        primitives = &primitives[width..];
    }
    Ok(())
}

struct Worker<'a> {
    bytes: &'a SharedByteBudget,
    mode: ImportMode,
    strict_tolerances: &'a GltfStrictTolerances,
    cancellation: &'a CancellationToken,
    max_diagnostics: usize,
    diagnostics: Vec<Diagnostic>,
    max_dropped_severity: Option<Severity>,
}

impl DecodeContext for Worker<'_> {
    fn mode(&self) -> ImportMode {
        self.mode
    }

    fn strict_tolerances(&self) -> GltfStrictTolerances {
        *self.strict_tolerances
    }

    fn check_cancelled(&self) -> Result<(), ImportError> {
        if self.cancellation.is_cancelled() {
            return Err(ImportErrorKind::Cancelled.into());
        }
        Ok(())
    }

    fn warn(&mut self, diagnostic: Diagnostic) {
        if self.diagnostics.len() < self.max_diagnostics {
            self.diagnostics.push(diagnostic);
        } else {
            self.max_dropped_severity = self.max_dropped_severity.max(Some(diagnostic.severity));
        }
    }

    fn reserve_decoded(&self, length: u64) -> Result<ByteReservation, ImportError> {
        self.check_cancelled()?;
        self.bytes.reserve(DECODED_BYTES, length)
    }

    fn load_buffer(&mut self, _: &str, _: usize) -> Result<SharedBytes, ImportError> {
        Err(ImportError::invalid_data(
            "parallel glTF decoding requires a resident buffer",
        ))
    }
}

fn allocation_bound(
    mesh: &MeshDecode<'_>,
    raw: &RawPrimitive,
    cancellation: &CancellationToken,
) -> Option<(u64, bool)> {
    let accessors = &mesh.document.accessors;
    let vertices = accessors.get(position(raw).ok()?)?.count();
    let has_draco = raw
        .extensions
        .as_ref()
        .is_some_and(|extensions| extensions.contains_key(draco::EXTENSION));
    let (compression, working_bytes) = if let Some(decoder) = &mesh.draco
        && has_draco
    {
        if !decoder.supports_parallel_decode() {
            return None;
        }
        (
            extension::<Compression>(raw.extensions.as_ref(), draco::EXTENSION).ok()?,
            decoder.working_memory_limit(),
        )
    } else {
        (None, 0)
    };
    let mut bound = Bound {
        bytes: working_bytes,
        buffers: mesh.buffers,
    };
    if let Some(compression) = &compression {
        bound.view(compression.buffer_view)?;
        bound.array::<DracoAttributeRequest<'_>>(compression.attributes.len())?;
    }
    let mut texcoord_slots = 0;
    let mut has_joints = false;
    for (name, &Integer(index)) in &raw.attributes {
        if cancellation.is_cancelled() {
            return None;
        }
        let accessor = accessors.get(index)?;
        let packed = compression
            .as_ref()
            .is_some_and(|compression| compression.attributes.contains_key(name));
        bound.accessor(accessor, index, packed)?;
        match Semantic::vertex(name).ok()? {
            Semantic::Position | Semantic::Normal => bound.array::<[f32; 3]>(vertices)?,
            Semantic::Tangent => bound.array::<[f32; 4]>(vertices)?,
            Semantic::Texcoord => {
                let (_, set) = name.split_once('_')?;
                let slots = set.parse::<usize>().ok()?.checked_add(1)?;
                texcoord_slots = texcoord_slots.max(slots);
            }
            Semantic::Color => {
                bound.array::<ColorChannel>(1)?;
                bound.array::<[f32; 4]>(vertices)?;
            }
            Semantic::Custom => {
                bound.array::<CustomAttribute>(1)?;
                bound.array::<u32>(vertices.checked_mul(accessor.encoding().0.lanes())?)?;
            }
            Semantic::Joints => {
                has_joints = true;
                bound.array::<[u32; 4]>(vertices)?;
            }
            Semantic::Weights => bound.array::<[f32; 4]>(vertices)?,
        }
    }
    bound.array::<TexcoordChannel>(texcoord_slots)?;
    bound.array::<[f32; 2]>(texcoord_slots.checked_mul(vertices)?)?;
    if has_joints {
        bound.array::<u32>(vertices.checked_add(1)?)?;
    }
    if let Some(index) = raw.indices {
        let accessor = accessors.get(index)?;
        bound.accessor(accessor, index, compression.is_some())?;
        bound.array::<u32>(accessor.count())?;
    }
    bound.array::<MorphTargetDeltas>(mesh.target_count)?;
    for target in raw.targets.iter().flatten() {
        for &Integer(index) in target.values() {
            if cancellation.is_cancelled() {
                return None;
            }
            bound.accessor(accessors.get(index)?, index, false)?;
            bound.array::<(u32, [f32; 3])>(vertices)?;
        }
    }
    if let Some(variants) = raw
        .extensions
        .as_ref()
        .and_then(|extensions| extensions.get(crate::variants::NAME))
    {
        bound.array::<(MaterialVariantId, MaterialId)>(variants.get().len())?;
    }
    Some((bound.bytes, compression.is_some()))
}

struct Bound<'a> {
    bytes: u64,
    buffers: &'a Buffers<'a>,
}

impl Bound<'_> {
    fn accessor(&mut self, accessor: &Accessor, index: usize, packed: bool) -> Option<()> {
        // Packed Draco replaces the base view, but sparse indices and values
        // still have to be resident and counted.
        for view in accessor.view_indices(!packed) {
            self.view(view)?;
        }
        if packed {
            self.add(accessor.packed_byte_len(index).ok()? as u64)?;
        }
        Some(())
    }

    fn view(&mut self, view: usize) -> Option<()> {
        self.add(self.buffers.resident_view_cost(view)?)
    }

    fn array<T>(&mut self, count: usize) -> Option<()> {
        self.add((count as u64).checked_mul(size_of::<T>() as u64)?)
    }

    fn add(&mut self, bytes: u64) -> Option<()> {
        self.bytes = self.bytes.checked_add(bytes)?;
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use baozi_import::{FormatRegistry, ImportLimits, ImportOptions, Importer};
    use rayon::ThreadPoolBuilder;
    use std::sync::Arc;

    use super::*;
    use crate::{
        DracoDecodeRequest, DracoDecodedPrimitive, DracoDecoder, GltfImporter, GltfOptions,
    };

    struct Decoder {
        working_bytes: u64,
        work_slots: usize,
        pool: Arc<ThreadPool>,
    }

    impl DracoDecoder for Decoder {
        fn supports_parallel_decode(&self) -> bool {
            true
        }

        fn working_memory_limit(&self) -> u64 {
            self.working_bytes
        }

        fn parallel_work_capacity(&self) -> usize {
            self.work_slots
        }

        fn decode(
            &self,
            request: DracoDecodeRequest<'_>,
        ) -> Result<DracoDecodedPrimitive, ImportError> {
            assert!(self.pool.current_thread_index().is_none());
            Err(ImportError::invalid_data(format!(
                "decoder rejected marker {}",
                request.compressed[0]
            )))
        }
    }

    fn resident_pair() -> Vec<u8> {
        let mut json = br#"{
            "asset":{"version":"2.0"},
            "extensionsUsed":["KHR_draco_mesh_compression"],
            "extensionsRequired":["KHR_draco_mesh_compression"],
            "buffers":[{"byteLength":8}],
            "bufferViews":[{"buffer":0,"byteLength":1},{"buffer":0,"byteOffset":4,"byteLength":1}],
            "accessors":[{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}],
            "meshes":[{"primitives":[
                {"attributes":{"POSITION":0},"extensions":{"KHR_draco_mesh_compression":{"bufferView":0,"attributes":{"POSITION":0}}}},
                {"attributes":{"POSITION":0},"extensions":{"KHR_draco_mesh_compression":{"bufferView":1,"attributes":{"POSITION":0}}}}
            ]}],
            "nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}]
        }"#
        .to_vec();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut glb = b"glTF\x02\0\0\0".to_vec();
        glb.extend((36 + json.len() as u32).to_le_bytes());
        glb.extend((json.len() as u32).to_le_bytes());
        glb.extend(b"JSON");
        glb.extend(json);
        glb.extend(8u32.to_le_bytes());
        glb.extend(b"BIN\0");
        glb.extend([2, 0, 0, 0, 5, 0, 0, 0]);
        glb
    }

    #[test]
    fn either_draco_quota_can_defer_a_batch_without_changing_the_first_error() {
        let pool = Arc::new(ThreadPoolBuilder::new().num_threads(2).build().unwrap());
        let bytes = resident_pair();
        let mut registry = FormatRegistry::new();
        registry.register(GltfImporter::default()).unwrap();
        let importer = Importer::new(registry);
        for (working_bytes, work_slots) in [(0, 1), (4096, usize::MAX)] {
            let decoder = Arc::new(Decoder {
                working_bytes,
                work_slots,
                pool: pool.clone(),
            });
            let options = ImportOptions::new()
                .with_limits(ImportLimits::default().with_max_total_bytes(7168))
                .with_option(GltfOptions::default().with_draco_decoder(decoder));
            let serial = importer
                .read_bytes_with("test.glb", &bytes, &options)
                .unwrap_err();
            let parallel = importer
                .read_bytes_with("test.glb", &bytes, &options.with_thread_pool(pool.clone()))
                .unwrap_err();
            assert!(serial.to_string().contains("decoder rejected marker 2"));
            assert_eq!(serial.to_string(), parallel.to_string());
            assert_eq!(serial.diagnostics(), parallel.diagnostics());
        }
    }
}
