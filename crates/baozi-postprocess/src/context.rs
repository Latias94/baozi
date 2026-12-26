use std::fmt;
#[cfg(not(target_family = "wasm"))]
use std::time::Instant;

use baozi_core::{
    GltfAnimationPointer, GltfPointerHost, ImageId, MaterialId, MeshId, NodeId, Scene,
};

use crate::{CancellationToken, PostProcessError, PostProcessErrorKind};

/// Scene entity associated with a post-process diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PostProcessDiagnosticSubject {
    /// A mesh in the scene at the time the diagnostic was emitted.
    Mesh(MeshId),
    /// A primitive in the scene being processed.
    Primitive {
        /// Mesh arena index at the time the diagnostic was emitted.
        mesh: usize,
        /// Primitive index within the mesh at the time the diagnostic was emitted.
        primitive: usize,
    },
}

/// Severity of a post-process diagnostic, in increasing order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Severity {
    /// Additional information about the operation.
    Info,
    /// A recoverable issue that may affect the result.
    Warning,
    /// A serious issue reported as a diagnostic.
    Error,
}

/// A recoverable condition reported by a post-process pass.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PostProcessDiagnostic {
    /// Name of the pass that reported the condition.
    pub pass: &'static str,
    /// Stable identifier for the condition. Defaults to the pass name.
    pub code: &'static str,
    /// Human-readable description of the condition.
    pub message: String,
    /// Severity of the condition.
    pub severity: Severity,
    /// Scene entity associated with the condition, when known.
    pub subject: Option<PostProcessDiagnosticSubject>,
}

impl PostProcessDiagnostic {
    /// Creates a warning with an explicit diagnostic code.
    pub fn new(pass: &'static str, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            pass,
            code,
            message: message.into(),
            severity: Severity::Warning,
            subject: None,
        }
    }

    /// Creates a warning whose diagnostic code is the pass name.
    pub fn warning(pass: &'static str, message: impl Into<String>) -> Self {
        Self::new(pass, pass, message)
    }

    /// Sets the diagnostic severity.
    pub const fn with_severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }
}

impl fmt::Display for PostProcessDiagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let severity = match self.severity {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        };
        write!(formatter, "{severity}[{}]: {}", self.code, self.message)
    }
}

/// Retained post-process diagnostics and a summary of those omitted by the limit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PostProcessReport {
    diagnostics: Vec<PostProcessDiagnostic>,
    dropped_diagnostics: usize,
    max_dropped_severity: Option<Severity>,
}

impl PostProcessReport {
    /// Borrows the retained diagnostics in emission order.
    pub fn diagnostics(&self) -> &[PostProcessDiagnostic] {
        &self.diagnostics
    }

    /// Returns the retained diagnostics in emission order.
    pub fn into_diagnostics(self) -> Vec<PostProcessDiagnostic> {
        self.diagnostics
    }

    /// Returns the number of diagnostics omitted by the diagnostic limit.
    pub fn dropped_diagnostics(&self) -> usize {
        self.dropped_diagnostics
    }

    /// Returns the highest severity among the diagnostics omitted by the limit.
    pub fn max_dropped_severity(&self) -> Option<Severity> {
        self.max_dropped_severity
    }

    fn record_dropped(&mut self, count: usize, severity: Option<Severity>) {
        self.dropped_diagnostics += count;
        self.max_dropped_severity = self.max_dropped_severity.max(severity);
    }
}

/// Caller-supplied resource limits for geometry processing passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct PostProcessBudget {
    /// Maximum output vertices in a geometry bake, weld pass or `unify_primitive` call.
    pub max_vertices: usize,
    /// Maximum output indices in a geometry bake, weld pass or `unify_primitive` call.
    /// Geometry baking counts corners for non-indexed primitives.
    /// Triangulation uses this limit for triangles created from polygons, at three indices each.
    pub max_indices: usize,
    /// Maximum estimated additional bytes for passes that account for working and output buffers.
    pub max_memory_bytes: usize,
    /// Maximum work units for closed-shell nesting analysis in each logical mesh.
    pub max_nesting_work: usize,
}

impl Default for PostProcessBudget {
    fn default() -> Self {
        Self {
            max_vertices: usize::MAX,
            max_indices: usize::MAX,
            max_memory_bytes: usize::MAX,
            max_nesting_work: 25_000_000,
        }
    }
}

