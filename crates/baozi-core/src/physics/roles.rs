use std::ops::{BitAnd, BitOr, Not};

/// Independent roles for a mesh instance. Each consumer selects the relevant bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "WireRoles", into = "WireRoles"))]
pub struct GeometryRoleFlags(u8);

impl GeometryRoleFlags {
    /// Contributes to the visible scene.
    pub const VISUAL: Self = Self(1 << 0);
    /// Acts as an explicit collision shape.
    pub const COLLIDER: Self = Self(1 << 1);
    /// Contributes to structural mass and inertia.
    pub const STRUCTURAL_MASS: Self = Self(1 << 2);
    /// Contributes to manufacturing exports and watertightness checks.
    pub const MANUFACTURABLE: Self = Self(1 << 3);

    /// Solid geometry with both physical and visible roles.
    pub const SOLID_DEFAULT: Self = Self(Self::STRUCTURAL_VISUAL.0 | Self::COLLIDER.0);
    /// Visible structural geometry, optionally paired with a separate collider.
    pub const STRUCTURAL_VISUAL: Self =
        Self(Self::VISUAL.0 | Self::STRUCTURAL_MASS.0 | Self::MANUFACTURABLE.0);
    /// A dedicated collision proxy.
    pub const COLLIDER_ONLY: Self = Self::COLLIDER;
    /// A rendered decal or other visual-only surface overlay.
    pub const DECAL_OVERLAY: Self = Self::VISUAL;

    /// Returns the packed role bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Decodes a mask containing only known bits.
    pub const fn from_bits(bits: u8) -> Option<Self> {
        if bits & !Self::SOLID_DEFAULT.0 == 0 {
            Some(Self(bits))
        } else {
            None
        }
    }

    /// Returns whether every requested role is set.
    pub const fn contains(self, roles: Self) -> bool {
        self.0 & roles.0 == roles.0
    }

    /// Returns whether the instance has the default role for generic imported meshes.
    pub const fn is_default(&self) -> bool {
        self.0 == Self::STRUCTURAL_VISUAL.0
    }

    /// Returns whether the role includes visible geometry.
    pub const fn is_visual(self) -> bool {
        self.contains(Self::VISUAL)
    }

    /// Returns whether the role includes collision geometry.
    pub const fn is_collision(self) -> bool {
        self.contains(Self::COLLIDER)
    }

    /// Returns whether the role contributes to mass and inertia.
    pub const fn is_structural_mass(self) -> bool {
        self.contains(Self::STRUCTURAL_MASS)
    }

    /// Returns whether the role contributes to manufacturing geometry.
    pub const fn is_manufacturable(self) -> bool {
        self.contains(Self::MANUFACTURABLE)
    }

    /// Returns whether the role is included by the given geometry filter.
    pub const fn matches(self, filter: GeometryRoleFilter) -> bool {
        match filter {
            GeometryRoleFilter::VisualOnly => self.is_visual(),
            GeometryRoleFilter::CollisionOnly => self.is_collision(),
            GeometryRoleFilter::All => true,
            GeometryRoleFilter::StructuralVisual => self.is_visual() && self.is_structural_mass(),
            GeometryRoleFilter::Manufacturable => self.is_manufacturable(),
        }
    }
}

impl Default for GeometryRoleFlags {
    fn default() -> Self {
        Self::STRUCTURAL_VISUAL
    }
}

impl BitOr for GeometryRoleFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitAnd for GeometryRoleFlags {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl Not for GeometryRoleFlags {
    type Output = Self;

    fn not(self) -> Self {
        Self(Self::SOLID_DEFAULT.0 & !self.0)
    }
}

/// Compatibility name for the previous collision role API.
pub type CollisionRole = GeometryRoleFlags;

#[allow(non_upper_case_globals)]
impl GeometryRoleFlags {
    /// Legacy spelling of [`Self::STRUCTURAL_VISUAL`].
    pub const Visual: Self = Self::STRUCTURAL_VISUAL;
    /// Legacy spelling of [`Self::COLLIDER_ONLY`].
    pub const Collision: Self = Self::COLLIDER_ONLY;
    /// Legacy spelling of [`Self::SOLID_DEFAULT`].
    pub const VisualAndCollision: Self = Self::SOLID_DEFAULT;
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
enum WireRoles {
    Visual,
    Collision,
    VisualAndCollision,
    Flags(u8),
}

#[cfg(feature = "serde")]
impl From<GeometryRoleFlags> for WireRoles {
    fn from(roles: GeometryRoleFlags) -> Self {
        match roles {
            GeometryRoleFlags::STRUCTURAL_VISUAL => Self::Visual,
            GeometryRoleFlags::COLLIDER_ONLY => Self::Collision,
            GeometryRoleFlags::SOLID_DEFAULT => Self::VisualAndCollision,
            _ => Self::Flags(roles.bits()),
        }
    }
}

#[cfg(feature = "serde")]
impl TryFrom<WireRoles> for GeometryRoleFlags {
    type Error = &'static str;

    fn try_from(roles: WireRoles) -> Result<Self, Self::Error> {
        match roles {
            WireRoles::Visual => Ok(Self::STRUCTURAL_VISUAL),
            WireRoles::Collision => Ok(Self::COLLIDER_ONLY),
            WireRoles::VisualAndCollision => Ok(Self::SOLID_DEFAULT),
            WireRoles::Flags(bits) => Self::from_bits(bits).ok_or("unknown geometry role bits"),
        }
    }
}

/// Selects mesh instances by the geometry roles they provide.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum GeometryRoleFilter {
    /// Includes instances with a visible role.
    #[default]
    #[cfg_attr(feature = "serde", serde(alias = "VisualOnly", alias = "visual"))]
    VisualOnly,
    /// Includes instances with an explicit collision role.
    #[cfg_attr(feature = "serde", serde(alias = "CollisionOnly", alias = "collider"))]
    CollisionOnly,
    /// Includes every instance.
    #[cfg_attr(feature = "serde", serde(alias = "All"))]
    All,
    /// Includes structural instances that are also visible.
    #[cfg_attr(
        feature = "serde",
        serde(alias = "StructuralVisual", alias = "structural-visual")
    )]
    StructuralVisual,
    /// Includes instances that comprise manufacturing geometry.
    #[cfg_attr(
        feature = "serde",
        serde(alias = "Manufacturable", alias = "manufacturing")
    )]
    Manufacturable,
}

#[cfg(all(test, feature = "serde"))]
mod tests {
    use super::GeometryRoleFilter;

    #[test]
    fn manufacturing_alias_preserves_canonical_role_filter() {
        let filter = GeometryRoleFilter::Manufacturable;
        for value in ["manufacturing", "manufacturable", "Manufacturable"] {
            assert_eq!(
                serde_json::from_value::<GeometryRoleFilter>(value.into()).unwrap(),
                filter
            );
        }
        assert_eq!(serde_json::to_value(filter).unwrap(), "manufacturable");
    }
}
