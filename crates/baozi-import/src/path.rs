use std::{borrow::Cow, collections::TryReserveError, fmt, net::Ipv6Addr};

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
    /// The base or reference is invalid or cannot be resolved.
    #[error("invalid asset URI or URI reference")]
    InvalidUri,
    /// The resolved URI changes origin, has no comparable origin, or contains userinfo.
    #[error("asset URI cannot be resolved within the same origin")]
    CrossOrigin,
}

/// A UTF-8 asset location. Local paths use `/` separators, are normalized
/// lexically, and treat `~` as a literal. Hierarchical URIs have dot segments removed
/// from the path. Other URI components and opaque URIs retain their spelling.
/// A single ASCII letter followed by a colon is interpreted as a Windows drive prefix.
/// UNC (`//server/share`), device (`//./device`), and verbatim (`//?/...`)
/// roots are recognized after converting backslashes to `/`. Three or more
/// leading separators collapse to a single `/`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AssetPath(String);

impl AssetPath {
    /// Normalizes a local path or the path component of a hierarchical URI.
    /// The exact spelling `.` denotes the relative root for directory listing.
    pub fn new(path: impl AsRef<str>) -> Result<Self, PathError> {
        let path = path.as_ref();
        validate_input(path)?;
        if has_uri_scheme(path) {
            return normalize_uri(path).map(Self);
        }
        if path == "." {
            return Ok(Self(path.to_owned()));
        }
        normalize_local(path).map(Self)
    }