impl PostProcessBudget {
    /// Caps output vertices in geometry processing passes.
    #[must_use]
    pub const fn with_max_vertices(mut self, limit: usize) -> Self {
        self.max_vertices = limit;
        self
    }

    /// Caps output indices in geometry processing passes.
    #[must_use]
    pub const fn with_max_indices(mut self, limit: usize) -> Self {
        self.max_indices = limit;
        self
    }

    /// Caps estimated additional working and output bytes.
    #[must_use]
    pub const fn with_max_memory_bytes(mut self, limit: usize) -> Self {
        self.max_memory_bytes = limit;
        self
    }

    /// Caps closed-shell nesting work per logical mesh.
    #[must_use]
    pub const fn with_max_nesting_work(mut self, limit: usize) -> Self {
        self.max_nesting_work = limit;
        self
    }
}

/// Progress reported at a pipeline pass boundary or at completion.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct PostProcessProgress<'a> {
    /// Name of the upcoming pass, or `"complete"` at completion.
    pub pass: &'a str,
    /// Fraction of passes completed, in `0.0..=1.0`. `1.0` follows final scene validation.
    pub fraction: f32,
}

impl<'a> PostProcessProgress<'a> {
    /// Creates a post-processing progress event for a pass name and completion fraction.
    pub const fn new(pass: &'a str, fraction: f32) -> Self {
        Self { pass, fraction }
    }
}

/// A synchronous observer for [`PostProcessProgress`] events.
pub type PostProcessProgressCallback<'a> = dyn Fn(PostProcessProgress<'_>) + Send + Sync + 'a;

/// Maps captured scene IDs through recorded arena edits.
///
/// Forward compaction queries (`node`, `mesh`, `material`, `image`) return `None` for an unchanged
/// arena or an ID outside the captured input. `Some(None)` means the original entry was removed.
/// `Some(Some(id))` gives the current ID. Multiple original IDs can map to the same entry after a
/// merge.
///
/// Mesh provenance queries (`mesh_origin`, `mesh_origin_source_index`, `meshes_from`) additionally
/// track 1-to-many mesh splits across passes such as [`crate::ReorderSkinPalette`],
/// [`crate::PreTransformVertices`], [`crate::SplitByBoneCount`], and [`crate::ProjectMultiviewPass`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArenaRemap {
    nodes: ArenaMap<NodeId>,
    meshes: ArenaMap<MeshId>,
    materials: ArenaMap<MaterialId>,
    images: ArenaMap<ImageId>,
    input_mesh_source_indices: Vec<Option<u32>>,
    mesh_origins: Option<Vec<Option<MeshId>>>,
}

impl ArenaRemap {
    /// Looks up an original node ID.
    pub fn node(&self, original: NodeId) -> Option<Option<NodeId>> {
        self.nodes.get(original)
    }

    /// Looks up an original mesh ID.
    pub fn mesh(&self, original: MeshId) -> Option<Option<MeshId>> {
        self.meshes.get(original)
    }

    /// Returns the single original mesh ID captured before post-processing that `current`
    /// originated from, following compactions and 1-to-many splits.
    ///
    /// Returns `None` if `current` was merged from multiple distinct original meshes, synthesized
    /// without an original mesh, or is outside the tracked arena.
    pub fn mesh_origin(&self, current: MeshId) -> Option<MeshId> {
        self.resolve_mesh_origin(current)
    }

    /// Returns the glTF [`baozi_core::LogicalMesh::source_index`] captured for
    /// [`Self::mesh_origin`]`(current)`.
    ///
    /// Preserves source-ordinal provenance even when a splitting pass clears `source_index` on
    /// cloned variants.
    pub fn mesh_origin_source_index(&self, current: MeshId) -> Option<u32> {
        let origin = self.mesh_origin(current)?;
        self.input_mesh_source_indices
            .get(origin.index())
            .copied()
            .flatten()
    }

