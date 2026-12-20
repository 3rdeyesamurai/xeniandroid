#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

/// Classifies whether a faulting address falls inside a tracked guest region.
#[must_use]
pub const fn is_fault_in_range(fault_addr: usize, base: usize, len: usize) -> bool {
    match base.checked_add(len) {
        Some(end) => fault_addr >= base && fault_addr < end,
        None => false,
    }
}

/// Computes the page-aligned base address for a fault using `page_size::host_page_size()`.
#[must_use]
pub fn fault_page_base(fault_addr: usize) -> usize {
    let mask = page_size::host_page_size() - 1;
    fault_addr & !mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fault_range_and_page_base() {
        assert!(is_fault_in_range(0x1000_0004, 0x1000_0000, 0x1000_0000));
        assert!(!is_fault_in_range(0x2000_0000, 0x1000_0000, 0x1000_0000));
        let base = fault_page_base(0x1234_5678);
        assert!(page_size::is_page_aligned(base));
    }
}
