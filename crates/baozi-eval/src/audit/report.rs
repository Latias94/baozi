use super::{AuditTarget, ContactAuditReport};

/// Importance of an audit finding, ordered from informational to error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum AuditSeverity {
    /// A delivery consideration that may need no change.
    Info,
    /// A potential delivery problem with a valid or partially auditable scene.
    Warning,
    /// A structural problem that prevents a complete audit.
    Error,
}

impl AuditSeverity {
    /// Returns the stable lowercase severity name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

/// Structured source attribution for a scene audit finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AuditSubject {
    /// One primitive in a logical mesh.
    Primitive {
        /// Source mesh index.
        mesh: usize,
        /// Source primitive index.
        primitive: usize,
    },
    /// Source image index.
    Image(usize),
    /// Source material index.
    Material(usize),
}

/// One diagnostic produced by a scene delivery rule.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct AuditFinding {
    /// Importance of the finding.
    pub severity: AuditSeverity,
    /// Stable, machine-readable identifier for the rule.
    pub code: &'static str,
    /// Human-readable details about the finding and affected scene data.
    pub message: String,
    /// Source object associated with this finding, when available.
    pub subject: Option<AuditSubject>,
    /// Measured value associated with this finding, when available.
    pub metric: Option<f64>,
    /// Action the caller can take to address the finding.
    pub hint: Option<String>,
    /// Optional world-space witness in meters for a geometry or contact finding.
    pub witness_m: Option<[f64; 3]>,
}

/// Delivery metadata for an image in the audited scene.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImageAuditEntry {
    /// Zero-based index in the scene's image arena.
    pub index: usize,
    /// Authored image name, when present.
    pub name: Option<String>,
    /// Supplied format name, scene media type, or raw pixel layout, when known.
    pub format: Option<String>,
    /// Width in pixels, when known.
    pub width: Option<u32>,
    /// Height in pixels, when known.
    pub height: Option<u32>,
    /// Counted payload bytes, including raw pixel bytes when reporting a pixel payload.
    pub encoded_bytes: usize,
    /// Whether the image payload is referenced by an external URI.
    pub is_external_uri: bool,
    /// Whether the image uses the KTX2 container format.
    pub is_ktx2: bool,
    /// Whether both dimensions are powers of two, when known.
    pub is_power_of_two: Option<bool>,
    /// Sorted, unique material texture roles or `unbound` if there are no bindings.
    pub usages: Vec<&'static str>,
}

/// Stored and expanded geometry counts, topology measurements, and physical bounds.
///
/// Topology measurements follow [`crate::quality::analyze_scene_quality`], including
/// unplaced meshes at identity. Evaluated counts and bounds use the scene's actual
/// placements, with mesh-local geometry as the fallback for scenes without instances.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct AuditMetrics {
    /// Authored position rows across mesh definitions, including lines and points.
    pub stored_vertices: usize,
    /// Authored triangle equivalents across mesh definitions, with `n - 2` per `n`-gon.
    pub stored_triangles: usize,
    /// Position rows across actual placements, or stored rows for a scene without instances.
    pub evaluated_vertices: usize,
    /// Triangle equivalents across actual placements, or stored triangles without instances.
    pub evaluated_triangles: usize,
    /// Number of mesh definitions in the scene.
    pub mesh_count: usize,
    /// Number of mesh instance records before expansion of their placement lists.
    pub instance_count: usize,
    /// Number of material definitions in the scene.
    pub material_count: usize,
    /// Number of images in the scene.
    pub image_count: usize,
    /// Combined payload bytes for the image entries, saturating at [`usize::MAX`].
    pub total_image_bytes: usize,
    /// Whether the measured surface is nonempty, closed, manifold, and free of invalid faces.
    pub is_watertight: bool,
    /// Number of surface edges incident to one nondegenerate face.
    pub boundary_edges: usize,
    /// Number of surface edges incident to more than two nondegenerate faces.
    pub non_manifold_edges: usize,
    /// Number of welded surface vertices without a disk or half disk of incident faces.
    pub non_manifold_vertices: usize,
    /// Number of two-face edges whose faces traverse the edge in the same direction.
    pub inconsistent_winding_edges: usize,
    /// Number of collapsed or zero-area surface triangles.
    pub degenerate_triangles: usize,
    /// Number of repeated surface triangles, including polygon equivalents.
    pub duplicate_triangles: usize,
    /// Surface area in squared scene units, measured at the authored placements.
    pub surface_area: f64,
    /// Signed volume in cubed scene units, measured at the authored placements.
    pub signed_volume: f64,
    /// Effective meters per scene unit, using 1.0 for missing or invalid unit metadata.
    pub unit_scale_to_meters: f64,
    /// Minimum X, Y, and Z coordinates of the bounds in meters, when available.
    pub bounds_min_meters: Option<[f64; 3]>,
    /// Maximum X, Y, and Z coordinates of the bounds in meters, when available.
    pub bounds_max_meters: Option<[f64; 3]>,
    /// Lengths of the bounds along X, Y, and Z in meters, when available.
    pub extents_meters: Option<[f64; 3]>,
    /// Signed height of the lowest bound along the scene's up direction in meters.
    pub min_up_meters: Option<f64>,
    /// Longest bound extent in meters, when available.
    pub max_extent_meters: Option<f64>,
}

/// Findings and measurements produced by one scene audit.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct AuditReport {
    /// Delivery target used to select the audit rules and defaults.
    pub target: AuditTarget,
    /// Scene counts, surface quality, and physical measurements.
    pub metrics: AuditMetrics,
    /// Per-image entries in scene image order.
    pub images: Vec<ImageAuditEntry>,
    /// Diagnostics produced by the audit rules.
    pub findings: Vec<AuditFinding>,
    /// Narrow-phase results when enabled and scene geometry can be evaluated.
    pub contacts: Option<ContactAuditReport>,
}

impl AuditReport {
    /// Returns the number of error findings.
    pub fn error_count(&self) -> usize {
        self.count(AuditSeverity::Error)
    }

    /// Returns the number of warning findings.
    pub fn warning_count(&self) -> usize {
        self.count(AuditSeverity::Warning)
    }

    /// Returns the number of informational findings.
    pub fn info_count(&self) -> usize {
        self.count(AuditSeverity::Info)
    }

    /// Returns whether the report contains an error finding.
    pub fn has_errors(&self) -> bool {
        self.findings
            .iter()
            .any(|finding| finding.severity == AuditSeverity::Error)
    }

    /// Returns whether the report contains a warning finding.
    pub fn has_warnings(&self) -> bool {
        self.findings
            .iter()
            .any(|finding| finding.severity == AuditSeverity::Warning)
    }

    fn count(&self, severity: AuditSeverity) -> usize {
        self.findings
            .iter()
            .filter(|finding| finding.severity == severity)
            .count()
    }

    pub(super) fn push_finding(
        &mut self,
        severity: AuditSeverity,
        code: &'static str,
        message: impl Into<String>,
        metric: Option<f64>,
        hint: Option<String>,
    ) -> &mut AuditFinding {
        self.findings.push(AuditFinding {
            severity,
            code,
            message: message.into(),
            subject: None,
            metric,
            hint,
            witness_m: None,
        });
        self.findings.last_mut().expect("just inserted")
    }
}
