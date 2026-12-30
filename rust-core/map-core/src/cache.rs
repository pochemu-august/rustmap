//! Bounded `O(1)` LRU explored-chunk surface cache.
//!
//! Stores only the compact pre-extracted 16×16 [`SurfaceChunk`] (`2 KiB` per chunk) rather than
//! raw 3D section voxels, keeping 16,000+ explored chunks under ~32 MiB with `O(1)` hash lookups
//! during parallel 2D scanline compositing and amortized `O(1)` lazy-timestamp LRU eviction.

use std::collections::{HashMap, VecDeque};

use crate::chunk::ChunkData;
use crate::coords::ChunkPos;
use crate::dimension::Dimension;
use crate::surface::{SurfaceChunk, extract_surface};

/// Key uniquely identifying a chunk in a specific dimension.
pub type ChunkKey = (Dimension, ChunkPos);

/// Diagnostic counters of a [`WorldCache`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CacheStats {
    /// Number of chunk surfaces currently held in memory.
    pub cached_chunks: usize,
    /// Successful [`WorldCache::get_surface`] lookups.
    pub hits: u64,
    /// Failed [`WorldCache::get_surface`] lookups.
    pub misses: u64,
    /// Total chunks evicted due to capacity limits.
    pub evictions: u64,
}

#[derive(Debug)]
struct Entry {
    surface: SurfaceChunk,
    revision: u64,
    last_access: u64,
}

/// Outcome of inserting or updating a chunk in [`WorldCache`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpsertOutcome {
    /// Whether the visible top surface changed (or the chunk was newly inserted).
    pub surface_changed: bool,
    /// Key evicted to stay within `max_chunks`, if any.
    pub evicted: Option<ChunkKey>,
}

/// Bounded `O(1)` LRU store of pre-extracted explored chunk surfaces.
#[derive(Debug)]
pub struct WorldCache {
    max_chunks: usize,
    clock: u64,
    entries: HashMap<ChunkKey, Entry>,
    lru_queue: VecDeque<(ChunkKey, u64)>,
    hits: u64,
    misses: u64,
    evictions: u64,
}