    /// Returns the directory containing this asset.
    ///
    /// A top-level relative path has directory `.`. Local roots are their own directory.
    /// A hierarchical URI resolves `.` against itself, producing a directory URI
    /// with a trailing slash. Opaque or malformed URIs are returned as-is.
    pub fn parent_dir(&self) -> Self {
        if self.is_uri() {
            return match self.resolve_uri(".") {
                Ok((base, directory))
                    if !base.scheme().as_str().eq_ignore_ascii_case("data")
                        && (base.authority().is_some()
                            || base.path().as_str().starts_with('/')) =>
                {
                    Self(directory.into_string())
                }
                _ => self.clone(),
            };
        }

        let (prefix, tail, root_depth) = local_prefix(self.as_str());
        let end = prefix.len() + local_parent_tail(tail, root_depth).len();
        let parent = if end == 0 { "." } else { &self.0[..end] };
        Self(parent.to_owned())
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

        let (prefix, tail, root_depth) = local_prefix(self.as_str());
        let directory = local_parent_tail(tail, root_depth);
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
    ///
    /// Absolute and network-path references can change the scheme, host, or port.
    /// Use [`Self::resolve_uri_same_origin`] when a reference must stay on the base origin.
    /// Resolution discards the base fragment and preserves escapes in the surviving components.
    pub fn resolve_uri_relative(&self, reference: &str) -> Result<Self, PathError> {
        let (_, resolved) = self.resolve_uri(reference)?;
        Ok(Self(resolved.into_string()))
    }

    /// Resolves an RFC 3986 reference and requires the same scheme, host, and effective port.
    ///
    /// Scheme and host spellings compare ASCII case-insensitively. IPv6 literals compare by
    /// address. An absent or empty port uses the scheme's registered default when known.
    /// A port that does not fit in a `u16` returns [`PathError::InvalidUri`].
    /// A `file:` URI, a URI without a nonempty host, or a different origin returns
    /// [`PathError::CrossOrigin`]. Userinfo in either the base or destination is also rejected.
    /// The returned URI preserves the spelling from resolution.
    pub fn resolve_uri_same_origin(&self, reference: &str) -> Result<Self, PathError> {
        let (base, resolved) = self.resolve_uri(reference)?;
        let scheme = base.scheme();
        if scheme.as_str().eq_ignore_ascii_case("file") || scheme != resolved.scheme() {
            return Err(PathError::CrossOrigin);
        }
        let (Some(base), Some(destination)) = (base.authority(), resolved.authority()) else {
            return Err(PathError::CrossOrigin);
        };
        if base.userinfo().is_some()
            || destination.userinfo().is_some()
            || base.host().is_empty()
            || !same_uri_host(base.host(), destination.host())
        {
            return Err(PathError::CrossOrigin);
        }
        let base_port = base.port_to_u16().map_err(|_| PathError::InvalidUri)?;
        let destination_port = destination
            .port_to_u16()
            .map_err(|_| PathError::InvalidUri)?;
        let default_port = scheme.default_port();
        if base_port.or(default_port) != destination_port.or(default_port) {
            return Err(PathError::CrossOrigin);
        }
        Ok(Self(resolved.into_string()))
    }

    fn resolve_uri(&self, reference: &str) -> Result<(Uri<&str>, Uri<String>), PathError> {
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
        Ok((base, resolved))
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

fn normalize_uri(path: &str) -> Result<String, PathError> {
    if let Ok(uri) = Uri::parse(path)
        && uri.path().as_str().starts_with('/')
        && !uri.scheme().as_str().eq_ignore_ascii_case("data")
    {
        // Resolving an absolute reference uses the same dot-segment rules as sidecar resolution.
        let reference = UriRef::parse(path).map_err(|_| PathError::InvalidUri)?;
        return reference
            .resolve_against(&uri.strip_fragment())
            .map(Uri::into_string)
            .map_err(|_| PathError::InvalidUri);
    }
    Ok(path.to_owned())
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

fn same_uri_host(base: &str, destination: &str) -> bool {
    if base.eq_ignore_ascii_case(destination) {
        return true;
    }
    let ipv6 = |host: &str| {
        host.strip_prefix('[')?
            .strip_suffix(']')?
            .parse::<Ipv6Addr>()
            .ok()
    };
    ipv6(base).is_some_and(|address| ipv6(destination) == Some(address))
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

fn local_parent_tail(tail: &str, root_depth: usize) -> &str {
    if root_depth > 0 && tail.split('/').count() <= root_depth {
        tail
    } else {
        tail.rsplit_once('/').map_or("", |(directory, _)| directory)
    }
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

    #[test]
    fn parent_dirs_preserve_local_roots_and_uri_directory_syntax() {
        for (path, expected) in [
            ("model.pvx", "."),
            ("models/robot/model.pvx", "models/robot"),
            (".", "."),
            ("/model.pvx", "/"),
            ("/", "/"),
            ("C:model.pvx", "C:"),
            (r"C:\model.pvx", "C:/"),
            (r"\\server\share\model.pvx", "//server/share"),
            ("//server/share", "//server/share"),
            (r"\\?\C:\models\model.pvx", "//?/C:/models"),
            ("//?/C:/model.pvx", "//?/C:"),
            ("//?/unc/server/share/model.pvx", "//?/unc/server/share"),
            ("//?/unc/server/share", "//?/unc/server/share"),
            ("//./fixture.device/model.pvx", "//./fixture.device"),
            (
                "https://example.test/models/cube.pvx?v=1#preview",
                "https://example.test/models/",
            ),
            (
                "https://example.test/models/",
                "https://example.test/models/",
            ),
            ("https://example.test?x=1", "https://example.test/"),
            ("asset:/models/cube.pvx", "asset:/models/"),
            ("file:///models/cube.pvx", "file:///models/"),
            ("data:,inline", "data:,inline"),
            ("data:/not/a/directory", "data:/not/a/directory"),
            ("urn:isbn:0451450523", "urn:isbn:0451450523"),
            ("mailto:user@example.test", "mailto:user@example.test"),
        ] {
            assert_eq!(
                AssetPath::new(path).unwrap().parent_dir(),
                AssetPath::new(expected).unwrap(),
                "{path:?}"
            );
        }
    }

    #[test]
    fn same_origin_resolution_preserves_rfc_reference_spelling() {
        let origin =
            AssetPath::new("https://cdn.example.test/models/cube.pvx?v=1#preview").unwrap();
        for (reference, expected) in [
            ("../a%20b.bin", "https://cdn.example.test/a%20b.bin"),
            ("/mesh.bin", "https://cdn.example.test/mesh.bin"),
            ("", "https://cdn.example.test/models/cube.pvx?v=1"),
            (
                "#bounds",
                "https://cdn.example.test/models/cube.pvx?v=1#bounds",
            ),
            ("?v=2", "https://cdn.example.test/models/cube.pvx?v=2"),
            (
                "HTTPS://CDN.EXAMPLE.TEST:0443/mesh.bin",
                "HTTPS://CDN.EXAMPLE.TEST:0443/mesh.bin",
            ),
            (
                "//cdn.example.test:/mesh.bin",
                "https://cdn.example.test:/mesh.bin",
            ),
        ] {
            assert_eq!(
                origin.resolve_uri_same_origin(reference).unwrap().as_str(),
                expected,
                "{reference:?}"
            );
        }

        for (origin, reference, expected) in [
            (
                "https://cdn.example.test:9443/cube.pvx",
                "mesh.bin",
                "https://cdn.example.test:9443/mesh.bin",
            ),
            (
                "http://[2001:db8::1]/cube.pvx",
                "//[2001:0DB8:0:0:0:0:0:1]:80/mesh.bin",
                "http://[2001:0DB8:0:0:0:0:0:1]:80/mesh.bin",
            ),
            (
                "asset://bundle/cube.pvx",
                "mesh.bin",
                "asset://bundle/mesh.bin",
            ),
        ] {
            assert_eq!(
                AssetPath::new(origin)
                    .unwrap()
                    .resolve_uri_same_origin(reference)
                    .unwrap()
                    .as_str(),
                expected,
                "{origin:?} {reference:?}"
            );
        }
    }

    #[test]
    fn same_origin_resolution_rejects_origin_changes_and_missing_origins() {
        let origin = AssetPath::new("https://cdn.example.test/models/cube.pvx").unwrap();
        for reference in [
            "//other.example.test/mesh.bin",
            "https://other.example.test/mesh.bin",
            "http://cdn.example.test:443/mesh.bin",
            "//cdn.example.test:9443/mesh.bin",
            "https://cdn.example.test@other.example.test/mesh.bin",
            "https:/mesh.bin",
            "https:///mesh.bin",
            "FiLe:///fixtures/mesh.bin",
        ] {
            assert_eq!(
                origin.resolve_uri_same_origin(reference),
                Err(PathError::CrossOrigin),
                "{reference:?}"
            );
        }

        for (origin, reference) in [
            ("file:///fixtures/cube.pvx", "mesh.bin"),
            (
                "FiLe://cdn.example.test/cube.pvx",
                "//cdn.example.test/mesh.bin",
            ),
            ("https:/cube.pvx", "/mesh.bin"),
            ("https:///cube.pvx", "mesh.bin"),
            ("asset:opaque", "asset:another"),
            ("asset://bundle/cube.pvx", "//bundle:451/mesh.bin"),
            (
                "https://cdn.example.test:9443/cube.pvx",
                "//cdn.example.test/mesh.bin",
            ),
        ] {
            assert_eq!(
                AssetPath::new(origin)
                    .unwrap()
                    .resolve_uri_same_origin(reference),
                Err(PathError::CrossOrigin),
                "{origin:?} {reference:?}"
            );
        }

        for reference in ["bad%xy.bin", "//cdn.example.test:65536/mesh.bin"] {
            assert_eq!(
                origin.resolve_uri_same_origin(reference),
                Err(PathError::InvalidUri)
            );
        }
        assert_eq!(origin.resolve_uri_same_origin("a\0b"), Err(PathError::Nul));
        assert_eq!(
            AssetPath::new("model.pvx")
                .unwrap()
                .resolve_uri_same_origin("mesh.bin"),
            Err(PathError::InvalidUri)
        );
    }

    #[test]
    fn same_origin_resolution_rejects_userinfo_in_either_uri() {
        let clean = "https://cdn.example.test/models/cube.pvx";
        let credentialed = "https://reader:password@cdn.example.test/models/cube.pvx";
        for (base, reference) in [
            (clean, "//attacker:secret@cdn.example.test/tex.png"),
            (clean, "https://attacker@cdn.example.test/tex.png"),
            (clean, "//@cdn.example.test/tex.png"),
            (credentialed, "tex.png"),
            (credentialed, "https://cdn.example.test/tex.png"),
            (credentialed, "//reader:other@cdn.example.test/tex.png"),
        ] {
            assert_eq!(
                AssetPath::new(base)
                    .unwrap()
                    .resolve_uri_same_origin(reference),
                Err(PathError::CrossOrigin),
                "{base:?} {reference:?}"
            );
        }
    }
}
