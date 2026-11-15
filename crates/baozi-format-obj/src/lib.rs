#![forbid(unsafe_code)]

mod detect;
mod error;
mod mesh_builder;
mod mtl;
mod obj;
mod options;
mod parser;

#[cfg(test)]
mod control_tests;

pub(crate) use error::ObjFailure;
pub use error::ObjFailureCode;
pub use options::{ObjImportOptions, ObjTextDecodingMode};

use baozi_import::authoring::FormatId;
use baozi_import::{
    CapabilityStatus, CompiledOptions, DetectionOutcome, DetectionResult, DetectionScope, Format,
    FormatCapability, FormatDescriptor, FormatEncoding, FormatOptionLayers, FormatOptionSchema,
    OptionCompileError, OptionCompileScope, ParseContext, ParseResult, Probe, ReadHint,
    RegistryBuildScope, RegistryBuilder, RegistryRegistrationError, StaticFormatDescriptor,
    TextBomPolicy, TextControlPolicy, TextDecodingMode, TextHardCaps, TextLexicalMode, TextNewline,
    TextProfile, TextSourceEncoding,
};

pub const FORMAT_ID: &str = "org.baozi.obj";
const MATERIAL_TEXTURE_ROLE: &str = "material-texture";
const MATERIAL_LIBRARY_ROLE: &str = "material-library";

pub struct ObjImporter;

const FORMAT_DESCRIPTOR: FormatDescriptor = FormatDescriptor::from_static(
    &StaticFormatDescriptor {
        id: FormatId::from_static(FORMAT_ID),
        display_name: "Wavefront OBJ",
        extensions: &["obj"],
        media_types: &["model/obj", "text/plain"],
        encoding: FormatEncoding::Text,
        text_profile: Some(obj_text_profile()),
        capabilities: &[
            (FormatCapability::Geometry, CapabilityStatus::Supported),
            (FormatCapability::Hierarchy, CapabilityStatus::Partial),
            (FormatCapability::Materials, CapabilityStatus::Partial),
            (FormatCapability::Textures, CapabilityStatus::Partial),
            (
                FormatCapability::CamerasLights,
                CapabilityStatus::Unsupported,
            ),
            (FormatCapability::Animation, CapabilityStatus::Unsupported),
            (FormatCapability::Skinning, CapabilityStatus::Unsupported),
            (
                FormatCapability::MorphTargets,
                CapabilityStatus::Unsupported,
            ),
            (FormatCapability::Metadata, CapabilityStatus::Partial),
            (
                FormatCapability::CompressionContainers,
                CapabilityStatus::Unsupported,
            ),
            (
                FormatCapability::CoordinatesUnits,
                CapabilityStatus::ParsedLossy,
            ),
            (FormatCapability::Diagnostics, CapabilityStatus::Supported),
            (
                FormatCapability::ResourceLimits,
                CapabilityStatus::Supported,
            ),
        ],
        dependency_roles: &[
            (
                material_library_role(),
                baozi_import::DependencyRequirement::Optional,
            ),
            (
                material_texture_role(),
                baozi_import::DependencyRequirement::Optional,
            ),
        ],
        notes: "OBJ/MTL importer for ordered point, line and surface geometry, vertex colors and session-snapshotted diffuse, specular, opacity and height textures",
        docs_path: Some("docs/formats/obj.md"),
    },
);

pub fn format_descriptor() -> FormatDescriptor {
    FORMAT_DESCRIPTOR.clone()
}

pub(crate) const fn obj_text_profile() -> TextProfile {
    let hard_caps = match TextHardCaps::new(
        512 * 1024 * 1024,
        1024 * 1024 * 1024,
        64 * 1024 * 1024,
        1_000_000_000,
        64 * 1024 * 1024,
    ) {
        Ok(value) => value,
        Err(_) => panic!("static OBJ text hard caps must be valid"),
    };
    TextProfile::from_static(
        hard_caps,
        &[TextSourceEncoding::Utf8],
        TextBomPolicy::Accepted,
        &[TextNewline::Lf, TextNewline::CrLf],
        TextLexicalMode::AsciiSyntaxUtf8Values,
        &[
            TextDecodingMode::RejectInvalid,
            TextDecodingMode::ReplaceInvalidUtf8,
        ],
        TextControlPolicy::AllowHorizontalTab,
    )
}

