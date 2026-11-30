//! Fixed geometry-only comparison endpoints; the full asset workflow is independent.

use baozi::SharedBytes;
use std::{fmt, io::Read, ops::Range, path::Path, time::Instant};

use baozi::{
    AssetIo, AssetPath, FsAssetIo, ImportError, ImportLimits, Importer, MemoryAssetIo, Scene,
    import::ImportErrorKind,
    io::AssetHandle,
    postprocess::{GenerateNormals, NormalMode, Pipeline},
    scene::{AttributeDomain, Positions, Primitive, TexcoordChannel, TexcoordValues, TopologyKind},
};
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
    /// Positive protocol request field. The importer enforces structural limits.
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
    if options.max_work_units == 0 {
        return Err("max-work-units must be positive".into());
    }
    let source_path = AssetPath::new(source)?;
    let preload = (options.io_mode == IoMode::Memory)
        .then(|| preload_primary(root, &source_path))
        .transpose()?;

    let pipeline_started = (options.stage == Stage::Pipeline).then(Instant::now);
    let file_io = (options.io_mode == IoMode::File).then(|| FsAssetIo::new(root));
    let io: &dyn AssetIo = match &preload {
        Some(memory) => memory,
        None => file_io
            .as_ref()
            .expect("file mode has a filesystem backend"),
    };
    let importer = Importer::default().with_limits(ImportLimits::default());

    *phase = "import";
    let started = (options.stage == Stage::Import).then(Instant::now);
    let mut report = importer.read_asset(io, &source_path)?;
    let mut stage_time = started.map(|clock| clock.elapsed());

    *phase = if options.stage == Stage::Import {
        "observe"
    } else {
        "prepare"
    };
    require_profile(&report.scene)?;

    *phase = "observe";
    // Keep generated F32 normals out of the retained source-width check.
    let scalar_bytes = source_width(&report.scene, options.fields)?;
    if options.stage != Stage::Import {
        *phase = "prepare";
        let started = (options.stage == Stage::Prepare).then(Instant::now);
        prepare_scene(&mut report.scene, &source_path, options)?;
        stage_time = started.map(|clock| clock.elapsed());
    }

    let output = if matches!(options.stage, Stage::Extract | Stage::Pipeline) {
        *phase = "extract";
        let started = (options.stage == Stage::Extract).then(Instant::now);
        let output = extract(&report.scene, options.fields)?;
        stage_time = started.map(|clock| clock.elapsed());
        Some(output)
    } else {
        None
    };

    *phase = "observe";
    let observation = if let Some(output) = &output {
        drop((report, importer, file_io));
        if let Some(clock) = pipeline_started {
            stage_time = Some(clock.elapsed());
        }
        observe_output(output)?
    } else {
        observe_scene(
            &report.scene,
            options.fields,
            options.stage == Stage::Import,
        )?
    };
    let stage_ns = u64::try_from(stage_time.expect("requested endpoint was timed").as_nanos())?;
    let output_bytes = output.as_ref().map(Output::bytes);
    std::hint::black_box(&preload);

    Ok(Measurement {
        summary: json!({
            "schema": "baozi-assimp-observation/v1", "engine": "baozi", "status": "success",
            "stage": options.stage.name(), "io_mode": if options.io_mode == IoMode::File { "file" } else { "memory" },
            "fields": options.fields.name(), "normal_policy": if options.generate_missing_normals { "missing" } else { "preserve" },
            "scalar_bytes": scalar_bytes, "computation_scalar_bytes": null,
            "observation_scalar_bytes": 8, "output_scalar_bytes": 8,
            "computation_note": "Observation, detached output and world composition use F64; local transforms, native import and preparation use their own arithmetic",
            "stage_ns": stage_ns, "observation": observation.json()?,
            "output": output_bytes.map(|(logical, capacity)| json!({"logical_bytes": logical, "capacity_bytes": capacity})),
            "uv_convention": "source", "import_work": null,
            "max_work_units": options.max_work_units, "import_budget_enforced": false,
            "work_budget_note": "The requested work units are advisory; Baozi enforces its default structural ImportLimits",
        }),
        output,
    })
}

fn preload_primary(root: &Path, path: &AssetPath) -> Result<MemoryAssetIo> {
    let bytes = match FsAssetIo::new(root).open(path)? {
        AssetHandle::Bytes(bytes) => bytes,
        AssetHandle::Stream(mut stream) => {
            let mut bytes = Vec::new();
            stream.read_to_end(&mut bytes)?;
            SharedBytes::from(bytes)
        }
    };
    let mut memory = MemoryAssetIo::new();
    memory.insert(path.clone(), bytes);
    Ok(memory)
}

