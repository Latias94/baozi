//! Fixed geometry-only comparison endpoints; the full asset workflow is independent.

use std::{collections::HashMap, fmt, path::Path, time::Instant};

use baozi::{
    AssetPath, AttributeData, AttributeDomain, AttributeElement, AttributeRef,
    AttributeSemanticRef, ImportConfigOverlay, ImportOperationControl, ImportRequest,
    ImportRequestLayer, Importer, MeshInstanceRef, OptionCompileLimits, PrimitiveRef,
    ResourceLimitsOverlay, SpatialQueryError, SpatialQueryLimits, TopologyKind, ValidatedScene,
    postprocess::{
        NormalOptions, PostProcessControl, TriangleLowering, TrianglePreparationOptions,
        prepare_scene_triangles,
    },
};
use baozi_native_io_candidate::{FileSystemAssetIo, NativeDirectoryCapability};
use serde_json::{Value, json};

use crate::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Import,
    Prepare,
    Extract,
    Pipeline,
}

impl Stage {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "import" => Ok(Self::Import),
            "prepare" => Ok(Self::Prepare),
            "extract" => Ok(Self::Extract),
            "pipeline" => Ok(Self::Pipeline),
            _ => Err("unknown comparison stage".into()),
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Import => "import",
            Self::Prepare => "prepare",
            Self::Extract => "extract",
            Self::Pipeline => "pipeline",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IoMode {
    File,
    Memory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fields {
    Position,
    PositionNormal,
    PositionNormalUv0,
}

impl Fields {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Position => "position",
            Self::PositionNormal => "position-normal",
            Self::PositionNormalUv0 => "position-normal-uv0",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub stage: Stage,
    pub io_mode: IoMode,
    pub fields: Fields,
    pub generate_missing_normals: bool,
    pub max_work_units: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            stage: Stage::Import,
            io_mode: IoMode::Memory,
            fields: Fields::Position,
            generate_missing_normals: false,
            max_work_units: 200_000_000,
        }
    }
}

/// Owned selected arrays, without materials, indexing, deformation or canonical identities.
#[derive(Debug)]
pub struct Draw {
    pub topology: TopologyKind,
    /// Authored position width; endpoint eligibility checks every selected source field.
    pub source_scalar_bytes: usize,
    pub positions: Vec<[f64; 3]>,
    pub normals: Option<Vec<[f64; 3]>>,
    pub uv0: Option<Vec<[f64; 2]>>,
}

#[derive(Debug)]
pub struct Placement {
    pub draw: usize,
    pub world: [[f64; 4]; 4],
}

#[derive(Debug)]
pub struct Output {
    pub draws: Vec<Draw>,
    pub placements: Vec<Placement>,
}

#[derive(Debug)]
pub struct Measurement {
    pub summary: Value,
    pub output: Option<Output>,
}

#[derive(Debug)]
struct Unsupported(&'static str);

impl fmt::Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Unsupported {}

#[derive(Debug)]
struct Failure {
    phase: &'static str,
    source: Box<dyn std::error::Error>,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.phase, self.source)
    }
}

impl std::error::Error for Failure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.source.as_ref())
    }
}

/// Executes one endpoint with exact native-object lifetimes.
pub fn measure_file(root: &Path, source: &str, options: Options) -> Result<Measurement> {
    let mut phase = "setup";
    measure_inner(root, source, options, &mut phase)
        .map_err(|source| Box::new(Failure { phase, source }) as Box<dyn std::error::Error>)
}

fn measure_inner(
    root: &Path,
    source: &str,
    options: Options,
    phase: &mut &'static str,
) -> Result<Measurement> {
    let source_path = AssetPath::new(source)?;
    // Memory input is symmetric harness state, prepared before every endpoint clock.
    let preload = if options.io_mode == IoMode::Memory {
        Some(std::fs::read(root.join(source_path.as_str()))?)
    } else {
        None
    };
    let pipeline_started = Instant::now();
    let io = if options.io_mode == IoMode::File {
        Some(FileSystemAssetIo::from_capability(
            NativeDirectoryCapability::open_ambient(root)?,
        ))
    } else {
        None
    };
    let importer = Importer::new()?;
    let mut limits = ResourceLimitsOverlay::default();
    limits.max_work_units = Some(options.max_work_units);
    let request = importer.plan(
        &ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
            ImportConfigOverlay::default().with_resource_limits(limits),
        )),
        OptionCompileLimits::default(),
    )?;
    *phase = "import";
    let import_started = Instant::now();
    let report = if let Some(bytes) = &preload {
        request
            .read_bytes(source_path, bytes, ImportOperationControl::default())
            .map_err(baozi::Error::from)?
    } else {
        request
            .read_asset(
                io.as_ref().ok_or("missing file IO")?,
                source_path,
                ImportOperationControl::default(),
            )
            .map_err(baozi::Error::from)?
    };
    let import_ns = import_started.elapsed().as_nanos();
    let (mut scene, evidence) = report.into_parts();
    let import_work = evidence.resource_usage().consumed_work();
    *phase = "observe";
    // Freeze the selected authored lane before preparation can add generated fields.
    let scalar_bytes = source_width(&scene, options.fields)?;
    let mut prepare_ns = 0;
    if options.stage != Stage::Import {
        *phase = "prepare";
        let started = Instant::now();
        if scene.topologies().has_surfaces() {
            prepare_scene(&mut scene, options.generate_missing_normals)?;
        } else if options.stage == Stage::Prepare {
            return Err(Unsupported("point cases have no preparation endpoint").into());
        }
        prepare_ns = started.elapsed().as_nanos();
    }
    let mut extract_ns = 0;
    let output = if matches!(options.stage, Stage::Extract | Stage::Pipeline) {
        *phase = "extract";
        let started = Instant::now();
        let output = extract(&scene, options.fields)?;
        extract_ns = started.elapsed().as_nanos();
        Some(output)
    } else {
        None
    };
    *phase = "observe";
    let (observation, output_bytes, stage_ns) = if options.stage == Stage::Pipeline {
        drop((scene, evidence, request, importer, io));
        let stage_ns = pipeline_started.elapsed().as_nanos();
        let output = output
            .as_ref()
            .ok_or("pipeline must retain selected output")?;
        (observe_output(output)?, Some(output.bytes()), stage_ns)
    } else {
        let observation = if let Some(output) = &output {
            observe_output(output)?
        } else {
            observe_scene(&scene, options.fields, options.stage == Stage::Import)?
        };
        let bytes = output.as_ref().map(Output::bytes);
        drop((scene, evidence, request, importer, io));
        let stage_ns = match options.stage {
            Stage::Import => import_ns,
            Stage::Prepare => prepare_ns,
            Stage::Extract => extract_ns,
            Stage::Pipeline => unreachable!("handled above"),
        };
        (observation, bytes, stage_ns)
    };
    // Keep the preloaded source alive through exactly the same endpoints as the C++ worker.
    std::hint::black_box(&preload);
    Ok(Measurement {
        summary: json!({
            "schema": "baozi-assimp-observation/v1", "engine": "baozi", "status": "success",
            "stage": options.stage.name(), "io_mode": if options.io_mode == IoMode::File { "file" } else { "memory" },
            "fields": options.fields.name(), "normal_policy": if options.generate_missing_normals { "missing" } else { "preserve" },
            "scalar_bytes": scalar_bytes, "computation_scalar_bytes": null,
            "observation_scalar_bytes": 8, "output_scalar_bytes": 8,
            "computation_note": "Observation, copy and base-pose math use F64; native import/preparation have no single global arithmetic width",
            "stage_ns": stage_ns, "observation": observation.json()?,
            "output": output_bytes.map(|(logical, capacity)| json!({"logical_bytes": logical, "capacity_bytes": capacity})),
            "uv_convention": "source", "import_work": import_work,
            "import_budget_enforced": true,
        }),
        output,
    })
}

