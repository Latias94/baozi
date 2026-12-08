use std::fmt;
use std::sync::Arc;

use baozi_import::ImportError;

use crate::GltfStrictPreset;
use crate::draco::DracoDecoder;
use crate::extensions::GltfImportExtension;

/// glTF import options.
#[derive(Default, Clone)]
#[non_exhaustive]
pub struct GltfOptions {
    /// Selects which glTF scene to import.
    pub scene_selection: GltfSceneSelection,
    /// Discards node `extras.baozi` and uses the generic imported mesh role when true.
    /// Defaults to false, which reads v1 roles and sites and treats unmarked meshes as solids.
    pub ignore_baozi_extras: bool,
    /// Controls how a primitive's tangents are handled when it has no `NORMAL` attribute.
    pub tangents_without_normals: GltfTangentsWithoutNormals,
    /// Explicit numeric validation settings for Strict mode.
    ///
    /// Since 0.2.0, wrap direct assignments in `Some` or use
    /// [`Self::with_strict_tolerances`]. `None` uses the configured [`GltfStrictPreset`]
    /// or the Khronos Validator default.
    pub strict_tolerances: Option<GltfStrictTolerances>,
    /// Optional Draco decoder. No decoder is built into the importer.
    pub draco_decoder: Option<Arc<dyn DracoDecoder>>,
    /// Additional extension handlers, with one handler per extension name.
    pub extensions: Vec<Arc<dyn GltfImportExtension>>,
}

impl baozi_import::ImportOption for GltfOptions {}

impl GltfOptions {
    /// Uses the numeric preset for Khronos `glTF-Validator 2.0.0-dev.3.10` in Strict mode.
    #[must_use]
    pub fn khronos_validator() -> Self {
        Self::default().with_strict_tolerances(GltfStrictTolerances::khronos_validator())
    }

    /// Uses Baozi's 0.1.x numeric validation rules in Strict mode.
    #[must_use]
    pub fn exact_strict() -> Self {
        Self::default().with_strict_tolerances(GltfStrictTolerances::exact())
    }

    /// Sets the numeric validation settings for Strict mode.
    #[must_use]
    pub fn with_strict_tolerances(mut self, tolerances: GltfStrictTolerances) -> Self {
        self.strict_tolerances = Some(tolerances);
        self
    }

    /// Sets the source scene selection.
    #[must_use]
    pub fn with_scene_selection(mut self, selection: GltfSceneSelection) -> Self {
        self.scene_selection = selection;
        self
    }

    /// Sets whether to ignore Baozi's v1 node extras.
    #[must_use]
    pub fn with_ignore_baozi_extras(mut self, ignore: bool) -> Self {
        self.ignore_baozi_extras = ignore;
        self
    }

    /// Sets the import policy for tangent attributes without normals.
    #[must_use]
    pub fn with_tangents_without_normals(mut self, policy: GltfTangentsWithoutNormals) -> Self {
        self.tangents_without_normals = policy;
        self
    }

    /// Registers an additional extension handler. Invalid names, duplicate handlers, and
    /// attempts to replace built-in extensions are rejected when importing.
    #[must_use]
    pub fn with_extension(mut self, extension: impl GltfImportExtension + 'static) -> Self {
        self.extensions.push(Arc::new(extension));
        self
    }

    /// Configures a decoder for `KHR_draco_mesh_compression`.
    #[must_use]
    pub fn with_draco_decoder(mut self, decoder: impl DracoDecoder + 'static) -> Self {
        self.draco_decoder = Some(Arc::new(decoder));
        self
    }

    /// Returns whether Draco decoding is configured.
    pub fn has_draco_decoder(&self) -> bool {
        self.draco_decoder.is_some()
    }
}

impl fmt::Debug for GltfOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GltfOptions")
            .field("scene_selection", &self.scene_selection)
            .field("ignore_baozi_extras", &self.ignore_baozi_extras)
            .field("tangents_without_normals", &self.tangents_without_normals)
            .field("strict_tolerances", &self.strict_tolerances)
            .field("has_draco_decoder", &self.has_draco_decoder())
            .field("extension_count", &self.extensions.len())
            .finish()
    }
}