    /// Iterates over all current mesh IDs whose unique origin is `original`, in ascending ID order.
    ///
    /// Yields one ID for an unsplit surviving mesh, multiple IDs when `original` was split across
    /// passes, and zero IDs when `original` was removed, merged with another original mesh, or
    /// lies outside the captured input.
    pub fn meshes_from(&self, original: MeshId) -> impl Iterator<Item = MeshId> + '_ {
        let len = match &self.mesh_origins {
            Some(origins) => origins.len(),
            None => self.input_mesh_source_indices.len(),
        };
        (0..len).filter_map(move |index| {
            let id = MeshId(u32::try_from(index).ok()?);
            (self.resolve_mesh_origin(id) == Some(original)).then_some(id)
        })
    }

    /// Looks up an original material ID.
    pub fn material(&self, original: MaterialId) -> Option<Option<MaterialId>> {
        self.materials.get(original)
    }

    /// Looks up an original image ID.
    pub fn image(&self, original: ImageId) -> Option<Option<ImageId>> {
        self.images.get(original)
    }

    /// Looks up a supported glTF pointer through the captured arena compactions.
    /// Cameras and lights have no compaction here, so their IDs always return `None`.
    pub fn animation_pointer(
        &self,
        original: GltfAnimationPointer,
    ) -> Option<Option<GltfAnimationPointer>> {
        let host = match original.host() {
            GltfPointerHost::Node(id) => self.node(id)?.map(GltfPointerHost::Node),
            GltfPointerHost::Material(id) => self.material(id)?.map(GltfPointerHost::Material),
            _ => return None,
        };
        Some(host.and_then(|host| original.with_host(host)))
    }

    fn new(scene: &Scene) -> Self {
        Self {
            nodes: ArenaMap::new(scene.nodes.len()),
            meshes: ArenaMap::new(scene.meshes.len()),
            materials: ArenaMap::new(scene.materials.len()),
            images: ArenaMap::new(scene.images.len()),
            input_mesh_source_indices: scene.meshes.iter().map(|mesh| mesh.source_index).collect(),
            mesh_origins: None,
        }
    }

    fn resolve_mesh_origin(&self, id: MeshId) -> Option<MeshId> {
        match &self.mesh_origins {
            Some(origins) => origins.get(id.index()).copied().flatten(),
            None => (id.index() < self.input_mesh_source_indices.len()).then_some(id),
        }
    }

    fn compose_mesh_origins(&mut self, next_origins: Vec<Option<MeshId>>) {
        let resolved = next_origins
            .into_iter()
            .map(|prev| prev.and_then(|id| self.resolve_mesh_origin(id)))
            .collect();
        self.mesh_origins = Some(resolved);
    }

    fn compose_meshes_compaction(&mut self, next: Vec<Option<MeshId>>) {
        #[derive(Clone, Copy)]
        enum Origin {
            Unseen,
            Unique(MeshId),
            Ambiguous,
        }
        let out_len = next
            .iter()
            .flatten()
            .map(|id| id.index() + 1)
            .max()
            .unwrap_or(0);
        let mut acc = vec![Origin::Unseen; out_len];
        for (old_idx, slot) in next.iter().enumerate() {
            let Some(new_id) = *slot else {
                continue;
            };
            let origin = u32::try_from(old_idx)
                .ok()
                .and_then(|i| self.resolve_mesh_origin(MeshId(i)));
            let entry = &mut acc[new_id.index()];
            *entry = match (*entry, origin) {
                (Origin::Unseen, Some(orig)) => Origin::Unique(orig),
                (Origin::Unique(existing), Some(orig)) if existing == orig => {
                    Origin::Unique(existing)
                }
                _ => Origin::Ambiguous,
            };
        }
        self.mesh_origins = Some(
            acc.into_iter()
                .map(|origin| match origin {
                    Origin::Unique(id) => Some(id),
                    Origin::Unseen | Origin::Ambiguous => None,
                })
                .collect(),
        );
        self.meshes.compose(next);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ArenaMap<Id> {
    input_len: usize,
    targets: Option<Vec<Option<Id>>>,
}

impl<Id: Copy + Into<u32>> ArenaMap<Id> {
    fn new(input_len: usize) -> Self {
        Self {
            input_len,
            targets: None,
        }
    }

    fn get(&self, original: Id) -> Option<Option<Id>> {
        self.targets
            .as_ref()?
            .get(original.into() as usize)
            .copied()
    }

    fn compose(&mut self, mut next: Vec<Option<Id>>) {
        if let Some(targets) = &mut self.targets {
            for target in targets {
                *target = target.and_then(|id| next.get(id.into() as usize).copied().flatten());
            }
        } else if self.input_len != 0 {
            // Later passes can append entries, but only the original IDs are queried.
            next.truncate(self.input_len);
            self.targets = Some(next);
        }
    }
}

/// An arena's mapping from IDs immediately before a pass edits it to their new IDs.
///
/// Include one slot for each pre-edit ID. Use `None` for a removal and the same target ID for
/// entries merged together. IDs appended by the edit do not need their own slots.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArenaEdit {
    /// New IDs for entries in `Scene::nodes`.
    Nodes(Vec<Option<NodeId>>),
    /// New IDs for entries in `Scene::meshes`.
    Meshes(Vec<Option<MeshId>>),
    /// Single pre-edit origin for each post-edit entry in `Scene::meshes` after a pass splits,
    /// clones, or replaces meshes. Include one slot per post-edit `MeshId`; use `None` for
    /// synthesized meshes or meshes merged from multiple distinct origins.
    MeshOrigins(Vec<Option<MeshId>>),
    /// New IDs for entries in `Scene::materials`.
    Materials(Vec<Option<MaterialId>>),
    /// New IDs for entries in `Scene::images`.
    Images(Vec<Option<ImageId>>),
}

