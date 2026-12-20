#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

/// Verification status of a Turnip A8xx Vulkan driver package (`FR-DRV-2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverTrustStatus {
    Verified,
    UnverifiedUserImport,
    ShaMismatch,
}

/// Validates a ZIP member path against Zip-Slip traversal (`FR-DRV-3`).
#[must_use]
pub fn is_safe_zip_member_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.starts_with('\\')
        && !path.split(['/', '\\']).any(|seg| seg == "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_slip_guard() {
        assert!(is_safe_zip_member_path("libvulkan_freedreno.so"));
        assert!(!is_safe_zip_member_path("../evil.so"));
        assert!(!is_safe_zip_member_path("/etc/passwd"));
    }
}
