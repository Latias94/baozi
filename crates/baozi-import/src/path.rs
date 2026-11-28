use std::{borrow::Cow, collections::TryReserveError, fmt};

use fluent_uri::{Uri, UriRef};

/// An error in an asset path or its lexical resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PathError {
    /// A local path or its normalized form was empty.
    #[error("asset path is empty")]
    Empty,
    /// The supplied path contains a NUL byte.
    #[error("asset path contains a NUL byte")]
    Nul,
    /// Dot segments would traverse above the lexical root.
    #[error("asset path traverses above its root")]
    Escape,
    /// A Windows namespace prefix lacks a required root component.
    #[error("asset path has an incomplete root prefix")]
    IncompleteRoot,
    /// The normalized path's prefix would conflict with its path type.
    #[error("normalizing the relative asset path would give it a drive or URI prefix")]
    AmbiguousPrefix,
    /// A local path resolver received a relative reference with a URI origin.
    #[error("resolving a relative reference from a URI requires a custom asset resolver")]
    RelativeToUri,
    /// The base or reference failed URI parsing or reference resolution.
    #[error("invalid asset URI or URI reference")]
    InvalidUri,
}

/// A UTF-8 asset location. Local paths use `/` separators, are normalized
/// lexically, and treat `~` as a literal. URI references are stored verbatim.
/// A single ASCII letter followed by a colon is interpreted as a Windows drive prefix.
/// UNC (`//server/share`), device (`//./device`), and verbatim (`//?/...`)
/// roots are recognized after converting backslashes to `/`. Three or more
/// leading separators collapse to a single `/`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AssetPath(String);

impl AssetPath {
    /// Normalizes a local path or stores an opaque URI spelling.
    /// The exact spelling `.` denotes the relative root for directory listing.
    pub fn new(path: impl AsRef<str>) -> Result<Self, PathError> {
        let path = path.as_ref();
        validate_input(path)?;
        if path == "." || has_uri_scheme(path) {
            return Ok(Self(path.to_owned()));
        }
        normalize_local(path).map(Self)
    }

    /// Resolves a relative reference against the declaring asset's directory.
    /// Rooted paths, drive-qualified paths, and URIs are independent references.
    /// A backend can supply URI-relative resolution through `AssetIo::resolve`.
    pub fn resolve_from_file(&self, reference: &str) -> Result<Self, PathError> {
        validate_input(reference)?;
        if reference.starts_with(['/', '\\'])
            || has_drive_prefix(reference)
            || has_uri_scheme(reference)
        {
            return Self::new(reference);
        }
        if self.is_uri() {
            return Err(PathError::RelativeToUri);
        }

        let (prefix, tail, root_depth) = local_prefix(&self.0);
        let directory = if root_depth > 0 && tail.split('/').count() <= root_depth {
            tail
        } else {
            tail.rsplit_once('/').map_or("", |(directory, _)| directory)
        };
        if prefix.is_empty() && directory.is_empty() {
            return normalize_local(reference).map(Self);
        }

        let mut joined = String::from(directory);
        if !directory.is_empty() {
            joined.push('/');
        }
        joined.push_str(reference);
        normalize_components(prefix, &joined, root_depth).map(Self)
    }

    /// Resolves an RFC 3986 reference against this URI using its query and path as the base.
    /// Resolution discards the base fragment and preserves escapes in the surviving components.
    pub fn resolve_uri_relative(&self, reference: &str) -> Result<Self, PathError> {
        if reference.contains('\0') {
            return Err(PathError::Nul);
        }
        if !self.is_uri() {
            return Err(PathError::InvalidUri);
        }
        let base = Uri::parse(self.as_str()).map_err(|_| PathError::InvalidUri)?;
        let reference = UriRef::parse(reference).map_err(|_| PathError::InvalidUri)?;
        let resolved = reference
            .resolve_against(&base.strip_fragment())
            .map_err(|_| PathError::InvalidUri)?;
        if !has_uri_scheme(resolved.as_str()) {
            return Err(PathError::AmbiguousPrefix);
        }
        Ok(Self(resolved.into_string()))
    }

    /// Borrows the stored path or URI spelling.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the extension of the last path component, excluding the query,
    /// fragment, and authority of a URI. A `data:` URI has no path extension.
    pub fn extension(&self) -> Option<&str> {
        let path = if self.is_uri() {
            let (scheme, rest) = self.0.split_once(':')?;
            if scheme.eq_ignore_ascii_case("data") {
                return None;
            }
            let path = rest.split(['?', '#']).next()?;
            match path.strip_prefix("//") {
                Some(authority_and_path) => authority_and_path.split_once('/')?.1,
                None => path,
            }
        } else {
            let (_, tail, root_depth) = local_prefix(&self.0);
            if root_depth > 0 && tail.split('/').count() <= root_depth {
                return None;
            }
            tail
        };
        let (stem, extension) = path.rsplit('/').next()?.rsplit_once('.')?;
        (!stem.is_empty() && !extension.is_empty()).then_some(extension)
    }