/// Strict validation of the sum of a vertex's active skin weights across all sets.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub enum GltfSkinWeightSumPolicy {
    /// Sums decoded weights in F64. Allows four F32 epsilons plus two quantization steps
    /// per normalized integer set.
    #[default]
    EncodingAware,
    /// Accumulates weights in F32, visiting each lane across all sets before moving to the
    /// next lane. Allows `2e-7` per nonzero weight, as in Khronos `glTF-Validator 2.0.0-dev.3.10`.
    KhronosValidator,
    /// Sums decoded weights in F64 and allows this finite, nonnegative difference from one.
    Fixed(f64),
}

/// Numeric tolerances for Strict glTF imports.
///
/// Defaults to [`Self::khronos_validator`]. An individual `None` field uses Baozi's built-in
/// check for that field. The importer checks that explicit tolerances are finite and
/// nonnegative before decoding the document.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct GltfStrictTolerances {
    /// Maximum absolute difference from unit length for `NORMAL`.
    pub normal_length: Option<f64>,
    /// Maximum absolute difference from unit length for `TANGENT.xyz`.
    pub tangent_length: Option<f64>,
    /// Maximum absolute difference from unit length for node rotation quaternions.
    pub node_rotation_length: Option<f64>,
    /// Requires authored JSON node rotation components to be in `[-1, 1]`.
    pub node_rotation_component_bounds: bool,
    /// Maximum absolute difference from unit length for animation rotation keys.
    pub animation_rotation_length: Option<f64>,
    /// Maximum absolute difference from unit length for GPU instance rotations.
    pub instance_rotation_length: Option<f64>,
    /// Validation policy for the sum of a vertex's skin weights.
    pub skin_weight_sum: GltfSkinWeightSumPolicy,
    /// F32 accessor extrema tolerance relative to `max(1, abs(declared), abs(actual))`.
    pub f32_extrema_relative: Option<f64>,
    /// Maximum distance outside `[0, 1]` for an F32 vertex color component.
    pub f32_color_rounding: Option<f64>,
    /// Maximum absolute dot product between normalized linear columns of a node matrix.
    /// The default is `1e-6`.
    pub matrix_orthogonality: Option<f64>,
}

impl Default for GltfStrictTolerances {
    fn default() -> Self {
        Self::khronos_validator()
    }
}

impl From<GltfStrictPreset> for GltfStrictTolerances {
    fn from(preset: GltfStrictPreset) -> Self {
        match preset {
            GltfStrictPreset::KhronosValidator => Self::khronos_validator(),
            GltfStrictPreset::Exact => Self::exact(),
        }
    }
}

impl GltfStrictTolerances {
    /// Uses Khronos `glTF-Validator 2.0.0-dev.3.10` length thresholds for directions and
    /// core rotations, along with its skin weight sum policy. Accessor extrema and vertex
    /// colors use exact F32 checks.
    #[must_use]
    pub const fn khronos_validator() -> Self {
        Self {
            normal_length: Some(0.00674),
            tangent_length: Some(0.00674),
            node_rotation_length: Some(0.00769),
            node_rotation_component_bounds: true,
            animation_rotation_length: Some(0.00769),
            instance_rotation_length: None,
            skin_weight_sum: GltfSkinWeightSumPolicy::KhronosValidator,
            f32_extrema_relative: None,
            f32_color_rounding: None,
            matrix_orthogonality: None,
        }
    }

    /// Uses Baozi's 0.1.x Strict rules, including rounding allowances based on the source encoding.
    #[must_use]
    pub const fn exact() -> Self {
        Self {
            normal_length: None,
            tangent_length: None,
            node_rotation_length: None,
            node_rotation_component_bounds: false,
            animation_rotation_length: None,
            instance_rotation_length: None,
            skin_weight_sum: GltfSkinWeightSumPolicy::EncodingAware,
            f32_extrema_relative: None,
            f32_color_rounding: None,
            matrix_orthogonality: None,
        }
    }