/// Per-run cancellation, budget, progress, diagnostics, and optional arena remapping.
pub struct PassContext<'a> {
    cancellation: Option<CancellationToken>,
    #[cfg(not(target_family = "wasm"))]
    deadline: Option<Instant>,
    budget: PostProcessBudget,
    progress: Option<&'a PostProcessProgressCallback<'a>>,
    pub(crate) pass_progress: Option<(f32, f32)>,
    report: PostProcessReport,
    max_diagnostics: usize,
    arena_remap: Option<ArenaRemap>,
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    thread_pool: Option<&'a rayon::ThreadPool>,
}

impl fmt::Debug for PassContext<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PassContext")
            .field("cancellation", &self.cancellation)
            .field("budget", &self.budget)
            .field("diagnostic_count", &self.diagnostics().len())
            .field("dropped_diagnostics", &self.dropped_diagnostics())
            .field("max_diagnostics", &self.max_diagnostics)
            .field("captures_arena_remap", &self.arena_remap.is_some())
            .finish_non_exhaustive()
    }
}

impl<'a> PassContext<'a> {
    /// Creates a context with default diagnostics and no cancellation token.
    pub fn new() -> Self {
        Self {
            cancellation: None,
            #[cfg(not(target_family = "wasm"))]
            deadline: None,
            budget: PostProcessBudget::default(),
            progress: None,
            pass_progress: None,
            report: PostProcessReport::default(),
            max_diagnostics: 1024,
            arena_remap: None,
            #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
            thread_pool: None,
        }
    }

    /// Installs a shared cancellation token.
    pub fn with_cancellation(mut self, cancellation: CancellationToken) -> Self {
        self.cancellation = Some(cancellation);
        self
    }

    /// Sets a monotonic deadline for cooperative cancellation on native targets.
    #[cfg(not(target_family = "wasm"))]
    pub fn with_deadline(mut self, deadline: Instant) -> Self {
        self.deadline = Some(deadline);
        self
    }

    /// Sets the resource limits used by the passes that support them.
    pub fn with_budget(mut self, budget: PostProcessBudget) -> Self {
        self.budget = budget;
        self
    }

    /// Returns the configured resource limits.
    pub fn budget(&self) -> PostProcessBudget {
        self.budget
    }

    /// Borrows a callback for pipeline progress, delivered in execution order on the calling thread.
    ///
    /// The pipeline checks for cancellation immediately after each callback, including completion.
    pub fn with_progress(mut self, progress: &'a PostProcessProgressCallback<'a>) -> Self {
        self.progress = Some(progress);
        self
    }

    /// Limits the number of diagnostics retained. The default is 1024.
    pub fn with_max_diagnostics(mut self, max_diagnostics: usize) -> Self {
        self.max_diagnostics = max_diagnostics;
        if let Some(dropped) = self.report.diagnostics.get(max_diagnostics..) {
            let count = dropped.len();
            let severity = dropped.iter().map(|diagnostic| diagnostic.severity).max();
            self.report.record_dropped(count, severity);
            self.report.diagnostics.truncate(max_diagnostics);
        }
        self
    }