    /// Returns whether the path has a URI scheme.
    pub fn is_uri(&self) -> bool {
        has_uri_scheme(&self.0)
    }

    pub(crate) fn is_relative_root(&self) -> bool {
        self.0 == "."
    }

    /// Copies parts that already form a normalized path when concatenated.
    pub(crate) fn try_from_normalized_parts(parts: &[&str]) -> Result<Self, TryReserveError> {
        let length = parts
            .iter()
            .map(|part| part.len())
            .fold(0, usize::saturating_add);
        let mut path = String::new();
        path.try_reserve_exact(length)?;
        for part in parts {
            path.push_str(part);
        }
        Ok(Self(path))
    }

    /// Borrows the normalized direct child leading to this local path, including its directory prefix.
    pub(crate) fn child_of(&self, directory: &Self) -> Option<&str> {
        if self.is_uri() || self.is_relative_root() {
            return None;
        }
        let (prefix, tail, _) = local_prefix(self.as_str());
        let (dir_prefix, dir_tail, _) = local_prefix(directory.as_str());
        if prefix != dir_prefix {
            return None;
        }
        let remainder = if dir_tail.is_empty() || directory.is_relative_root() {
            tail
        } else {
            tail.strip_prefix(dir_tail)?.strip_prefix('/')?
        };
        if remainder.is_empty() {
            return None;
        }
        let component_len = remainder.find('/').unwrap_or(remainder.len());
        Some(&self.0[..self.0.len() - remainder.len() + component_len])
    }
}

impl fmt::Display for AssetPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

fn validate_input(path: &str) -> Result<(), PathError> {
    if path.is_empty() {
        return Err(PathError::Empty);
    }
    if path.contains('\0') {
        return Err(PathError::Nul);
    }
    Ok(())
}

pub(crate) fn has_drive_prefix(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
}

fn has_uri_scheme(path: &str) -> bool {
    let Some((scheme, _)) = path.split_once(':') else {
        return false;
    };
    let [first, rest @ ..] = scheme.as_bytes() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && !rest.is_empty()
        && rest
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
}

/// Splits a slash-delimited host path into a prefix, its tail, and the number of
/// leading tail components that belong to the root.
fn local_prefix(path: &str) -> (&str, &str, usize) {
    if has_drive_prefix(path) {
        let end = if path[2..].starts_with('/') { 3 } else { 2 };
        return (&path[..end], &path[end..], 0);
    }
    if let Some(tail) = path.strip_prefix("//?/") {
        let is_unc = tail
            .split('/')
            .find(|part| !part.is_empty() && *part != ".")
            .is_some_and(|part| part.eq_ignore_ascii_case("UNC"));
        return ("//?/", tail, if is_unc { 3 } else { 1 });
    }
    if let Some(tail) = path.strip_prefix("//./") {
        return ("//./", tail, 1);
    }
    if let Some(tail) = path
        .strip_prefix("//")
        .filter(|tail| !tail.starts_with('/'))
    {
        return ("//", tail, 2);
    }
    if let Some(tail) = path.strip_prefix('/') {
        return ("/", tail, 0);
    }
    ("", path, 0)
}

fn normalize_local(path: &str) -> Result<String, PathError> {
    let path = if path.contains('\\') {
        Cow::Owned(path.replace('\\', "/"))
    } else {
        Cow::Borrowed(path)
    };
    let (prefix, tail, root_depth) = local_prefix(&path);
    normalize_components(prefix, tail, root_depth)
}

