#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

/// Validated Storage Access Framework detached file descriptor descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SafFdHandle {
    raw_fd: i32,
}

impl SafFdHandle {
    /// Wraps a non-negative detached file descriptor.
    #[must_use]
    pub const fn from_raw(raw_fd: i32) -> Option<Self> {
        if raw_fd >= 0 {
            Some(Self { raw_fd })
        } else {
            None
        }
    }

    #[must_use]
    pub const fn as_raw(self) -> i32 {
        self.raw_fd
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_negative_fd() {
        assert_eq!(SafFdHandle::from_raw(-1), None);
        assert_eq!(SafFdHandle::from_raw(7).map(SafFdHandle::as_raw), Some(7));
    }
}
