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
    #[error("normalizing the relative asset path would give it a drive or URI prefix")]
    AmbiguousPrefix,
    #[error("resolving a relative reference from a URI requires a custom asset resolver")]
    RelativeToUri,
}

/// A UTF-8 asset location. Local paths use `/` separators, are normalized
/// lexically, and treat `~` as a literal. URI references are stored verbatim.
/// A single ASCII letter followed by a colon is interpreted as a Windows drive prefix.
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

        let mut joined = String::from(prefix);
        if !directory.is_empty() {
            joined.push_str(directory);
            joined.push('/');
        }
        joined.push_str(reference);
        Self::new(joined)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the extension of the last path component, if present. For a
    /// hierarchical URI this uses its path without the query or fragment.
    pub fn extension(&self) -> Option<&str> {
        let path = if self.is_uri() {
            let (_, rest) = self.0.split_once(':')?;
            let path = rest.split(['?', '#']).next()?;
            match path.strip_prefix("//") {
                Some(authority_and_path) => authority_and_path.split_once('/')?.1,
                None => path.strip_prefix('/')?,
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

    /// Returns whether the location is an opaque URI for a custom backend to resolve.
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
    let path = if path.contains('\\') {
        Cow::Owned(path.replace('\\', "/"))
    } else {
        Cow::Borrowed(path)
    };
    let (prefix, tail, root_depth) = local_prefix(&path);
    let mut normalized = String::from(prefix);
    let mut depth = 0;
    for component in tail.split('/') {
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
                if depth > 0 {
                    normalized.push('/');
                }
                normalized.push_str(component);
                depth += 1;
            }
        }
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
}