    /// Starts a fresh capture of `scene`'s current node, mesh, material, and image IDs.
    ///
    /// Compositions accumulate across passes run with this context, including through
    /// [`crate::Pipeline::run_with`]. Only entries present at the start of capture are queryable.
    /// Capture covers completed, recorded edits, including those before a later pass fails.
    pub fn with_arena_remap(mut self, scene: &Scene) -> Self {
        self.arena_remap = Some(ArenaRemap::new(scene));
        self
    }

    /// Borrows the mapping accumulated so far, if capture is enabled.
    pub fn arena_remap(&self) -> Option<&ArenaRemap> {
        self.arena_remap.as_ref()
    }

    /// Takes the accumulated mapping and turns off capture for subsequent passes.
    pub fn take_arena_remap(&mut self) -> Option<ArenaRemap> {
        self.arena_remap.take()
    }

    /// Composes a completed arena edit with the existing capture, if enabled.
    ///
    /// Call after updating the scene and its references. Passes that remap an arena more than
    /// once must record each mapping in the order it was applied.
    pub fn record_arena_edit(&mut self, edit: ArenaEdit) {
        if let Some(remap) = &mut self.arena_remap {
            match edit {
                ArenaEdit::Nodes(next) => remap.nodes.compose(next),
                ArenaEdit::Meshes(next) => remap.compose_meshes_compaction(next),
                ArenaEdit::MeshOrigins(next_origins) => remap.compose_mesh_origins(next_origins),
                ArenaEdit::Materials(next) => remap.materials.compose(next),
                ArenaEdit::Images(next) => remap.images.compose(next),
            }
        }
    }

    /// Atomically records both a forward mesh compaction map and explicit post-edit mesh origins
    /// (for passes that simultaneously merge and split placements, such as material batching).
    pub(crate) fn record_mesh_compaction_with_origins(
        &mut self,
        aliases: Vec<Option<MeshId>>,
        post_origins: Vec<Option<MeshId>>,
    ) {
        if let Some(remap) = &mut self.arena_remap {
            remap.compose_mesh_origins(post_origins);
            remap.meshes.compose(aliases);
        }
    }

    /// Configures a borrowed host-owned Rayon pool for independent pass work.
    ///
    /// Without a pool, passes run serially. Small workloads can also run serially with a pool.
    /// Progress callbacks still run on the thread calling [`crate::Pipeline::run_with`].
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub fn with_thread_pool(mut self, pool: &'a rayon::ThreadPool) -> Self {
        self.thread_pool = Some(pool);
        self
    }

