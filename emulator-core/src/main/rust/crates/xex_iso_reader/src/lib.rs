#![forbid(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

/// XEX2 magic header bytes (`"XEX2"`).
pub const XEX2_MAGIC: [u8; 4] = *b"XEX2";

/// Returns `true` if `header` begins with the synthetic XEX2 magic signature.
#[must_use]
pub fn has_xex2_magic(header: &[u8]) -> bool {
    header.len() >= 4 && header[..4] == XEX2_MAGIC
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_synthetic_xex2_magic() {
        assert!(has_xex2_magic(b"XEX2\x00\x00\x00\x00"));
        assert!(!has_xex2_magic(b"ELF\x7f"));
    }
}
