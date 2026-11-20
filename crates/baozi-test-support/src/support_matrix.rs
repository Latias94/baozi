use baozi_import::{CapabilityStatus, DependencyRequirement, FormatCapability, FormatDescriptor};

const SUPPORT_MATRIX: &str = include_str!("../../../docs/formats/support-matrix.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupportMatrixColumn {
    Geometry,
    Hierarchy,
    Materials,
    Textures,
    CamerasLights,
    Animation,
    Skinning,
    MorphTargets,
    Metadata,
    CompressionContainers,
    CoordinatesUnits,
    ResourceLimits,
    Diagnostics,
}

impl SupportMatrixColumn {
    fn index(self) -> usize {
        match self {
            Self::Geometry => 2,
            Self::Hierarchy => 3,
            Self::Materials => 4,
            Self::Textures => 5,
            Self::CamerasLights => 6,
            Self::Animation => 7,
            Self::Skinning => 8,
            Self::MorphTargets => 9,
            Self::Metadata => 10,
            Self::CompressionContainers => 11,
            Self::CoordinatesUnits => 12,
            Self::ResourceLimits => 13,
            Self::Diagnostics => 15,
        }
    }
}

const MATRIX_CAPABILITY_COLUMNS: &[(SupportMatrixColumn, FormatCapability)] = &[
    (SupportMatrixColumn::Geometry, FormatCapability::Geometry),
    (SupportMatrixColumn::Hierarchy, FormatCapability::Hierarchy),
    (SupportMatrixColumn::Materials, FormatCapability::Materials),
    (SupportMatrixColumn::Textures, FormatCapability::Textures),
    (
        SupportMatrixColumn::CamerasLights,
        FormatCapability::CamerasLights,
    ),
    (SupportMatrixColumn::Animation, FormatCapability::Animation),
    (SupportMatrixColumn::Skinning, FormatCapability::Skinning),
    (
        SupportMatrixColumn::MorphTargets,
        FormatCapability::MorphTargets,
    ),
    (SupportMatrixColumn::Metadata, FormatCapability::Metadata),
    (
        SupportMatrixColumn::CompressionContainers,
        FormatCapability::CompressionContainers,
    ),
    (
        SupportMatrixColumn::CoordinatesUnits,
        FormatCapability::CoordinatesUnits,
    ),
    (
        SupportMatrixColumn::ResourceLimits,
        FormatCapability::ResourceLimits,
    ),
    (
        SupportMatrixColumn::Diagnostics,
        FormatCapability::Diagnostics,
    ),
];

pub fn assert_support_matrix_row(crate_name: &str, descriptor: &FormatDescriptor) {
    let row = support_matrix_row(crate_name);
    let columns = parse_markdown_row(row);
    let expected_crate = format!("`{crate_name}`");

    assert_eq!(
        columns.len(),
        17,
        "support matrix column count drifted for {crate_name}"
    );
    assert_eq!(columns[1], expected_crate);
    assert_eq!(
        columns[14],
        sidecar_label(descriptor),
        "support matrix Sidecars/archives column drifted for {crate_name}"
    );

    for (column, capability) in MATRIX_CAPABILITY_COLUMNS {
        let expected = capability_label(capability_status(descriptor, *capability));
        assert_eq!(
            columns[column.index()],
            expected,
            "support matrix {column:?} column drifted for {crate_name}"
        );
    }
}

fn support_matrix_row(crate_name: &str) -> &'static str {
    let needle = format!("| `{crate_name}` |");
    SUPPORT_MATRIX
        .lines()
        .find(|line| line.contains(&needle))
        .unwrap_or_else(|| panic!("support matrix row for {crate_name} was not found"))
}

fn parse_markdown_row(row: &str) -> Vec<String> {
    row.trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .map(str::to_owned)
        .collect()
}

fn capability_status(
    descriptor: &FormatDescriptor,
    capability: FormatCapability,
) -> CapabilityStatus {
    descriptor.capability_status(capability).unwrap_or_else(|| {
        panic!(
            "FormatDescriptor for {} does not declare {capability:?}",
            descriptor.id()
        )
    })
}

fn capability_label(status: CapabilityStatus) -> &'static str {
    match status {
        CapabilityStatus::Supported => "Supported",
        CapabilityStatus::Partial => "Partial",
        CapabilityStatus::ParsedLossy => "ParsedLossy",
        CapabilityStatus::IgnoredWithDiagnostic => "IgnoredWithDiagnostic",
        CapabilityStatus::Unsupported => "Unsupported",
        CapabilityStatus::Unknown => "Unknown",
        _ => "Unknown",
    }
}

fn sidecar_label(descriptor: &FormatDescriptor) -> &'static str {
    let mut roles = descriptor
        .dependency_roles()
        .map(|(_, requirement)| requirement);
    let Some(first) = roles.next() else {
        return "Unsupported";
    };
    if first == DependencyRequirement::Optional
        || roles.any(|requirement| requirement == DependencyRequirement::Optional)
    {
        "Partial"
    } else {
        "Supported"
    }
}