fn require_profile(scene: &Scene) -> Result<()> {
    if scene.mesh_instances.is_empty() || primitives(scene).next().is_none() {
        return Err(Unsupported("scene has no drawable geometry").into());
    }
    if !scene.animations.is_empty() {
        return Err(Unsupported("animation evaluation is outside the fixed geometry task").into());
    }
    if !scene.images.is_empty()
        || scene
            .materials
            .iter()
            .any(|material| !material.bindings.is_empty())
    {
        return Err(
            Unsupported("texture and image tasks require a separately matched case").into(),
        );
    }
    if !scene.skins.is_empty()
        || scene
            .meshes
            .iter()
            .any(|mesh| !mesh.morph_targets.is_empty())
        || primitives(scene).any(|primitive| primitive.influences.is_some())
    {
        return Err(
            Unsupported("skin and morph evaluation are outside the fixed geometry task").into(),
        );
    }
    Ok(())
}

fn require_source_topology(primitive: &Primitive) -> Result<()> {
    if !matches!(
        primitive.topology,
        TopologyKind::Triangles | TopologyKind::Points
    ) {
        return Err(
            Unsupported("comparison admits only authored triangle lists and points").into(),
        );
    }
    if primitive.corner_count() == 0 {
        return Err(Unsupported("empty primitive has no drawable geometry").into());
    }
    Ok(())
}

fn prepare_scene(scene: &mut Scene, path: &AssetPath, options: Options) -> Result<()> {
    let mut has_triangles = false;
    let mut generate_normals = false;
    for primitive in primitives(scene) {
        require_source_topology(primitive)?;
        let triangles = primitive.topology == TopologyKind::Triangles;
        has_triangles |= triangles;
        if options.fields != Fields::Position && primitive.normals.is_none() {
            generate_normals |= triangles && options.generate_missing_normals;
        }
    }
    if !has_triangles {
        if options.stage == Stage::Prepare {
            return Err(Unsupported("point-only cases have no preparation endpoint").into());
        }
        if options.fields != Fields::Position
            || !path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("ply"))
        {
            return Err(Unsupported(
                "the admitted point task is position-only PLY without preparation",
            )
            .into());
        }
        return Ok(());
    }
    let mut pipeline = Pipeline::new();
    if generate_normals {
        pipeline = pipeline.with(GenerateNormals::new(NormalMode::Smooth {
            max_angle_radians: 175.0_f32.to_radians(),
        }));
    }
    pipeline.run(scene)?;
    Ok(())
}

