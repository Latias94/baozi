//! Structured modeling errors and non-fatal diagnostics.

use thiserror::Error;

pub(crate) const PLACEMENT_NAME_HINT: &str = "Omit `name:` on repeated `group` or `part` children that need no external references, or wrap them in an `assembly` and give each instance a distinct `prefix:`.";

/// Machine-readable reason a modeling operation failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ModelErrorKind {
    /// The recipe is malformed or contains an invalid value.
    #[error("invalid recipe")]
    InvalidRecipe,
    /// The recipe declares an unsupported schema version.
    #[error("unsupported schema version")]
    UnsupportedSchemaVersion,
    /// An active definition references itself directly or indirectly.
    #[error("cycle detected")]
    CycleDetected,
    /// A name is already in use in its scope.
    #[error("duplicate name")]
    DuplicateName,
    /// A definition, material, or animation target could not be found.
    #[error("unknown reference")]
    UnknownReference,
    /// A resource limit would be exceeded.
    #[error("budget exceeded")]
    BudgetExceeded,
    /// A solid is open, degenerate, inverted, or non-manifold.
    #[error("non-manifold input")]
    NonManifoldInput,
    /// A sketch profile has invalid geometry.
    #[error("invalid profile")]
    InvalidProfile,
    /// A bevel has invalid dimensions or causes overlapping geometry.
    #[error("invalid bevel")]
    InvalidBevel,
    /// An affine transform is non-finite or cannot be inverted reliably.
    #[error("singular transform")]
    SingularTransform,
    /// An output triangle has no corresponding source triangle.
    #[error("unknown provenance")]
    UnknownProvenance,
    /// The selector matched a different number of elements than asserted.
    #[error("selector mismatch")]
    SelectorMismatch,
    /// A socket frame has invalid axes or an invalid origin.
    #[error("invalid socket")]
    InvalidSocket,
    /// The requested socket was not found.
    #[error("missing socket")]
    MissingSocket,
    /// An external asset could not be resolved or extracted.
    #[error("external asset error")]
    ExternalAssetError,
    /// Quantization would change geometry or topology.
    #[error("precision collapse")]
    PrecisionCollapse,
    /// The CSG backend reported a failure.
    #[error("CSG error")]
    CsgError,
    /// The optional CSG backend is unavailable.
    #[error("CSG backend unavailable")]
    CsgBackendUnavailable,
    /// Cancellation was requested during modeling.
    #[error("cancelled")]
    Cancelled,
    /// The modeling deadline expired.
    #[error("deadline exceeded")]
    DeadlineExceeded,
    /// The assembled scene failed core validation.
    #[error("scene validation")]
    SceneValidation,
}

/// Authored recipe object associated with a modeling failure.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ModelErrorSubject {
    /// A definition keyed by the error's node name.
    Definition,
    /// A placement identified by its authored path.
    Placement {
        /// Containing group definition, or `None` for the root placement tree.
        group: Option<String>,
        /// Placement indices from the outermost array to the failing entry.
        indices: Vec<usize>,
    },
    /// A material keyed by the error's node name.
    Material,
}

/// A modeling failure with optional definition or instance context.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{kind}: {message}{context}", context = .node.as_deref().and_then(humanize_node_name).map(|n| format!(" (node: {n})")).unwrap_or_default())]
pub struct ModelError {
    /// Machine-readable failure reason.
    pub kind: ModelErrorKind,
    /// Context specific to the failed operation.
    pub message: String,
    /// Associated definition or instance name, when known.
    pub node: Option<String>,
    /// Structured recipe object context, when known.
    pub subject: Option<Box<ModelErrorSubject>>,
}

impl ModelError {
    /// Creates a failure with the given reason and context.
    pub fn new(kind: ModelErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            node: None,
            subject: None,
        }
    }

    /// Adds node context when the error has no more specific context already.
    pub fn at_node(mut self, node: impl Into<String>) -> Self {
        if self.node.is_none() {
            self.node = Some(node.into());
        }
        self
    }

    /// Adds definition context when the error has no node context already.
    pub fn at_definition(mut self, name: impl Into<String>) -> Self {
        if self.node.is_none() {
            self.node = Some(name.into());
            self.subject = Some(Box::new(ModelErrorSubject::Definition));
        }
        self
    }

    /// Adds placement context when the error has no node context already.
    /// Indices locate the placement within the root array or a group definition's children.
    pub fn at_placement(
        mut self,
        name: impl Into<String>,
        group: Option<&str>,
        indices: &[usize],
    ) -> Self {
        if self.node.is_none() {
            self.node = Some(name.into());
            self.subject = Some(Box::new(ModelErrorSubject::Placement {
                group: group.map(str::to_owned),
                indices: indices.to_vec(),
            }));
        }
        self
    }

    /// Adds material context when the error has no node context already.
    pub fn at_material(mut self, name: impl Into<String>) -> Self {
        if self.node.is_none() {
            self.node = Some(name.into());
            self.subject = Some(Box::new(ModelErrorSubject::Material));
        }
        self
    }

    /// Creates a failure for an unusable affine transform.
    pub fn singular_transform(message: impl Into<String>) -> Self {
        Self::new(ModelErrorKind::SingularTransform, message)
    }
}

fn humanize_node_name(name: &str) -> Option<&str> {
    // Keep the full key in ModelError for source-map lookup.
    let owner = name.match_indices(".__").find_map(|(offset, marker)| {
        let component = name[offset + marker.len()..].split('.').next()?;
        let index = component
            .strip_prefix("pipe_")
            .or_else(|| component.strip_prefix("assembly_def_"))
            .or_else(|| component.strip_prefix('s'))
            .or_else(|| {
                let (index, _) = component.strip_prefix(['d', 'l', 'm'])?.split_once('_')?;
                Some(index)
            })?;
        (!index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit()))
            .then_some(&name[..offset])
    });
    match owner {
        Some("__bzi" | "") => None,
        Some(owner) => Some(owner),
        None => Some(name),
    }
}

/// Severity of a non-fatal modeling diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiagnosticSeverity {
    /// Informational observation.
    Info,
    /// A condition that may merit attention.
    Warning,
}

/// Non-fatal observation emitted during a build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelDiagnostic {
    /// Stable identifier for the observation.
    pub code: String,
    /// Severity of the observation.
    pub severity: DiagnosticSeverity,
    /// Human-readable context.
    pub message: String,
    /// Node associated with the observation, when known.
    pub node: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_node_names_handle_assembly_module_and_loop_components() {
        for (name, context) in [
            ("__bzi.__assembly_def_12", ""),
            ("__bzi.__l0_m2..__d1_box", ""),
            ("cabinet.door.__m1_s0..__d2_box", " (node: cabinet.door)"),
            ("cabinet.__l2_1..__d2_box", " (node: cabinet)"),
            ("cabinet.__shelves", " (node: cabinet.__shelves)"),
            ("__bzi", " (node: __bzi)"),
        ] {
            let error = ModelError::new(ModelErrorKind::InvalidRecipe, "detail").at_node(name);
            assert_eq!(
                error.to_string(),
                format!("invalid recipe: detail{context}")
            );
            assert_eq!(error.node.as_deref(), Some(name));
        }
    }
}
