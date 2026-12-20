#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use std::collections::VecDeque;

/// Default adaptive cache budget cap: 4 GiB (`ADR-0009`).
pub const DEFAULT_BUDGET_BYTES: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheEntry {
    pub key: u64,
    pub size_bytes: u64,
}

/// Bounded pure-Rust LRU index for `VkPipelineCache` / SPIR-V artifacts.
#[derive(Debug)]
pub struct PipelineLruIndex {
    budget_bytes: u64,
    total_bytes: u64,
    entries: VecDeque<CacheEntry>,
}

impl PipelineLruIndex {
    #[must_use]
    pub fn new(budget_bytes: u64) -> Self {
        Self {
            budget_bytes,
            total_bytes: 0,
            entries: VecDeque::new(),
        }
    }

    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Inserts or updates `key` as most-recently-used and evicts oldest entries exceeding budget.
    pub fn insert(&mut self, key: u64, size_bytes: u64) -> Vec<u64> {
        if let Some(pos) = self.entries.iter().position(|e| e.key == key) {
            if let Some(old) = self.entries.remove(pos) {
                self.total_bytes = self.total_bytes.saturating_sub(old.size_bytes);
            }
        }
        self.entries.push_back(CacheEntry { key, size_bytes });
        self.total_bytes = self.total_bytes.saturating_add(size_bytes);
        self.evict_to_budget()
    }

    /// Marks `key` as most-recently-used if present.
    pub fn touch(&mut self, key: u64) -> bool {
        if let Some(pos) = self.entries.iter().position(|e| e.key == key) {
            if let Some(entry) = self.entries.remove(pos) {
                self.entries.push_back(entry);
                return true;
            }
        }
        false
    }

    fn evict_to_budget(&mut self) -> Vec<u64> {
        let mut evicted = Vec::new();
        while self.total_bytes > self.budget_bytes {
            if let Some(old) = self.entries.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(old.size_bytes);
                evicted.push(old.key);
            } else {
                break;
            }
        }
        evicted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_evicts_oldest_over_budget() {
        let mut lru = PipelineLruIndex::new(100);
        assert!(lru.insert(1, 40).is_empty());
        assert!(lru.insert(2, 40).is_empty());
        assert!(lru.touch(1)); // 2 is now LRU
        let evicted = lru.insert(3, 50);
        assert_eq!(evicted, vec![2]);
        assert_eq!(lru.total_bytes(), 90);
        assert_eq!(lru.len(), 2);
    }
}