pub fn failure(error: &(dyn std::error::Error + 'static), options: Options) -> Value {
    let (phase, cause) = error
        .downcast_ref::<Failure>()
        .map_or(("setup", error), |failure| {
            (failure.phase, failure.source.as_ref())
        });
    let unsupported = cause.is::<Unsupported>()
        || cause
            .downcast_ref::<ImportError>()
            .is_some_and(|failure| matches!(failure.kind(), ImportErrorKind::UnknownFormat(_)));
    let status = if unsupported {
        "unsupported"
    } else {
        "policy_rejected"
    };
    json!({"schema": "baozi-assimp-observation/v1", "engine": "baozi", "status": status,
        "stage": options.stage.name(), "io_mode": if options.io_mode == IoMode::File { "file" } else { "memory" },
        "fields": options.fields.name(), "normal_policy": if options.generate_missing_normals { "missing" } else { "preserve" },
        "stage_ns": null, "observation": null, "output": null, "failure_stage": phase, "diagnostic": error.to_string()})
}

fn primitives(scene: &Scene) -> impl Iterator<Item = &Primitive> {
    scene.meshes.iter().flat_map(|mesh| &mesh.primitives)
}

fn position_width(positions: &Positions) -> Result<usize> {
    Ok(match positions {
        Positions::F32(_) => size_of::<f32>(),
        Positions::F64(_) => size_of::<f64>(),
        _ => return Err(Unsupported("unsupported position encoding").into()),
    })
}

fn uv0(primitive: &Primitive) -> Option<&TexcoordChannel> {
    // glTF preserves the set name, while OBJ and PLY use unnamed channels.
    primitive
        .texcoords
        .iter()
        .find(|channel| matches!(channel.name.as_deref(), None | Some("TEXCOORD_0")))
}

fn source_width(scene: &Scene, fields: Fields) -> Result<usize> {
    let mut draws = primitives(scene);
    let first = draws
        .next()
        .ok_or(Unsupported("empty geometry has no scalar lane"))?;
    let width = position_width(&first.positions)?;
    for primitive in std::iter::once(first).chain(draws) {
        if position_width(&primitive.positions)? != width
            || (width == size_of::<f64>()
                && ((fields != Fields::Position && primitive.normals.is_some())
                    || (fields == Fields::PositionNormalUv0 && uv0(primitive).is_some())))
        {
            return Err(Unsupported("mixed source widths need a distinct comparison lane").into());
        }
    }
    Ok(width)
}

struct DrawReader<'scene> {
    primitive: &'scene Primitive,
    normals: Option<(AttributeDomain, &'scene [[f32; 3]])>,
    uv: Option<(AttributeDomain, &'scene [[f32; 2]])>,
}

impl<'scene> DrawReader<'scene> {
    fn new(primitive: &'scene Primitive, fields: Fields, allow_missing: bool) -> Result<Self> {
        require_source_topology(primitive)?;
        let normals = primitive
            .normals
            .as_ref()
            .filter(|_| fields != Fields::Position)
            .map(|attribute| (attribute.domain, attribute.values.as_slice()));
        let uv = if fields == Fields::PositionNormalUv0 {
            match uv0(primitive) {
                Some(channel) => match &channel.values {
                    TexcoordValues::Vec2(values) => Some((channel.domain, values.as_slice())),
                    _ => {
                        return Err(Unsupported("UV0 needs two components").into());
                    }
                },
                None => None,
            }
        } else {
            None
        };
        if [
            normals.map(|(domain, _)| domain),
            uv.map(|(domain, _)| domain),
        ]
        .into_iter()
        .flatten()
        .any(|domain| {
            !matches!(
                domain,
                AttributeDomain::Vertex | AttributeDomain::Corner | AttributeDomain::Face
            )
        }) {
            return Err(Unsupported("unsupported attribute domain").into());
        }
        if !allow_missing
            && ((fields != Fields::Position && normals.is_none())
                || (fields == Fields::PositionNormalUv0 && uv.is_none()))
        {
            return Err(Unsupported("requested field is missing").into());
        }
        Ok(Self {
            primitive,
            normals,
            uv,
        })
    }

    fn corners_per_face(&self) -> usize {
        if self.primitive.topology == TopologyKind::Triangles {
            3
        } else {
            1
        }
    }

    fn attribute<const N: usize>(
        &self,
        attribute: Option<(AttributeDomain, &[[f32; N]])>,
        corner: usize,
        vertex: usize,
    ) -> Option<[f64; N]> {
        attribute.and_then(|(domain, values)| {
            let row = match domain {
                AttributeDomain::Vertex => vertex,
                AttributeDomain::Corner => corner,
                AttributeDomain::Face => corner / self.corners_per_face(),
                _ => return None,
            };
            values.get(row).map(|value| value.map(f64::from))
        })
    }

    fn copy_stream<T: Copy, const N: usize>(
        &self,
        domain: AttributeDomain,
        values: &[[T; N]],
        convert: impl Fn(T) -> f64,
    ) -> Result<Vec<[f64; N]>> {
        let mut output = reserved(self.primitive.corner_count())?;
        let tuple = |values: &[T; N]| values.map(&convert);
        match (domain, &self.primitive.indices) {
            (AttributeDomain::Vertex, Some(indices)) => {
                output.extend(indices.iter().map(|&index| tuple(&values[index as usize])));
            }
            (AttributeDomain::Vertex | AttributeDomain::Corner, _) => {
                output.extend(values.iter().map(tuple));
            }
            (AttributeDomain::Face, _) => {
                let corners = self.corners_per_face();
                output.extend(
                    values
                        .iter()
                        .flat_map(|values| std::iter::repeat_n(tuple(values), corners)),
                );
            }
            _ => return Err(Unsupported("unsupported attribute domain").into()),
        }
        Ok(output)
    }

    fn extract(&self) -> Result<Draw> {
        let positions = &self.primitive.positions;
        Ok(Draw {
            topology: self.primitive.topology,
            source_scalar_bytes: position_width(positions)?,
            positions: match positions {
                Positions::F32(values) => {
                    self.copy_stream(AttributeDomain::Vertex, values, f64::from)?
                }
                Positions::F64(values) => {
                    self.copy_stream(AttributeDomain::Vertex, values, |value| value)?
                }
                _ => return Err(Unsupported("unsupported position encoding").into()),
            },
            normals: self
                .normals
                .map(|(domain, values)| self.copy_stream(domain, values, f64::from))
                .transpose()?,
            uv0: self
                .uv
                .map(|(domain, values)| self.copy_stream(domain, values, f64::from))
                .transpose()?,
        })
    }
}

fn extract(scene: &Scene, fields: Fields) -> Result<Output> {
    let mut draws = reserved(scene.meshes.iter().map(|mesh| mesh.primitives.len()).sum())?;
    for primitive in primitives(scene) {
        draws.push(DrawReader::new(primitive, fields, false)?.extract()?);
    }
    let placement_count = scene
        .mesh_instances
        .iter()
        .try_fold(0_usize, |count, instance| {
            let instances = instance.instance_transforms.as_ref().map_or(1, Vec::len);
            let draw_count = scene[instance.mesh].primitives.len();
            count
                .checked_add(
                    instances
                        .checked_mul(draw_count)
                        .ok_or("too many detached placements")?,
                )
                .ok_or("too many detached placements")
        })?;
    let mut placements = reserved(placement_count)?;
    visit_placements(scene, |range, world| {
        placements.extend(range.map(|draw| Placement { draw, world }));
    });
    Ok(Output { draws, placements })
}

fn visit_placements(scene: &Scene, mut visit: impl FnMut(Range<usize>, [[f64; 4]; 4])) {
    if scene.mesh_instances.is_empty() {
        return;
    }
    let mut offsets = Vec::with_capacity(scene.meshes.len() + 1);
    offsets.push(0);
    for mesh in &scene.meshes {
        offsets.push(offsets.last().expect("initial draw offset") + mesh.primitives.len());
    }
    let mut worlds = vec![None; scene.nodes.len()];
    let mut chain = Vec::new();
    for instance in &scene.mesh_instances {
        let mesh = instance.mesh.index();
        let draws = offsets[mesh]..offsets[mesh + 1];
        if draws.is_empty()
            || instance
                .instance_transforms
                .as_ref()
                .is_some_and(Vec::is_empty)
        {
            continue;
        }
        // Only placement ancestors are needed. Cache shared paths and compose in F64.
        let mut world = None;
        let mut node = Some(instance.node);
        while let Some(id) = node {
            if let Some(cached) = worlds[id.index()] {
                world = Some(cached);
                break;
            }
            chain.push(id);
            node = scene[id].parent;
        }
        while let Some(id) = chain.pop() {
            let local = scene[id]
                .transform
                .to_matrix()
                .columns
                .map(|column| column.map(f64::from));
            let composed = world.map_or(local, |parent| multiply(parent, local));
            worlds[id.index()] = Some(composed);
            world = Some(composed);
        }
        let world = world.expect("placement has a node");
        if let Some(locals) = &instance.instance_transforms {
            for local in locals {
                let local = local
                    .to_matrix()
                    .columns
                    .map(|column| column.map(f64::from));
                visit(draws.clone(), multiply(world, local));
            }
        } else {
            visit(draws, world);
        }
    }
}

fn multiply(left: [[f64; 4]; 4], right: [[f64; 4]; 4]) -> [[f64; 4]; 4] {
    right.map(|column| {
        std::array::from_fn(|i| {
            left[0][i] * column[0]
                + left[1][i] * column[1]
                + left[2][i] * column[2]
                + left[3][i] * column[3]
        })
    })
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
    nonfinite_placement: bool,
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

    fn placement(&mut self, draws: usize, world: [[f64; 4]; 4]) {
        self.placements += draws;
        self.translation_x_sum += world[3][0] * draws as f64;
        self.nonfinite_placement |= world.into_iter().flatten().any(|value| !value.is_finite());
    }

    fn json(&self) -> Result<Value> {
        if self.nonfinite_placement || !self.area.is_finite() || !self.translation_x_sum.is_finite()
        {
            return Err(Unsupported("area or placement transform is non-finite").into());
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

fn observe_scene(scene: &Scene, fields: Fields, allow_missing: bool) -> Result<Observation> {
    let mut observation = Observation::default();
    for primitive in primitives(scene) {
        let reader = DrawReader::new(primitive, fields, allow_missing)?;
        observation.draws += 1;
        for corner in 0..primitive.corner_count() {
            let vertex = primitive.vertex_index(corner);
            observation.vertex(
                corner,
                primitive.topology == TopologyKind::Triangles,
                primitive.positions.get_f64(vertex),
                reader.attribute(reader.normals, corner, vertex),
                reader.attribute(reader.uv, corner, vertex),
            );
        }
    }
    visit_placements(scene, |draws, world| {
        observation.placement(draws.len(), world)
    });
    Ok(observation)
}

fn observe_output(output: &Output) -> Result<Observation> {
    let mut observation = Observation {
        draws: output.draws.len(),
        ..Observation::default()
    };
    for draw in &output.draws {
        for (ordinal, &position) in draw.positions.iter().enumerate() {
            observation.vertex(
                ordinal,
                draw.topology == TopologyKind::Triangles,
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
        observation.placement(1, placement.world);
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