// Keep the public preparation result local to this endpoint phase.
fn prepare_scene(scene: &mut ValidatedScene, generate_missing_normals: bool) -> Result<()> {
    let report = prepare_scene_triangles(
        scene,
        TrianglePreparationOptions {
            lowering: TriangleLowering::Preserve,
            normals: generate_missing_normals.then(NormalOptions::default),
            ..TrianglePreparationOptions::default()
        },
        PostProcessControl::default(),
    )?;
    drop(report);
    Ok(())
}

pub fn failure(error: &(dyn std::error::Error + 'static), options: Options) -> Value {
    let (phase, cause) = error
        .downcast_ref::<Failure>()
        .map_or(("setup", error), |failure| {
            (failure.phase, failure.source.as_ref())
        });
    let status = if cause.is::<Unsupported>() {
        "unsupported"
    } else if let Some(baozi::Error::Import(failure)) = cause.downcast_ref::<baozi::Error>() {
        if matches!(failure.cause(), baozi::ImportCause::UnsupportedFormat) {
            "unsupported"
        } else {
            "policy_rejected"
        }
    } else {
        "policy_rejected"
    };
    json!({"schema": "baozi-assimp-observation/v1", "engine": "baozi", "status": status,
        "stage": options.stage.name(), "io_mode": if options.io_mode == IoMode::File { "file" } else { "memory" },
        "fields": options.fields.name(), "normal_policy": if options.generate_missing_normals { "missing" } else { "preserve" },
        "stage_ns": null, "observation": null, "output": null, "failure_stage": phase, "diagnostic": error.to_string()})
}

fn source_width(scene: &ValidatedScene, fields: Fields) -> Result<usize> {
    uniform_width(
        scene
            .meshes()
            .flat_map(|mesh| mesh.primitives())
            .map(|primitive| {
                let reader = DrawReader::new(primitive, fields)?;
                reader.check_fields(true)?;
                uniform_width(
                    std::iter::once(reader.source_data()?)
                        .chain(
                            [reader.normal.as_ref(), reader.uv.as_ref()]
                                .into_iter()
                                .flatten()
                                .map(|attribute| attribute.data()),
                        )
                        .map(DrawReader::source_scalar_bytes),
                )
            }),
    )
}

fn uniform_width(widths: impl IntoIterator<Item = Result<usize>>) -> Result<usize> {
    let mut width = None;
    for current in widths {
        let current = current?;
        if width.is_some_and(|width| width != current) {
            return Err(Unsupported("mixed source widths need a distinct comparison lane").into());
        }
        width = Some(current);
    }
    width.ok_or_else(|| Unsupported("empty geometry has no scalar lane").into())
}

fn numeric<const N: usize>(element: AttributeElement<'_>) -> Result<[f64; N]> {
    super::buffers::numeric(element)
}

struct DrawReader<'scene> {
    topology: TopologyKind,
    count: usize,
    indices: Option<&'scene [u32]>,
    fields: Fields,
    position: Option<AttributeRef<'scene>>,
    normal: Option<AttributeRef<'scene>>,
    uv: Option<AttributeRef<'scene>>,
    ambiguous: bool,
}

impl<'scene> DrawReader<'scene> {
    fn new(primitive: PrimitiveRef<'scene>, fields: Fields) -> Result<Self> {
        let topology = primitive.topology();
        if !matches!(topology, TopologyKind::TriangleList | TopologyKind::Points) {
            return Err(Unsupported("comparison admits only triangle lists and points").into());
        }
        let mut reader = Self {
            topology,
            count: primitive.corner_count() as usize,
            indices: primitive.indices(),
            fields,
            position: None,
            normal: None,
            uv: None,
            ambiguous: false,
        };
        for attribute in primitive.attributes() {
            match attribute.semantic() {
                AttributeSemanticRef::Position if attribute.domain() == AttributeDomain::Vertex => {
                    reader.position = Some(attribute);
                    if fields == Fields::Position {
                        break;
                    }
                }
                AttributeSemanticRef::Normal if fields != Fields::Position => {
                    reader.ambiguous |= reader.normal.replace(attribute).is_some();
                }
                AttributeSemanticRef::Texcoord(0) if fields == Fields::PositionNormalUv0 => {
                    reader.ambiguous |= reader.uv.replace(attribute).is_some();
                }
                _ => {}
            }
        }
        Ok(reader)
    }