fn normalize_components(prefix: &str, tail: &str, root_depth: usize) -> Result<String, PathError> {
    let mut normalized = String::from(prefix);
    let mut depth = 0;
    for component in tail.split(['/', '\\']) {
        match component {
            "" | "." => {}
            ".." => {
                if depth <= root_depth {
                    return Err(PathError::Escape);
                }
                let last = normalized[prefix.len()..].rfind('/').unwrap_or(0);
                normalized.truncate(prefix.len() + last);
                depth -= 1;
            }
            component => {
                if depth == 0 && prefix.ends_with(':') && component.contains(':') {
                    return Err(PathError::AmbiguousPrefix);
                }
                if depth > 0 {
                    normalized.push('/');
                }
                normalized.push_str(component);
                depth += 1;
            }
        }
    }
    if depth < root_depth {
        return Err(PathError::IncompleteRoot);
    }
    if normalized.is_empty() {
        return Err(PathError::Empty);
    }
    if prefix.is_empty() && (has_drive_prefix(&normalized) || has_uri_scheme(&normalized)) {
        return Err(PathError::AmbiguousPrefix);
    }
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_roots_normalize_independently_of_separator_spelling() {
        for (raw, expected) in [
            (
                r"\\server\share\models\mesh.gltf",
                "//server/share/models/mesh.gltf",
            ),
            (
                r"/\server/share\models\mesh.gltf",
                "//server/share/models/mesh.gltf",
            ),
            (
                r"//.\fixture.device\mesh.gltf",
                "//./fixture.device/mesh.gltf",
            ),
            (r"/\?\C:\models\mesh.gltf", "//?/C:/models/mesh.gltf"),
            (
                r"\\?\\UNC\server\share\models\mesh.gltf",
                "//?/UNC/server/share/models/mesh.gltf",
            ),
        ] {
            let path = AssetPath::new(raw).unwrap();
            assert_eq!(path.as_str(), expected, "{raw:?}");
            assert_eq!(AssetPath::new(path.as_str()).unwrap(), path);
        }
    }

    #[test]
    fn three_or_more_leading_separators_collapse_to_one() {
        for raw in [
            "///models/mesh.gltf",
            "////models//./mesh.gltf",
            r"\\\models\mesh.gltf",
        ] {
            let path = AssetPath::new(raw).unwrap();
            assert_eq!(path.as_str(), "/models/mesh.gltf", "{raw:?}");
            assert_eq!(AssetPath::new(path.as_str()).unwrap(), path);
            assert_eq!(path.extension(), Some("gltf"));
            assert_eq!(
                path.resolve_from_file("../preview.bin").unwrap().as_str(),
                "/preview.bin"
            );
        }
    }

    #[test]
    fn canonical_windows_roots_keep_their_depth_when_resolving() {
        for root in [
            "//models/mesh.gltf",
            "//./fixture.device",
            "//?/C:",
            "//?/unc/server/share",
        ] {
            let path = AssetPath::new(root).unwrap();
            assert_eq!(path.as_str(), root);
            assert_eq!(path.extension(), None);
            let mesh = path.resolve_from_file(r"models\mesh.gltf").unwrap();
            assert_eq!(mesh.as_str(), format!("{root}/models/mesh.gltf"));
            assert_eq!(mesh.extension(), Some("gltf"));
            assert_eq!(
                mesh.resolve_from_file("../preview.bin").unwrap().as_str(),
                format!("{root}/preview.bin")
            );
            assert_eq!(
                mesh.resolve_from_file("../../preview.bin"),
                Err(PathError::Escape),
                "{root}"
            );
            assert_eq!(
                AssetPath::new(format!("{root}/../preview.bin")),
                Err(PathError::Escape),
                "{root}"
            );
        }
    }

    #[test]
    fn malformed_namespace_roots_are_rejected() {
        for raw in [
            "//",
            "//server",
            "//server/.",
            "//./",
            "//?/",
            "//?/UNC/server",
            "//?/UNC/server/.",
            r"\\",
            r"\\server",
            r"\\server\.",
            r"\\?\",
            r"\\?\UNC\server",
            r"\\.\",
        ] {
            assert_eq!(
                AssetPath::new(raw),
                Err(PathError::IncompleteRoot),
                "{raw:?}"
            );
        }
        assert_eq!(AssetPath::new("//../passwd"), Err(PathError::Escape));
    }

    #[test]
    fn drive_relative_paths_cannot_gain_another_prefix() {
        let origin = AssetPath::new(r"C:models\mesh.gltf").unwrap();
        assert_eq!(origin.as_str(), "C:models/mesh.gltf");
        assert_eq!(
            origin.resolve_from_file("../preview.bin").unwrap().as_str(),
            "C:preview.bin"
        );
        assert_eq!(
            origin.resolve_from_file("../C:preview.bin"),
            Err(PathError::AmbiguousPrefix)
        );
        assert_eq!(
            AssetPath::new("C:models/../asset:preview.bin"),
            Err(PathError::AmbiguousPrefix)
        );
        assert_eq!(
            AssetPath::new(r"C:\models\mesh.gltf").unwrap().as_str(),
            "C:/models/mesh.gltf"
        );
    }

    #[test]
    fn uri_extensions_come_from_the_path_not_the_authority_or_payload() {
        for (raw, extension) in [
            ("asset:models/cube.gltf?v=1#mesh", Some("gltf")),
            ("asset:/models/cube.gltf#mesh", Some("gltf")),
            ("asset://fixture.test/models/cube.gltf", Some("gltf")),
            ("asset://fixture.test", None),
            ("DaTa:text/plain,models/cube.gltf", None),
            ("data:/fixture.gltf", None),
        ] {
            let path = AssetPath::new(raw).unwrap();
            assert_eq!(path.as_str(), raw);
            assert_eq!(path.extension(), extension, "{raw:?}");
        }
    }
}