impl WorldCache {
    /// Creates a cache bounded to at least `1` chunk.
    pub fn new(max_chunks: usize) -> Self {
        let cap = max_chunks.max(1);
        let prealloc = cap.min(4096);
        Self {
            max_chunks: cap,
            clock: 0,
            entries: HashMap::with_capacity(prealloc),
            lru_queue: VecDeque::with_capacity(prealloc),
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    /// Maximum number of chunks retained before LRU eviction kicks in.
    pub const fn max_chunks(&self) -> usize {
        self.max_chunks
    }

    /// Current cache statistics.
    pub fn stats(&self) -> CacheStats {
        CacheStats {
            cached_chunks: self.entries.len(),
            hits: self.hits,
            misses: self.misses,
            evictions: self.evictions,
        }
    }

    #[inline]
    fn next_tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    #[inline]
    fn push_lru_and_maybe_compact(&mut self, key: ChunkKey, tick: u64) {
        self.lru_queue.push_back((key, tick));
        if self.lru_queue.len() > self.entries.len().saturating_add(1).saturating_mul(4) {
            self.compact_lru_queue();
        }
    }

    fn compact_lru_queue(&mut self) {
        let entries = &self.entries;
        self.lru_queue
            .retain(|&(k, tick)| entries.get(&k).is_some_and(|e| e.last_access == tick));
    }

    /// Inserts or replaces a chunk, extracting and storing only its compact top [`SurfaceChunk`].
    pub fn upsert(&mut self, chunk: &ChunkData) -> UpsertOutcome {
        let key = (chunk.dimension(), chunk.pos());
        let new_surface = extract_surface(chunk, None);
        let tick = self.next_tick();

        let surface_changed = if let Some(existing) = self.entries.get_mut(&key) {
            let changed = existing.surface != new_surface;
            existing.surface = new_surface;
            existing.revision += 1;
            existing.last_access = tick;
            changed
        } else {
            self.entries.insert(
                key,
                Entry {
                    surface: new_surface,
                    revision: 1,
                    last_access: tick,
                },
            );
            true
        };
        self.push_lru_and_maybe_compact(key, tick);

        let mut evicted = None;
        while self.entries.len() > self.max_chunks {
            let Some((cand_key, cand_tick)) = self.lru_queue.pop_front() else {
                break;
            };
            let is_oldest_live = self
                .entries
                .get(&cand_key)
                .is_some_and(|e| e.last_access == cand_tick);
            if is_oldest_live {
                self.entries.remove(&cand_key);
                self.evictions += 1;
                evicted = Some(cand_key);
            }
        }

        UpsertOutcome {
            surface_changed,
            evicted,
        }
    }

    /// Removes `(dimension, pos)` if present, returning `true` when an entry was removed.
    pub fn remove(&mut self, dimension: Dimension, pos: ChunkPos) -> bool {
        self.entries.remove(&(dimension, pos)).is_some()
    }

    /// Number of cached chunks belonging to `dimension`.
    pub fn resident_count(&self, dimension: Dimension) -> usize {
        self.entries
            .keys()
            .filter(|&&(dim, _)| dim == dimension)
            .count()
    }

    /// Looks up a chunk surface, updating its LRU timestamp and hit/miss counters.
    pub fn get_surface(&mut self, dimension: Dimension, pos: ChunkPos) -> Option<&SurfaceChunk> {
        let key = (dimension, pos);
        if self.entries.contains_key(&key) {
            let tick = self.next_tick();
            self.hits += 1;
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.last_access = tick;
            }
            self.push_lru_and_maybe_compact(key, tick);
            self.entries.get(&key).map(|e| &e.surface)
        } else {
            self.misses += 1;
            None
        }
    }

    /// Borrows a chunk surface in `O(1)` without mutating LRU order or hit/miss statistics.
    /// Safe to share across `rayon` threads during parallel 2D compositing.
    #[inline]
    pub fn peek_surface(&self, dimension: Dimension, pos: ChunkPos) -> Option<&SurfaceChunk> {
        self.entries.get(&(dimension, pos)).map(|e| &e.surface)
    }

    /// Monotonic revision number of a cached chunk (`>= 1`), or `None` if absent.
    pub fn revision(&self, dimension: Dimension, pos: ChunkPos) -> Option<u64> {
        self.entries.get(&(dimension, pos)).map(|e| e.revision)
    }

    /// Drops all cached chunks and resets counters.
    pub fn clear(&mut self) {
        self.clock = 0;
        self.entries.clear();
        self.lru_queue.clear();
        self.hits = 0;
        self.misses = 0;
        self.evictions = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::{ChunkSection, SectionLight, SectionVoxels, VoxelMaterial};

    fn solid_chunk(dim: Dimension, x: i32, z: i32, sec_y: i32, rgba: u32) -> ChunkData {
        ChunkData::new(
            dim,
            ChunkPos::new(x, z),
            vec![ChunkSection {
                section_y: sec_y,
                voxels: SectionVoxels::Uniform(VoxelMaterial::solid(rgba, 0)),
                light: SectionLight::Dark,
            }],
        )
        .unwrap()
    }

    #[test]
    fn clamps_zero_capacity_to_one_and_preserves_positive_capacity() {
        assert_eq!(WorldCache::new(0).max_chunks(), 1);
        assert_eq!(WorldCache::new(32).max_chunks(), 32);
    }

    #[test]
    fn upsert_tracks_surface_changes_and_revisions() {
        let mut cache = WorldCache::new(16);
        let dim = Dimension::Overworld;
        let first = cache.upsert(&solid_chunk(dim, 0, 0, 0, 0xFF22_2222));
        assert!(first.surface_changed);
        assert_eq!(first.evicted, None);
        assert_eq!(cache.revision(dim, ChunkPos::new(0, 0)), Some(1));

        let same = cache.upsert(&solid_chunk(dim, 0, 0, 0, 0xFF22_2222));
        assert!(!same.surface_changed);
        assert_eq!(cache.revision(dim, ChunkPos::new(0, 0)), Some(2));

        let modified = cache.upsert(&solid_chunk(dim, 0, 0, 1, 0xFF33_4455));
        assert!(modified.surface_changed);
        assert_eq!(cache.revision(dim, ChunkPos::new(0, 0)), Some(3));
        assert_eq!(
            cache
                .peek_surface(dim, ChunkPos::new(0, 0))
                .unwrap()
                .column(0, 0)
                .top_y,
            31
        );
    }

    #[test]
    fn resident_count_filters_by_dimension_and_remove_reports_presence() {
        let mut cache = WorldCache::new(16);
        cache.upsert(&solid_chunk(Dimension::Overworld, 0, 0, 0, 1));
        cache.upsert(&solid_chunk(Dimension::Overworld, 1, 0, 0, 2));
        cache.upsert(&solid_chunk(Dimension::Nether, 5, 5, 0, 3));

        assert_eq!(cache.resident_count(Dimension::Overworld), 2);
        assert_eq!(cache.resident_count(Dimension::Nether), 1);
        assert_eq!(cache.resident_count(Dimension::End), 0);

        assert!(!cache.remove(Dimension::Overworld, ChunkPos::new(9, 9)));
        assert!(cache.remove(Dimension::Overworld, ChunkPos::new(1, 0)));
        assert_eq!(cache.resident_count(Dimension::Overworld), 1);
        assert!(
            cache
                .peek_surface(Dimension::Overworld, ChunkPos::new(1, 0))
                .is_none()
        );
    }

    #[test]
    fn o1_lru_eviction_respects_get_surface_and_compacts_repeated_touches() {
        let mut cache = WorldCache::new(2);
        let dim = Dimension::Overworld;
        cache.upsert(&solid_chunk(dim, 0, 0, 0, 1));
        cache.upsert(&solid_chunk(dim, 1, 0, 0, 2));

        // With 2 entries, threshold is (2 + 1) * 4 = 12: up to 12 queue items stay uncompacted,
        // and the 13th touch compacts `lru_queue` down to the 2 live entries.
        for _ in 0..10 {
            assert!(cache.get_surface(dim, ChunkPos::new(0, 0)).is_some());
        }
        assert_eq!(cache.lru_queue.len(), 12);
        assert!(cache.get_surface(dim, ChunkPos::new(0, 0)).is_some());
        assert_eq!(cache.lru_queue.len(), 2);
        assert!(cache.get_surface(dim, ChunkPos::new(9, 9)).is_none());

        let out = cache.upsert(&solid_chunk(dim, 0, 1, 0, 3));
        assert_eq!(out.evicted, Some((dim, ChunkPos::new(1, 0))));
        assert!(cache.peek_surface(dim, ChunkPos::new(1, 0)).is_none());
        assert!(cache.peek_surface(dim, ChunkPos::new(0, 0)).is_some());
        assert!(cache.peek_surface(dim, ChunkPos::new(0, 1)).is_some());

        // Even after compaction, evicting again still evicts the oldest remaining live key (0, 0)!
        let out2 = cache.upsert(&solid_chunk(dim, 2, 2, 0, 4));
        assert_eq!(out2.evicted, Some((dim, ChunkPos::new(0, 0))));

        let stats = cache.stats();
        assert_eq!(stats.cached_chunks, 2);
        assert_eq!(stats.hits, 11);
        assert_eq!(stats.misses, 1);
        assert_eq!(stats.evictions, 2);

        cache.clear();
        assert_eq!(cache.stats(), CacheStats::default());
    }
}