    fn source_data(&self) -> Result<AttributeData<'scene>> {
        Ok(self
            .position
            .as_ref()
            .ok_or(Unsupported("missing vertex positions"))?
            .data())
    }

    fn element(
        &self,
        attribute: &AttributeRef<'scene>,
        corner: usize,
    ) -> Option<AttributeElement<'scene>> {
        if corner >= self.count {
            return None;
        }
        let index = match attribute.domain() {
            AttributeDomain::Vertex => self.indices.map_or(Some(corner), |indices| {
                indices.get(corner).map(|&index| index as usize)
            })?,
            AttributeDomain::Corner => corner,
            AttributeDomain::Face => corner / self.corners_per_face(),
        };
        attribute.element(index)
    }

    fn corners_per_face(&self) -> usize {
        match self.topology {
            TopologyKind::TriangleList => 3,
            TopologyKind::Points => 1,
            _ => unreachable!("comparison admits only triangle lists and points"),
        }
    }

    fn source_scalar_bytes(data: AttributeData<'_>) -> Result<usize> {
        match data {
            AttributeData::DenseF32 { .. } | AttributeData::SparseF32 { .. } => Ok(4),
            AttributeData::DenseF64 { .. } | AttributeData::SparseF64 { .. } => Ok(8),
            _ => Err(Unsupported("selected source field has nonfloating scalars").into()),
        }
    }

    fn check_fields(&self, allow_missing: bool) -> Result<()> {
        if self.ambiguous {
            return Err(Unsupported("ambiguous simultaneous field domains").into());
        }
        if !allow_missing
            && ((self.fields != Fields::Position && self.normal.is_none())
                || (self.fields == Fields::PositionNormalUv0 && self.uv.is_none()))
        {
            return Err(Unsupported("requested field is missing").into());
        }
        Ok(())
    }

    fn visit(
        &self,
        allow_missing: bool,
        mut visit: impl FnMut([f64; 3], Option<[f64; 3]>, Option<[f64; 2]>) -> Result<()>,
    ) -> Result<()> {
        self.check_fields(allow_missing)?;
        for index in 0..self.count {
            let position = numeric(
                self.position
                    .as_ref()
                    .and_then(|attribute| self.element(attribute, index))
                    .ok_or(Unsupported("position tuple is missing"))?,
            )?;
            let normal = self
                .normal
                .as_ref()
                .map(|attribute| {
                    numeric(
                        self.element(attribute, index)
                            .ok_or(Unsupported("normal tuple is missing"))?,
                    )
                })
                .transpose()?;
            let uv = self
                .uv
                .as_ref()
                .map(|attribute| {
                    numeric(
                        self.element(attribute, index)
                            .ok_or(Unsupported("UV tuple is missing"))?,
                    )
                })
                .transpose()?;
            visit(position, normal, uv)?;
        }
        Ok(())
    }
}

fn visit_draw(
    primitive: PrimitiveRef<'_>,
    fields: Fields,
    allow_missing: bool,
    visit: impl FnMut([f64; 3], Option<[f64; 3]>, Option<[f64; 2]>) -> Result<()>,
) -> Result<()> {
    DrawReader::new(primitive, fields)?.visit(allow_missing, visit)
}

fn copy_selected_stream<const N: usize>(
    reader: &DrawReader<'_>,
    attribute: &AttributeRef<'_>,
    data: AttributeData<'_>,
    output: &mut Vec<[f64; N]>,
    missing: &'static str,
) -> Result<()> {
    if reader.count == 0 {
        return Ok(());
    }
    match data {
        AttributeData::DenseF32 { lanes, values } if usize::from(lanes) == N => {
            copy_dense_stream(reader, attribute.domain(), values, output, f64::from);
        }
        AttributeData::DenseF64 { lanes, values } if usize::from(lanes) == N => {
            copy_dense_stream(reader, attribute.domain(), values, output, |value| value);
        }
        _ => {
            for index in 0..reader.count {
                output.push(numeric(
                    reader
                        .element(attribute, index)
                        .ok_or(Unsupported(missing))?,
                )?);
            }
        }
    }
    Ok(())
}

fn copy_dense_stream<T: Copy, const N: usize>(
    reader: &DrawReader<'_>,
    domain: AttributeDomain,
    values: &[T],
    output: &mut Vec<[f64; N]>,
    convert: impl Fn(T) -> f64,
) {
    // Published descriptors guarantee whole tuples and source-domain cardinality.
    let (values, _) = values.as_chunks::<N>();
    let convert_tuple = |value: &[T; N]| value.map(&convert);
    match domain {
        AttributeDomain::Vertex => match reader.indices {
            Some(indices) => {
                output.extend(
                    indices
                        .iter()
                        .map(|&index| convert_tuple(&values[index as usize])),
                );
            }
            None => output.extend(values.iter().map(convert_tuple)),
        },
        AttributeDomain::Corner => output.extend(values.iter().map(convert_tuple)),
        AttributeDomain::Face => {
            let corners = reader.corners_per_face();
            output.extend(
                values
                    .iter()
                    .flat_map(|value| std::iter::repeat_n(convert_tuple(value), corners)),
            );
        }
    }
}

fn extract(scene: &ValidatedScene, fields: Fields) -> Result<Output> {
    let mut draws = Vec::new();
    draws.try_reserve_exact(scene.primitive_count())?;
    // A single mesh needs no identity lookup; multiple meshes retain their opaque public IDs.
    let mut first_draw = (scene.mesh_count() > 1).then(HashMap::new);
    if let Some(first_draw) = &mut first_draw {
        first_draw.try_reserve(scene.mesh_count())?;
    }
    for mesh in scene.meshes() {
        if let Some(first_draw) = &mut first_draw {
            first_draw.insert(mesh.id(), draws.len()..draws.len() + mesh.primitive_count());
        }
        for primitive in mesh.primitives() {
            let reader = DrawReader::new(primitive, fields)?;
            let count = reader.count;
            let position = reader
                .position
                .as_ref()
                .ok_or(Unsupported("position tuple is missing"))?;
            let position_data = reader.source_data()?;
            let mut draw = Draw {
                topology: reader.topology,
                source_scalar_bytes: DrawReader::source_scalar_bytes(position_data)?,
                positions: reserved(count)?,
                normals: (fields != Fields::Position)
                    .then(|| reserved(count))
                    .transpose()?,
                uv0: (fields == Fields::PositionNormalUv0)
                    .then(|| reserved(count))
                    .transpose()?,
            };
            reader.check_fields(false)?;
            copy_selected_stream(
                &reader,
                position,
                position_data,
                &mut draw.positions,
                "position tuple is missing",
            )?;
            if let Some(values) = &mut draw.normals {
                let normal = reader.normal.as_ref().ok_or("missing selected normal")?;
                copy_selected_stream(
                    &reader,
                    normal,
                    normal.data(),
                    values,
                    "normal tuple is missing",
                )?;
            }
            if let Some(values) = &mut draw.uv0 {
                let uv = reader.uv.as_ref().ok_or("missing selected UV")?;
                copy_selected_stream(&reader, uv, uv.data(), values, "UV tuple is missing")?;
            }
            draws.push(draw);
        }
    }
    let mut placements = Vec::new();
    let placement_count = if let Some(first_draw) = &first_draw {
        scene
            .mesh_instances()
            .map(|instance| first_draw[&instance.mesh().id()].len())
            .sum()
    } else {
        draws.len() * scene.mesh_instance_count()
    };
    placements.try_reserve_exact(placement_count)?;
    visit_placements(scene, |instance, world| {
        let range = first_draw.as_ref().map_or_else(
            || 0..draws.len(),
            |first_draw| first_draw[&instance.mesh().id()].clone(),
        );
        for draw in range {
            placements.push(Placement { draw, world });
        }
    })?;
    Ok(Output { draws, placements })
}