    /// Borrows the host pool, if supplied by the caller.
    ///
    /// Custom passes can run independent work inside this pool, then apply edits and emit
    /// diagnostics in serial traversal order. Returns `None` without a pool or on a worker
    /// of another Rayon pool, where a blocking handoff could execute unrelated queued work.
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub fn thread_pool(&self) -> Option<&'a rayon::ThreadPool> {
        self.thread_pool.filter(|pool| {
            rayon::current_thread_index().is_none() || pool.current_thread_index().is_some()
        })
    }

    /// Returns [`PostProcessErrorKind::Cancelled`] after a cancellation request or deadline.
    pub fn check_cancelled(&self) -> Result<(), PostProcessError> {
        #[cfg(not(target_family = "wasm"))]
        if self
            .deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Err(PostProcessErrorKind::Cancelled.into());
        }
        if self
            .cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            Err(PostProcessErrorKind::Cancelled.into())
        } else {
            Ok(())
        }
    }

    pub(crate) fn cancellation(&self) -> Option<&CancellationToken> {
        self.cancellation.as_ref()
    }

    /// Reports progress within a pass and checks cancellation before and after the callback.
    /// Supply fractions in nondecreasing order from `0.0` to `1.0`. The pipeline maps them into
    /// the pass's share of overall pipeline progress. A standalone pass reports them directly.
    pub fn report_subprogress(&self, pass: &str, fraction: f32) -> Result<(), PostProcessError> {
        self.check_cancelled()?;
        let fraction = self.pass_progress.map_or(fraction, |(start, end)| {
            (start + (end - start) * fraction).min(1.0 - f32::EPSILON)
        });
        self.report_progress(pass, fraction);
        self.check_cancelled()
    }

    /// Records a warning with the pass name as its diagnostic code.
    pub fn warn(&mut self, pass: &'static str, message: impl Into<String>) {
        self.warn_with_code(pass, pass, message);
    }

    /// Records a warning with an explicit diagnostic code, subject to the diagnostic limit.
    pub fn warn_with_code(
        &mut self,
        pass: &'static str,
        code: &'static str,
        message: impl Into<String>,
    ) {
        self.record_warning(pass, code, None, message);
    }

    /// Records a warning associated with a scene entity, subject to the diagnostic limit.
    pub fn warn_with_subject(
        &mut self,
        pass: &'static str,
        code: &'static str,
        subject: PostProcessDiagnosticSubject,
        message: impl Into<String>,
    ) {
        self.record_warning(pass, code, Some(subject), message);
    }

    pub(crate) fn record_warning(
        &mut self,
        pass: &'static str,
        code: &'static str,
        subject: Option<PostProcessDiagnosticSubject>,
        message: impl Into<String>,
    ) {
        self.record(Severity::Warning, || {
            let mut diagnostic = PostProcessDiagnostic::new(pass, code, message);
            diagnostic.subject = subject;
            diagnostic
        });
    }

    /// Records a diagnostic of any severity, subject to the diagnostic limit.
    pub fn record_diagnostic(&mut self, diagnostic: PostProcessDiagnostic) {
        self.record(diagnostic.severity, || diagnostic);
    }

    fn record(&mut self, severity: Severity, make: impl FnOnce() -> PostProcessDiagnostic) {
        if self.remaining_diagnostics() != 0 {
            self.report.diagnostics.push(make());
        } else {
            self.report.record_dropped(1, Some(severity));
        }
    }

    /// Borrows the diagnostics retained so far, in emission order.
    pub fn diagnostics(&self) -> &[PostProcessDiagnostic] {
        self.report.diagnostics()
    }

    /// Returns whether any diagnostics were omitted due to the diagnostic limit.
    pub fn diagnostics_truncated(&self) -> bool {
        self.dropped_diagnostics() != 0
    }

    /// Returns the number of diagnostics omitted by the diagnostic limit.
    pub fn dropped_diagnostics(&self) -> usize {
        self.report.dropped_diagnostics()
    }

    /// Returns the highest severity among the diagnostics omitted by the limit.
    pub fn max_dropped_severity(&self) -> Option<Severity> {
        self.report.max_dropped_severity()
    }

    /// Returns the diagnostics retained by this context, in emission order.
    pub fn into_diagnostics(self) -> Vec<PostProcessDiagnostic> {
        self.report.into_diagnostics()
    }

    /// Returns the retained diagnostics together with the count and severity of omissions.
    pub fn into_report(self) -> PostProcessReport {
        self.report
    }

    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub(crate) fn fork(&self) -> Self {
        Self {
            cancellation: self.cancellation.clone(),
            deadline: self.deadline,
            budget: self.budget,
            progress: None,
            pass_progress: None,
            report: PostProcessReport::default(),
            max_diagnostics: self.remaining_diagnostics(),
            arena_remap: None,
            thread_pool: None,
        }
    }

    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub(crate) fn merge_diagnostics(&mut self, report: PostProcessReport) {
        let remaining = self.remaining_diagnostics();
        self.report
            .record_dropped(report.dropped_diagnostics, report.max_dropped_severity);
        let mut diagnostics = report.diagnostics.into_iter();
        self.report
            .diagnostics
            .extend(diagnostics.by_ref().take(remaining));
        for diagnostic in diagnostics {
            self.report.record_dropped(1, Some(diagnostic.severity));
        }
    }

    fn remaining_diagnostics(&self) -> usize {
        self.max_diagnostics - self.diagnostics().len()
    }

    pub(crate) fn report_progress(&self, pass: &str, fraction: f32) {
        if let Some(progress) = self.progress {
            progress(PostProcessProgress { pass, fraction });
        }
    }
}

impl Default for PassContext<'_> {
    fn default() -> Self {
        Self::new()
    }
}
