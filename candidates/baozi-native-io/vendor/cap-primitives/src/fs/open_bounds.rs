//! Bounds for Baozi's normalized, read-only native asset opens.

/// Whether the backend's read-only asset open path has been reviewed.
///
/// Runtime target qualification remains the embedding adapter's responsibility.
/// The extra namespace traversal enabled by `racy_asserts` is not admitted.
pub const READ_ONLY_ASSET_OPEN_SUPPORTED: bool =
    !cfg!(racy_asserts) && cfg!(any(target_os = "linux", target_os = "macos", windows));

/// Maximum successful manual symlink expansions during one open.
///
/// This preserves upstream's distinct Windows and rustix limits. It does not
/// describe the number of links resolved inside a native syscall.
pub const MAX_SYMLINK_EXPANSIONS: u8 = if cfg!(windows) { 63 } else { 40 };

/// Maximum length of a manually expanded symlink target.
///
/// Units are bytes on Unix and UTF-16 code units on Windows. This limit applies
/// before constructing the target's component worklist. Native fast-path opens
/// resolve links inside the OS without returning targets to this resolver.
pub const MAX_SYMLINK_TARGET_UNITS: usize = 4096;

/// Maximum Linux `openat2` calls before returning or using the manual fallback.
///
/// This is the total number of attempts, not a number of additional retries.
/// Other platforms do not use this fast path.
pub const MAX_OPENAT2_ATTEMPTS: usize = if cfg!(target_os = "linux") { 4 } else { 0 };

#[cfg(windows)]
pub(crate) const LINK_READ_BUFFER_BYTES: usize =
    windows_sys::Win32::Storage::FileSystem::MAXIMUM_REPARSE_DATA_BUFFER_SIZE as usize;