fn visit_placements(
    scene: &ValidatedScene,
    mut visit: impl FnMut(MeshInstanceRef<'_>, [[f64; 4]; 4]),
) -> std::result::Result<(), SpatialQueryError> {
    let limits = SpatialQueryLimits::new(200_000_000, 256 << 20);
    let mut instances = scene.mesh_instances();
    if instances.len() == 1 {
        let instance = instances.next().expect("one validated placement");
        visit(
            instance,
            instance.node().base_pose_world_transform(limits, None)?,
        );
        return Ok(());
    }
    let nodes = scene.node_count();
    if instances.len() <= nodes
        && (scene.root_count() == nodes
            || instances
                .clone()
                .all(|instance| instance.node().parent().is_none()))
    {
        for instance in instances {
            visit(
                instance,
                instance.node().authored_transform().local_columns_f64(),
            );
        }
    } else if instances.len() < nodes
        && let Some(work) = placement_path_work(instances.clone(), nodes as u64, limits.max_work())
    {
        // Core charges one unit per path node, so the preflight admits the sum for all calls.
        // Each query releases its path storage before the next one starts.
        let path_limits = SpatialQueryLimits::new(work, limits.max_bytes());
        for instance in instances {
            visit(
                instance,
                instance
                    .node()
                    .base_pose_world_transform(path_limits, None)?,
            );
        }
    } else {
        // Reuse each composed transform when walking a hierarchy or revisiting many nodes.
        let transforms = scene.base_pose_world_transforms(limits, None)?;
        for instance in instances {
            visit(instance, transforms.node_transform(instance.node().id())?);
        }
    }
    Ok(())
}

fn placement_path_work<'scene>(
    instances: impl Iterator<Item = MeshInstanceRef<'scene>>,
    node_count: u64,
    work_limit: u64,
) -> Option<u64> {
    // With child edges, Core charges one initialization and one evaluation per table node.
    // Reserve the table's work for a fallback. The path scan and queries each cost one unit
    // per path node, so together they must cost less than the table to take the sparse path.
    let table_work = 2 * node_count;
    let max_work = (node_count - 1).min(work_limit.saturating_sub(table_work));
    let mut work = 0;
    for instance in instances {
        let mut node = Some(instance.node());
        while let Some(ancestor) = node {
            if work == max_work {
                return None;
            }
            work += 1;
            node = ancestor.parent();
        }
    }
    Some(work)
}

fn reserved<T>(count: usize) -> Result<Vec<T>> {
    let mut values = Vec::new();
    values.try_reserve_exact(count)?;
    Ok(values)
}

#[derive(Default)]
struct Bounds<const N: usize>(Option<[[f64; N]; 2]>);

impl<const N: usize> Bounds<N> {
    fn add(&mut self, value: [f64; N]) {
        let bounds = self.0.get_or_insert([value, value]);
        for (lane, value) in value.into_iter().enumerate() {
            bounds[0][lane] = bounds[0][lane].min(value);
            bounds[1][lane] = bounds[1][lane].max(value);
        }
    }
}

#[derive(Default)]
struct Observation {
    draws: usize,
    placements: usize,
    tuples: usize,
    bounds: Bounds<3>,
    normal_bounds: Bounds<3>,
    uv0_bounds: Bounds<2>,
    area: f64,
    translation_x_sum: f64,
    triangle: [[f64; 3]; 3],
}

impl Observation {
    fn vertex(
        &mut self,
        ordinal: usize,
        triangles: bool,
        position: [f64; 3],
        normal: Option<[f64; 3]>,
        uv: Option<[f64; 2]>,
    ) {
        self.tuples += 1;
        self.bounds.add(position);
        if let Some(normal) = normal {
            self.normal_bounds.add(normal);
        }
        if let Some(uv) = uv {
            self.uv0_bounds.add(uv);
        }
        if triangles {
            self.triangle[ordinal % 3] = position;
            if ordinal % 3 == 2 {
                let [a, b, c] = self.triangle;
                let u = std::array::from_fn::<_, 3, _>(|i| b[i] - a[i]);
                let v = std::array::from_fn::<_, 3, _>(|i| c[i] - a[i]);
                let area = triangle_area(u, v);
                self.area += if area.is_finite() {
                    area
                } else {
                    rescaled_area(u, v)
                };
            }
        }
    }

    fn json(&self) -> Result<Value> {
        if !self.area.is_finite() || !self.translation_x_sum.is_finite() {
            return Err(Unsupported("area or placement translation sum is non-finite").into());
        }
        Ok(
            json!({"draws": self.draws, "placements": self.placements, "tuples": self.tuples,
            "bounds": self.bounds.0, "normal_bounds": self.normal_bounds.0, "uv0_bounds": self.uv0_bounds.0,
            "area": self.area, "translation_x_sum": self.translation_x_sum}),
        )
    }
}

fn triangle_area(u: [f64; 3], v: [f64; 3]) -> f64 {
    let determinant = |left_x: f64, right_y: f64, left_y: f64, right_x: f64| {
        let product = left_y * right_x;
        left_x.mul_add(right_y, -product) + (-left_y).mul_add(right_x, product)
    };
    let cross = [
        determinant(u[1], v[2], u[2], v[1]),
        determinant(u[2], v[0], u[0], v[2]),
        determinant(u[0], v[1], u[1], v[0]),
    ];
    cross[0].hypot(cross[1]).hypot(cross[2]) * 0.5
}