    /// Sets the maximum normal length error.
    #[must_use]
    pub const fn with_normal_length_tolerance(mut self, tolerance: f64) -> Self {
        self.normal_length = Some(tolerance);
        self
    }

    /// Sets the maximum tangent XYZ length error.
    #[must_use]
    pub const fn with_tangent_length_tolerance(mut self, tolerance: f64) -> Self {
        self.tangent_length = Some(tolerance);
        self
    }

    /// Sets the maximum node rotation length error.
    #[must_use]
    pub const fn with_node_rotation_length_tolerance(mut self, tolerance: f64) -> Self {
        self.node_rotation_length = Some(tolerance);
        self
    }

    /// Controls the component range check on authored JSON node rotations.
    #[must_use]
    pub const fn with_node_rotation_component_bounds(mut self, enabled: bool) -> Self {
        self.node_rotation_component_bounds = enabled;
        self
    }

    /// Sets the maximum animation rotation length error.
    #[must_use]
    pub const fn with_animation_rotation_length_tolerance(mut self, tolerance: f64) -> Self {
        self.animation_rotation_length = Some(tolerance);
        self
    }

    /// Sets the maximum GPU instance rotation length error.
    #[must_use]
    pub const fn with_instance_rotation_length_tolerance(mut self, tolerance: f64) -> Self {
        self.instance_rotation_length = Some(tolerance);
        self
    }

    /// Sets the skin weight sum policy.
    #[must_use]
    pub const fn with_skin_weight_sum_policy(mut self, policy: GltfSkinWeightSumPolicy) -> Self {
        self.skin_weight_sum = policy;
        self
    }

    /// Sets the relative tolerance for F32 accessor extrema.
    #[must_use]
    pub const fn with_f32_extrema_relative_tolerance(mut self, tolerance: f64) -> Self {
        self.f32_extrema_relative = Some(tolerance);
        self
    }

    /// Sets the allowed F32 vertex color rounding error.
    #[must_use]
    pub const fn with_f32_color_rounding_tolerance(mut self, tolerance: f64) -> Self {
        self.f32_color_rounding = Some(tolerance);
        self
    }

    /// Sets the orthogonality tolerance for node matrix columns.
    #[must_use]
    pub const fn with_matrix_orthogonality_tolerance(mut self, tolerance: f64) -> Self {
        self.matrix_orthogonality = Some(tolerance);
        self
    }

    pub(crate) fn validate(self) -> Result<(), ImportError> {
        let fixed_skin_weight_sum = match self.skin_weight_sum {
            GltfSkinWeightSumPolicy::Fixed(tolerance) => Some(tolerance),
            _ => None,
        };
        for (name, tolerance) in [
            ("normal_length", self.normal_length),
            ("tangent_length", self.tangent_length),
            ("node_rotation_length", self.node_rotation_length),
            ("animation_rotation_length", self.animation_rotation_length),
            ("instance_rotation_length", self.instance_rotation_length),
            ("skin_weight_sum", fixed_skin_weight_sum),
            ("f32_extrema_relative", self.f32_extrema_relative),
            ("f32_color_rounding", self.f32_color_rounding),
            ("matrix_orthogonality", self.matrix_orthogonality),
        ] {
            if tolerance.is_some_and(|value| !value.is_finite() || value < 0.0) {
                return Err(ImportError::invalid_data(format!(
                    "glTF strict tolerance {name} must be finite and nonnegative"
                )));
            }
        }
        Ok(())
    }
}

/// Source scene selection for glTF import.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GltfSceneSelection {
    /// Selects the document's default scene, or the first scene when permitted by the import mode.
    #[default]
    Default,
    /// Selects a zero-based index in the document's scene list.
    Index(usize),
}

/// Import policy for tangents on a primitive without normals.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GltfTangentsWithoutNormals {
    /// Reject the primitive in Strict mode. Lenient mode warns and retains the tangents.
    #[default]
    RejectInStrict,
    /// Discard the tangents and their morph deltas so the consumer can generate flat normals.
    /// All other validation follows the configured import mode.
    Ignore,
}