#[allow(
    clippy::result_large_err,
    reason = "registration errors remain allocation-free at this trusted configuration boundary"
)]
pub fn register(registry: &mut RegistryBuilder) -> Result<(), RegistryRegistrationError> {
    registry.register(ObjImporter)
}

pub(crate) const fn material_library_role() -> baozi_import::DependencyRoleId {
    baozi_import::DependencyRoleId::from_static(MATERIAL_LIBRARY_ROLE)
}

pub(crate) const fn material_texture_role() -> baozi_import::DependencyRoleId {
    baozi_import::DependencyRoleId::from_static(MATERIAL_TEXTURE_ROLE)
}

impl Format for ObjImporter {
    type Options = ObjImportOptions;

    fn descriptor(&self) -> FormatDescriptor {
        format_descriptor()
    }

    fn option_schema(&self) -> Option<FormatOptionSchema> {
        Some(options::option_schema())
    }

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        options::compile_defaults(scope)
    }

    fn compile_options(
        &self,
        scope: &mut OptionCompileScope<'_>,
        defaults: &Self::Options,
        layers: FormatOptionLayers<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        options::compile_options(scope, defaults, layers)
    }

    fn detect(
        &self,
        probe: &Probe<'_>,
        hint: &ReadHint,
        scope: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        detect::can_read(probe, hint, scope)
    }

    fn parse(
        &self,
        options: &Self::Options,
        context: &mut ParseContext<'_, '_>,
    ) -> ParseResult<()> {
        parser::read_obj(options, context)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use baozi_import::{
        FormatSelection, ImportConfigOverlay, ImportOperationControl, ImportRequest,
        ImportRequestLayer, OptionCompileLimits, RegistryBuildLimits,
    };
    use baozi_io::AssetPath;
    use baozi_test_support::assert_support_matrix_row;

    #[test]
    fn descriptor_uses_qualified_identity_and_optional_dependencies() {
        let descriptor = format_descriptor();
        assert_eq!(descriptor.id().as_str(), FORMAT_ID);
        assert_eq!(
            descriptor
                .dependency_roles()
                .map(|(role, requirement)| (role.as_str(), requirement))
                .collect::<Vec<_>>(),
            vec![
                (
                    MATERIAL_LIBRARY_ROLE,
                    baozi_import::DependencyRequirement::Optional
                ),
                (
                    MATERIAL_TEXTURE_ROLE,
                    baozi_import::DependencyRequirement::Optional
                ),
            ]
        );
    }

    #[test]
    fn support_matrix_matches_format_descriptor() {
        assert_support_matrix_row("baozi-format-obj", &format_descriptor());
    }

    #[test]
    fn complete_batch_path_imports_triangle() {
        let mut registry = RegistryBuilder::new();
        register(&mut registry).expect("OBJ registration");
        let registry = registry
            .freeze(RegistryBuildLimits::default())
            .expect("OBJ registry freeze");
        let config = ImportConfigOverlay::default().with_format_selection(FormatSelection::Forced(
            FormatId::new(FORMAT_ID).expect("static OBJ format id"),
        ));
        let request = ImportRequest::new().with_caller_layer(ImportRequestLayer::new(config));
        let request = registry
            .plan(&request, OptionCompileLimits::default())
            .expect("OBJ request compilation");
        let report = request
            .read_bytes(
                AssetPath::new("triangle.obj").expect("test source path"),
                b"o triangle\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
                ImportOperationControl::default(),
            )
            .expect("complete-batch OBJ import");

        assert!(report.diagnostics().is_empty());
    }
}