fn rescaled_area(u: [f64; 3], v: [f64; 3]) -> f64 {
    let power_of_two = |edge: [f64; 3]| {
        let magnitude = edge.into_iter().map(f64::abs).fold(0.0, f64::max);
        let exponent = magnitude.to_bits() & f64::INFINITY.to_bits();
        f64::from_bits(exponent.max(1 << 52))
    };
    let (su, sv) = (power_of_two(u), power_of_two(v));
    let (scaled_u, scaled_v) = (u.map(|x| x / su), v.map(|x| x / sv));
    if scaled_u.map(|x| x * su) != u || scaled_v.map(|x| x * sv) != v {
        return f64::NAN;
    }
    // Restore the smaller scale first so that a representable area can stay finite.
    (triangle_area(scaled_u, scaled_v) * su.min(sv)) * su.max(sv)
}

fn observe_scene(
    scene: &ValidatedScene,
    fields: Fields,
    allow_missing: bool,
) -> Result<Observation> {
    let mut observation = Observation::default();
    for primitive in scene.meshes().flat_map(|mesh| mesh.primitives()) {
        observation.draws += 1;
        let mut ordinal = 0;
        visit_draw(primitive, fields, allow_missing, |position, normal, uv| {
            observation.vertex(
                ordinal,
                primitive.topology() == TopologyKind::TriangleList,
                position,
                normal,
                uv,
            );
            ordinal += 1;
            Ok(())
        })?;
    }
    visit_placements(scene, |instance, world| {
        let count = instance.mesh().primitive_count();
        observation.placements += count;
        observation.translation_x_sum += world[3][0] * count as f64;
    })?;
    Ok(observation)
}

fn observe_output(output: &Output) -> Result<Observation> {
    let mut observation = Observation {
        draws: output.draws.len(),
        placements: output.placements.len(),
        ..Observation::default()
    };
    for draw in &output.draws {
        for (ordinal, &position) in draw.positions.iter().enumerate() {
            observation.vertex(
                ordinal,
                draw.topology == TopologyKind::TriangleList,
                position,
                draw.normals.as_ref().map(|values| values[ordinal]),
                draw.uv0.as_ref().map(|values| values[ordinal]),
            );
        }
    }
    for placement in &output.placements {
        if placement.draw >= output.draws.len() {
            return Err("invalid detached draw reference".into());
        }
        observation.translation_x_sum += placement.world[3][0];
    }
    Ok(observation)
}

impl Output {
    fn bytes(&self) -> (usize, usize) {
        let mut logical = self.placements.len() * (size_of::<[[f64; 4]; 4]>() + size_of::<usize>());
        let mut capacity = self.placements.capacity() * size_of::<Placement>()
            + self.draws.capacity() * size_of::<Draw>();
        for draw in &self.draws {
            logical += draw.positions.len() * size_of::<[f64; 3]>();
            capacity += draw.positions.capacity() * size_of::<[f64; 3]>();
            if let Some(values) = &draw.normals {
                logical += values.len() * size_of::<[f64; 3]>();
                capacity += values.capacity() * size_of::<[f64; 3]>();
            }
            if let Some(values) = &draw.uv0 {
                logical += values.len() * size_of::<[f64; 2]>();
                capacity += values.capacity() * size_of::<[f64; 2]>();
            }
        }
        (logical, capacity)
    }
}

#[cfg(test)]
mod reader_adoption_tests {
    use super::*;
    use baozi_import::authoring::{
        AttributeSemantic, AuthoringRange, GeometryAttributeAuthoring,
        GeometryLogicalMeshAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
        Presence, SceneAuthoringBatch,
    };
    use baozi_import::{
        CompiledOptions, DetectionOutcome, DetectionResult, DetectionScope, Format,
        FormatDescriptor, NoFormatOptions, OptionCompileError, ParseContext, ParseResult, Probe,
        ReadConfidence, ReadHint, RegistryBuildScope,
    };

    struct ReaderFixture {
        empty: bool,
        normal_domains: usize,
        uv_lanes: u8,
        streams: Option<StreamFixture>,
    }

    #[derive(Clone, Copy)]
    enum StreamFixture {
        Dense,
        Sparse,
        Defaults,
        Points,
        Empty { normal_domains: usize, uv_lanes: u8 },
    }

    impl Format for ReaderFixture {
        type Options = NoFormatOptions;

        fn compile_defaults(
            &self,
            scope: &mut RegistryBuildScope<'_>,
        ) -> std::result::Result<CompiledOptions<Self::Options>, OptionCompileError> {
            NoFormatOptions::compile_defaults(scope)
        }

        fn descriptor(&self) -> FormatDescriptor {
            FormatDescriptor::builder(
                baozi::FormatId::new("org.baozi.test.reader-adoption").unwrap(),
                "Bound reader consumer fixture",
            )
            .extensions(["reader"])
            .encoding(baozi::FormatEncoding::Binary)
            .capabilities([(
                baozi::FormatCapability::Geometry,
                baozi::CapabilityStatus::Supported,
            )])
            .build()
            .unwrap()
        }

        fn detect(
            &self,
            _: &Probe<'_>,
            _: &ReadHint,
            _: &mut DetectionScope<'_, '_>,
        ) -> DetectionResult<DetectionOutcome> {
            Ok(DetectionOutcome::Match(ReadConfidence::Certain))
        }

