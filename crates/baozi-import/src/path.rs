use std::{borrow::Cow, fmt};

/// An error in an asset path or its lexical resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PathError {
    #[error("asset path is empty")]
    Empty,
    #[error("asset path contains a NUL byte")]
    Nul,
    #[error("asset path traverses above its root")]
    Escape,
    #[error("asset path has an incomplete root prefix")]
    IncompleteRoot,
    #[error("normalizing the relative asset path would give it a drive or URI prefix")]
    AmbiguousPrefix,
    #[error("resolving a relative reference from a URI requires a custom asset resolver")]
    RelativeToUri,
}

/// A UTF-8 asset location. Local paths use `/` separators, are normalized
/// lexically, and treat `~` as a literal. URI references are stored verbatim.
/// A single ASCII letter followed by a colon is interpreted as a Windows drive prefix.
/// Pass ordinary UNC and device roots with leading backslashes even though
/// their stored representation uses forward slashes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AssetPath(String);

impl AssetPath {
    pub fn new(path: impl AsRef<str>) -> Result<Self, PathError> {
        let path = path.as_ref();
        validate_input(path)?;
        if has_uri_scheme(path) {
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
            return Self::new(reference);
        }

        let mut joined = String::from(directory);
        if !directory.is_empty() {
            joined.push('/');
        }
        joined.push_str(reference);
        normalize_components(prefix, &joined, root_depth).map(Self)
    }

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
    let windows_root = path.starts_with(r"\\") || path.starts_with("//?/");
    let path = if path.contains('\\') {
        Cow::Owned(path.replace('\\', "/"))
    } else {
        Cow::Borrowed(path)
    };
    if !windows_root && let Some(tail) = path.strip_prefix("//") {
        if !tail.starts_with('/')
            && !tail.starts_with("./")
            && tail != "."
            && tail
                .split('/')
                .filter(|part| !matches!(*part, "" | "." | ".."))
                .nth(1)
                .is_none()
        {
            return Err(PathError::IncompleteRoot);
        }
        return normalize_components("/", tail, 0);
    }
    let (prefix, tail, root_depth) = local_prefix(&path);
    if windows_root && root_depth == 0 {
        return Err(PathError::IncompleteRoot);
    }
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
    fn unc_parent_resolution_stays_within_the_share() {
        let origin = AssetPath::new(r"\\?\\UNC\server\share\models\model.gltf").unwrap();
        assert_eq!(origin.as_str(), "//?/UNC/server/share/models/model.gltf");
        assert_eq!(
            origin.resolve_from_file("../texture.png").unwrap().as_str(),
            "//?/UNC/server/share/texture.png"
        );
        assert_eq!(
            origin.resolve_from_file("../../texture.png"),
            Err(PathError::Escape)
        );
        assert_eq!(
            AssetPath::new(r"\\?\\UNC\server\share\..\texture.png"),
            Err(PathError::Escape)
        );
    }

    #[test]
    fn unix_double_slash_keeps_the_filename_outside_the_root() {
        for raw in ["//models/mesh.gltf", "//./models/mesh.gltf"] {
            let path = AssetPath::new(raw).unwrap();
            assert_eq!(path.as_str(), "/models/mesh.gltf");
            assert_eq!(path.extension(), Some("gltf"));
            assert_eq!(
                path.resolve_from_file("../preview.bin").unwrap().as_str(),
                "/preview.bin"
            );
        }
        assert_eq!(
            AssetPath::new("//./mesh.gltf").unwrap().as_str(),
            "/mesh.gltf"
        );
    }

    #[test]
    fn windows_roots_keep_their_namespace_when_resolving() {
        let share = AssetPath::new(r"\\fixture.test\asset.share").unwrap();
        assert_eq!(share.as_str(), "//fixture.test/asset.share");
        assert_eq!(share.extension(), None);
        let mesh = share.resolve_from_file(r"models\mesh.gltf").unwrap();
        assert_eq!(mesh.as_str(), "//fixture.test/asset.share/models/mesh.gltf");
        assert_eq!(mesh.extension(), Some("gltf"));
        assert_eq!(
            mesh.resolve_from_file("../preview.bin").unwrap().as_str(),
            "//fixture.test/asset.share/preview.bin"
        );
        assert_eq!(
            mesh.resolve_from_file("../../preview.bin"),
            Err(PathError::Escape)
        );

        for (raw, normalized) in [
            (
                r"\\.\fixture.device\mesh.gltf",
                "//./fixture.device/mesh.gltf",
            ),
            (r"\\?\C:\models\mesh.gltf", "//?/C:/models/mesh.gltf"),
        ] {
            let path = AssetPath::new(raw).unwrap();
            assert_eq!(path.as_str(), normalized);
            assert_eq!(path.extension(), Some("gltf"));
        }
    }

    #[test]
    fn incomplete_namespace_roots_are_rejected() {
        for raw in [
            "//",
            "//server",
            "//?/",
            "//?/UNC/server",
            "//?/UNC/server/.",
            r"\\",
            r"\\server",
            r"\\server\.",
            r"\\\fixture.test\asset.share",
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