        fn parse(&self, _: &Self::Options, scope: &mut ParseContext<'_, '_>) -> ParseResult<()> {
            if let Some(streams) = self.streams {
                return submit_streams(scope, streams);
            }
            let positions = [
                1.0,
                -0.0,
                0.0,
                f64::from_bits(0x3ff0_0000_0040_0000),
                0.0,
                0.0,
                1.0,
                1.0,
                0.0,
            ];
            let normals = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
            let uvs = [0.0, -0.0, 1.0, 0.0, 0.0, 1.0];
            let mut attributes = Vec::new();
            if !self.empty {
                attributes.push(GeometryAttributeAuthoring::f64(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    &positions,
                ));
            }
            for domain in [AttributeDomain::Vertex, AttributeDomain::Corner]
                .into_iter()
                .take(self.normal_domains)
            {
                attributes.push(GeometryAttributeAuthoring::f32(
                    AttributeSemantic::Normal,
                    domain,
                    3,
                    if self.empty { &[] } else { &normals },
                    Presence::Absent,
                ));
            }
            if self.uv_lanes != 0 {
                let count = if self.empty {
                    0
                } else {
                    3 * usize::from(self.uv_lanes)
                };
                attributes.push(GeometryAttributeAuthoring::f32(
                    AttributeSemantic::Texcoord(0),
                    AttributeDomain::Vertex,
                    self.uv_lanes,
                    &uvs[..count],
                    Presence::Absent,
                ));
            }
            let primitives = [GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleList,
                Presence::Absent,
                baozi::MaterialAssignment::Unspecified,
                AuthoringRange::new(0, attributes.len() as u32),
            )];
            let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
            scope.submit(
                SceneAuthoringBatch::from_nodes(Presence::Present(&[]), &[]).with_geometry(
                    &meshes,
                    &primitives,
                    &mut attributes,
                    &[],
                ),
            )
        }
    }

    fn scene(empty: bool, normal_domains: usize, uv_lanes: u8) -> Result<ValidatedScene> {
        import_reader(ReaderFixture {
            empty,
            normal_domains,
            uv_lanes,
            streams: None,
        })
    }

    fn import_reader(fixture: ReaderFixture) -> Result<ValidatedScene> {
        let mut builder = Importer::builder();
        builder.register(fixture)?;
        Ok(builder
            .build()?
            .read_bytes("fields.reader", b"reader")?
            .into_parts()
            .0)
    }

    fn submit_streams(scope: &mut ParseContext<'_, '_>, fixture: StreamFixture) -> ParseResult<()> {
        let wide = f64::from_bits(0x3ff0_0000_0040_0000);
        let positions = [
            1.0,
            -0.0,
            0.0,
            wide,
            0.0,
            0.0,
            1.0,
            1.0,
            f64::from_bits(1),
            99.0,
            99.0,
            99.0,
        ];
        let position_default = [1.0, 1.0, f64::from_bits(1)];
        let normals = [
            0.0,
            -0.0,
            1.0,
            0.0,
            1.0,
            f64::from_bits(1),
            1.0,
            0.0,
            -0.0,
            0.0,
            0.0,
            -1.0,
            0.0,
            -1.0,
            0.0,
            -1.0,
            0.0,
            0.0,
        ];
        let narrow_normals = [0.0, -0.0, 1.0, f32::from_bits(1), 1.0, -0.0];
        let normal_default = [f32::from_bits(1), -0.0, 1.0];
        let uvs = [
            0.0, -0.0, 1.0, 0.0, 0.5, 0.25, wide, 0.5, -0.0, 1.0, 1.0, wide,
        ];
        let sparse_uvs = [0.0, -0.0, 0.5, 0.25, wide, 0.5, 1.0, wide];
        let uv_default = [f64::from_bits(0x3fd0_0000_0000_0001), -0.0];
        let indices = [2, 0, 2, 1, 2, 0];
        let mut attributes = Vec::new();
        match fixture {
            StreamFixture::Empty {
                normal_domains,
                uv_lanes,
            } => {
                attributes.push(GeometryAttributeAuthoring::f64(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    &[],
                ));
                for domain in [AttributeDomain::Vertex, AttributeDomain::Face]
                    .into_iter()
                    .take(normal_domains)
                {
                    attributes.push(GeometryAttributeAuthoring::f64(
                        AttributeSemantic::Normal,
                        domain,
                        3,
                        &[],
                    ));
                }
                if uv_lanes != 0 {
                    attributes.push(GeometryAttributeAuthoring::f64(
                        AttributeSemantic::Texcoord(0),
                        AttributeDomain::Corner,
                        uv_lanes,
                        &[],
                    ));
                }
            }
            StreamFixture::Dense | StreamFixture::Points => {
                attributes.extend([
                    GeometryAttributeAuthoring::f64(
                        AttributeSemantic::Position,
                        AttributeDomain::Vertex,
                        3,
                        &positions,
                    ),
                    GeometryAttributeAuthoring::f64(
                        AttributeSemantic::Normal,
                        AttributeDomain::Face,
                        3,
                        if matches!(fixture, StreamFixture::Points) {
                            &normals
                        } else {
                            &normals[..6]
                        },
                    ),
                    GeometryAttributeAuthoring::f64(
                        AttributeSemantic::Texcoord(0),
                        AttributeDomain::Corner,
                        2,
                        &uvs,
                    ),
                ]);
            }
            StreamFixture::Sparse => {
                attributes.extend([
                    GeometryAttributeAuthoring::sparse_f64(
                        AttributeSemantic::Position,
                        AttributeDomain::Vertex,
                        3,
                        4,
                        &[0, 1],
                        &positions[..6],
                        &position_default,
                    ),
                    GeometryAttributeAuthoring::f32(
                        AttributeSemantic::Normal,
                        AttributeDomain::Face,
                        3,
                        &narrow_normals,
                        Presence::Absent,
                    ),
                    GeometryAttributeAuthoring::sparse_f64(
                        AttributeSemantic::Texcoord(0),
                        AttributeDomain::Corner,
                        2,
                        6,
                        &[0, 2, 3, 5],
                        &sparse_uvs,
                        &uv_default,
                    ),
                ]);
            }
            StreamFixture::Defaults => {
                attributes.extend([
                    GeometryAttributeAuthoring::sparse_f64(
                        AttributeSemantic::Position,
                        AttributeDomain::Vertex,
                        3,
                        4,
                        &[],
                        &[],
                        &positions[..3],
                    ),
                    GeometryAttributeAuthoring::sparse_f32(
                        AttributeSemantic::Normal,
                        AttributeDomain::Face,
                        3,
                        2,
                        &[],
                        &[],
                        &normal_default,
                    ),
                    GeometryAttributeAuthoring::sparse_f64(
                        AttributeSemantic::Texcoord(0),
                        AttributeDomain::Corner,
                        2,
                        6,
                        &[],
                        &[],
                        &uv_default,
                    ),
                ]);
            }
        }
        let primitives = [GeometryPrimitiveAuthoring::new(
            if matches!(fixture, StreamFixture::Points) {
                GeometryTopologyAuthoring::Points
            } else {
                GeometryTopologyAuthoring::TriangleList
            },
            Presence::Present(if matches!(fixture, StreamFixture::Empty { .. }) {
                &[]
            } else {
                &indices
            }),
            baozi::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, attributes.len() as u32),
        )];
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
        scope.submit(
            SceneAuthoringBatch::from_nodes(Presence::Present(&[]), &[]).with_geometry(
                &meshes,
                &primitives,
                &mut attributes,
                &[],
            ),
        )
    }

    fn stream_scene(streams: StreamFixture) -> Result<ValidatedScene> {
        import_reader(ReaderFixture {
            empty: false,
            normal_domains: 0,
            uv_lanes: 0,
            streams: Some(streams),
        })
    }

    fn assert_field_bits<const N: usize>(actual: &[[f64; N]], expected: &[[f64; N]]) {
        assert_eq!(actual.len(), expected.len());
        for (actual, expected) in actual.iter().zip(expected) {
            assert_eq!(actual.map(f64::to_bits), expected.map(f64::to_bits));
        }
    }

    #[cfg(feature = "allocation-metrics")]
    #[test]
    fn root_placements_write_exact_matrices_without_a_world_table() -> Result<()> {
        let scene = Importer::new()?
            .read_bytes(
                "placements.gltf",
                br#"{
                    "asset":{"version":"2.0"},
                    "buffers":[{
                        "uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA",
                        "byteLength":36
                    }],
                    "bufferViews":[{"buffer":0,"byteLength":36}],
                    "accessors":[{
                        "bufferView":0,"componentType":5126,"count":3,"type":"VEC3",
                        "min":[0,0,0],"max":[1,1,0]
                    }],
                    "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
                    "nodes":[{"mesh":0,"translation":[1,2,3]},{"mesh":0,"scale":[2,3,4]}],
                    "scenes":[{"nodes":[1,0]}],"scene":0
                }"#,
            )?
            .into_parts()
            .0;
        let table = scene.base_pose_world_transforms(SpatialQueryLimits::new(2, 256), None)?;
        assert_eq!(table.allocated_bytes(), 256);
        let allocations = allocation_counter::measure(|| {
            let mut expected = scene.mesh_instances();
            visit_placements(&scene, |instance, world| {
                assert_eq!(instance.id(), expected.next().unwrap().id());
                assert_field_bits(&world, &table.node_transform(instance.node().id()).unwrap());
            })
            .unwrap();
            assert_eq!(expected.len(), 0);
        });
        assert_eq!(allocations.count_total, 0);
        Ok(())
    }

    #[test]
    fn one_placement_ignores_an_unrelated_unrepresentable_branch() -> Result<()> {
        let mut nodes = vec![json!({"mesh": 0, "translation": [1, 2, 3]})];
        let scale = [2.0_f64.powi(120); 3];
        for next in 2..=10 {
            let mut node = json!({"scale": scale});
            if next < 10 {
                node["children"] = json!([next]);
            }
            nodes.push(node);
        }
        let source = serde_json::to_vec(&json!({
            "asset": {"version": "2.0"},
            "buffers": [{
                "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA",
                "byteLength": 36
            }],
            "bufferViews": [{"buffer": 0, "byteLength": 36}],
            "accessors": [{
                "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                "min": [0, 0, 0], "max": [1, 1, 0]
            }],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
            "nodes": nodes,
            "scenes": [{"nodes": [0, 1]}], "scene": 0
        }))?;
        let scene = Importer::new()?
            .read_bytes("placements.gltf", &source)?
            .into_parts()
            .0;
        assert!(matches!(
            scene.base_pose_world_transforms(SpatialQueryLimits::new(100, 4096), None),
            Err(SpatialQueryError::TransformNumeric { .. })
        ));
        let output = extract(&scene, Fields::Position)?;
        assert_eq!(output.placements.len(), 1);
        assert_eq!(output.placements[0].world[3], [1.0, 2.0, 3.0, 1.0]);
        assert_eq!(output.draws[0].positions.len(), 3);
        Ok(())
    }

    #[test]
    fn source_width_checks_selected_dense_sparse_and_default_fields() -> Result<()> {
        for fixture in [
            StreamFixture::Dense,
            StreamFixture::Sparse,
            StreamFixture::Defaults,
        ] {
            let scene = stream_scene(fixture)?;
            assert_eq!(source_width(&scene, Fields::Position)?, 8);
            for fields in [Fields::PositionNormal, Fields::PositionNormalUv0] {
                if matches!(fixture, StreamFixture::Dense) {
                    assert_eq!(source_width(&scene, fields)?, 8);
                } else {
                    assert_eq!(
                        source_width(&scene, fields).unwrap_err().to_string(),
                        "mixed source widths need a distinct comparison lane",
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn mapped_dense_sparse_and_default_fields_keep_every_detached_tuple_bit() -> Result<()> {
        let wide = f64::from_bits(0x3ff0_0000_0040_0000);
        let tiny = f64::from_bits(1);
        let p0 = [1.0, -0.0, 0.0];
        let p1 = [wide, 0.0, 0.0];
        let p2 = [1.0, 1.0, tiny];
        let n0 = [0.0, -0.0, 1.0];
        let n1 = [0.0, 1.0, tiny];
        let uv_default = [f64::from_bits(0x3fd0_0000_0000_0001), -0.0];
        for fixture in [
            StreamFixture::Dense,
            StreamFixture::Sparse,
            StreamFixture::Defaults,
            StreamFixture::Points,
        ] {
            let scene = stream_scene(fixture)?;
            let output = extract(&scene, Fields::PositionNormalUv0)?;
            drop(scene);
            assert_eq!(output.draws.len(), 1);
            assert!(output.placements.is_empty());
            let draw = &output.draws[0];
            assert_eq!(draw.source_scalar_bytes, 8);
            assert_eq!(
                draw.topology,
                if matches!(fixture, StreamFixture::Points) {
                    TopologyKind::Points
                } else {
                    TopologyKind::TriangleList
                }
            );
            assert_field_bits(
                &draw.positions,
                &if matches!(fixture, StreamFixture::Defaults) {
                    [p0; 6]
                } else {
                    [p2, p0, p2, p1, p2, p0]
                },
            );
            let normals = match fixture {
                StreamFixture::Dense => [n0, n0, n0, n1, n1, n1],
                StreamFixture::Sparse => {
                    let n1 = [f64::from(f32::from_bits(1)), 1.0, -0.0];
                    [n0, n0, n0, n1, n1, n1]
                }
                StreamFixture::Defaults => [[f64::from(f32::from_bits(1)), -0.0, 1.0]; 6],
                StreamFixture::Points => [
                    n0,
                    n1,
                    [1.0, 0.0, -0.0],
                    [0.0, 0.0, -1.0],
                    [0.0, -1.0, 0.0],
                    [-1.0, 0.0, 0.0],
                ],
                StreamFixture::Empty { .. } => unreachable!(),
            };
            let uvs = match fixture {
                StreamFixture::Sparse => [
                    [0.0, -0.0],
                    uv_default,
                    [0.5, 0.25],
                    [wide, 0.5],
                    uv_default,
                    [1.0, wide],
                ],
                StreamFixture::Defaults => [uv_default; 6],
                _ => [
                    [0.0, -0.0],
                    [1.0, 0.0],
                    [0.5, 0.25],
                    [wide, 0.5],
                    [-0.0, 1.0],
                    [1.0, wide],
                ],
            };
            assert_field_bits(draw.normals.as_deref().unwrap(), &normals);
            assert_field_bits(draw.uv0.as_deref().unwrap(), &uvs);
        }
        Ok(())
    }

    #[test]
    fn empty_extraction_checks_field_policy_but_defers_numeric_width() -> Result<()> {
        for (normal_domains, uv_lanes, expected_error) in [
            (1, 1, None),
            (2, 0, Some("ambiguous simultaneous field domains")),
            (0, 0, Some("requested field is missing")),
        ] {
            let scene = stream_scene(StreamFixture::Empty {
                normal_domains,
                uv_lanes,
            })?;
            let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
            let visit = visit_draw(primitive, Fields::PositionNormalUv0, false, |_, _, _| {
                panic!("empty draw")
            });
            let output = extract(&scene, Fields::PositionNormalUv0);
            if let Some(expected) = expected_error {
                assert_eq!(visit.unwrap_err().to_string(), expected);
                assert_eq!(output.unwrap_err().to_string(), expected);
            } else {
                visit?;
                let output = output?;
                drop(scene);
                assert!(output.draws[0].positions.is_empty());
                assert!(output.draws[0].normals.as_ref().unwrap().is_empty());
                assert!(output.draws[0].uv0.as_ref().unwrap().is_empty());
            }
        }
        Ok(())
    }

    #[test]
    fn empty_draw_does_not_eagerly_require_positions_but_keeps_optional_field_policy() -> Result<()>
    {
        let scene = scene(true, 0, 0)?;
        let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
        visit_draw(primitive, Fields::Position, false, |_, _, _| {
            panic!("empty draw")
        })?;
        visit_draw(primitive, Fields::PositionNormalUv0, true, |_, _, _| {
            panic!("empty draw")
        })?;
        let error = visit_draw(primitive, Fields::PositionNormalUv0, false, |_, _, _| {
            panic!("missing fields")
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "requested field is missing");
        Ok(())
    }

    #[test]
    fn normal_domain_ambiguity_still_precedes_missing_uv_and_tuple_reads() -> Result<()> {
        let scene = scene(false, 2, 0)?;
        let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
        for allow_missing in [false, true] {
            let error = visit_draw(
                primitive,
                Fields::PositionNormalUv0,
                allow_missing,
                |_, _, _| panic!("ambiguity must precede visit"),
            )
            .unwrap_err();
            assert_eq!(error.to_string(), "ambiguous simultaneous field domains");
        }
        let mut visits = 0;
        visit_draw(primitive, Fields::Position, false, |_, normal, uv| {
            assert!(normal.is_none() && uv.is_none());
            visits += 1;
            Ok(())
        })?;
        assert_eq!(visits, 3);
        Ok(())
    }

    #[test]
    fn wrong_uv_width_is_a_tuple_error_and_unselected_uv_remains_unread() -> Result<()> {
        let scene = scene(false, 1, 1)?;
        let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
        let error = visit_draw(primitive, Fields::PositionNormalUv0, false, |_, _, _| {
            panic!("invalid UV must precede visit")
        })
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "application field requires floating scalars with the expected width"
        );
        let mut visits = 0;
        visit_draw(primitive, Fields::PositionNormal, false, |_, normal, uv| {
            assert_eq!(normal, Some([0.0, 0.0, 1.0]));
            assert!(uv.is_none());
            visits += 1;
            Ok(())
        })?;
        assert_eq!(visits, 3);
        let error = extract(&scene, Fields::PositionNormalUv0).unwrap_err();
        assert_eq!(
            error.to_string(),
            "application field requires floating scalars with the expected width"
        );
        let output = extract(&scene, Fields::PositionNormal)?;
        assert!(output.draws[0].uv0.is_none());
        Ok(())
    }

    #[test]
    fn visitor_error_stops_in_order_and_detached_payload_keeps_literal_bits() -> Result<()> {
        let scene = scene(false, 1, 2)?;
        let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
        let mut positions = Vec::new();
        let error = visit_draw(
            primitive,
            Fields::PositionNormalUv0,
            false,
            |position, normal, uv| {
                assert_eq!(normal, Some([0.0, 0.0, 1.0]));
                positions.push(position.map(f64::to_bits));
                assert_eq!(
                    uv,
                    Some(if positions.len() == 1 {
                        [0.0, -0.0]
                    } else {
                        [1.0, 0.0]
                    })
                );
                if positions.len() == 2 {
                    return Err("visitor stopped at tuple one".into());
                }
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "visitor stopped at tuple one");
        assert_eq!(
            positions,
            [
                [1.0_f64.to_bits(), (-0.0_f64).to_bits(), 0.0_f64.to_bits()],
                [0x3ff0_0000_0040_0000, 0.0_f64.to_bits(), 0.0_f64.to_bits()],
            ]
        );
        let output = extract(&scene, Fields::PositionNormalUv0)?;
        drop(scene);
        assert_eq!(output.draws.len(), 1);
        assert_eq!(
            output.draws[0].positions[1][0].to_bits(),
            0x3ff0_0000_0040_0000
        );
        assert_eq!(
            output.draws[0].positions[0][1].to_bits(),
            (-0.0_f64).to_bits()
        );
        assert_eq!(
            output.draws[0].normals.as_ref().unwrap(),
            &[[0.0, 0.0, 1.0]; 3]
        );
        assert_eq!(
            output.draws[0].uv0.as_ref().unwrap()[0].map(f64::to_bits),
            [0.0_f64.to_bits(), (-0.0_f64).to_bits()]
        );
        Ok(())
    }
}
